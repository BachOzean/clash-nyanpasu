//! Native macOS tray action. No new IPC surface or machine-wide proxy changes.
use std::{path::Path, time::Duration};

use nyanpasu_ipc::api::status::CoreStateDetail;
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;
use rfd::{AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
use rust_i18n::t;
use tauri::{AppHandle, Manager, Wry};
use tokio::{
    process::Command,
    time::{Instant, sleep},
};

use super::{NyanpasuClient, TrayState};

pub(super) const ACTION: &str = "open_chatgpt_via_clash";
const APP: &str = "/Applications/ChatGPT.app";
const EXECUTABLE: &str = "/Applications/ChatGPT.app/Contents/MacOS/ChatGPT";
const DEFAULT_BYPASS: &str = concat!(
    "--proxy-bypass-list=<local>;localhost;*.localhost;127.0.0.0/8;[::1];",
    "10.0.0.0/8;172.16.0.0/12;192.168.0.0/16;169.254.0.0/16;fc00::/7;fe80::/10;",
    "*.local"
);

/// Keep network-specific exceptions in Nyanpasu's local settings. Chromium
/// accepts a semicolon-delimited list as a single command-line argument.
fn bypass_argument(configured: &str) -> String {
    let mut argument = String::from(DEFAULT_BYPASS);
    for rule in configured.split([',', ';', '\n']).map(str::trim) {
        if rule.is_empty()
            || rule.eq_ignore_ascii_case("<-loopback>")
            || rule.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            continue;
        }
        argument.push(';');
        argument.push_str(rule);
    }
    argument
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Endpoint {
    pid: u32,
    port: u16,
}

impl Endpoint {
    fn current(client: &NyanpasuClient) -> Option<Self> {
        let CoreStateDetail::Running { pid, .. } = client.core_status().snapshot?.state? else {
            return None;
        };
        let port = client.session_ports()?.mixed_port;
        (pid != 0 && port != 0).then_some(Self { pid, port })
    }

    fn proxy(self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// A confirmed session and a matching listener are both required.
    async fn listening(self) -> bool {
        let pid = self.pid.to_string();
        let filter = format!("-iTCP:{}", self.port);
        let result = Command::new("/usr/sbin/lsof")
            .args(["-nP", "-a", "-p", &pid, &filter, "-sTCP:LISTEN", "-Fp"])
            .output()
            .await;
        let expected = format!("p{pid}");
        result.is_ok_and(|out| {
            out.status.success()
                && String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .any(|line| line == expected)
        })
    }

    async fn probe(self) -> bool {
        let result = Command::new("/usr/bin/curl")
            .args([
                "-q",
                "--noproxy",
                "",
                "--proxy",
                &self.proxy(),
                "--head",
                "--silent",
                "--connect-timeout",
                "4",
                "--max-time",
                "10",
                "--output",
                "/dev/null",
                "--write-out",
                "%{http_connect} %{http_code}",
                "https://chatgpt.com/",
            ])
            .output()
            .await;
        result.is_ok_and(|out| out.status.success() && accepted(&out.stdout))
    }
}

fn accepted(reply: &[u8]) -> bool {
    matches!(
        reply,
        [
            b'2',
            b'0',
            b'0',
            b' ',
            b'2' | b'3',
            b'0'..=b'9',
            b'0'..=b'9'
        ]
    )
}

/// Query Launch Services for the desktop bundle, never the standalone CLI.
fn running() -> Result<Option<u32>, &'static str> {
    let id = NSString::from_str("com.openai.codex");
    let applications = NSRunningApplication::runningApplicationsWithBundleIdentifier(&id);
    for application in applications.iter() {
        if !application.isTerminated() {
            let path = application
                .bundleURL()
                .and_then(|url| url.path())
                .ok_or("inspect")?;
            if path.to_string() != APP {
                return Err("inspect");
            }
            return u32::try_from(application.processIdentifier())
                .map(Some)
                .map_err(|_| "inspect");
        }
    }
    Ok(None)
}

/// Only accept the desktop app or a direct GUI helper. The Codex CLI may
/// have a working proxy even when Chromium is still making direct requests.
fn desktop_connection(records: &str, parent: u32, port: u16) -> bool {
    let destination = format!("->127.0.0.1:{port}");
    let mut main = false;
    let mut child = false;
    let mut gui = false;
    for line in records.lines() {
        if let Some(pid) = line.strip_prefix('p') {
            main = pid.parse::<u32>() == Ok(parent);
            child = false;
            gui = false;
        } else if let Some(ppid) = line.strip_prefix('R') {
            child = ppid.parse::<u32>() == Ok(parent);
        } else if let Some(name) = line.strip_prefix('c') {
            gui = name.starts_with("Codex ") || name.starts_with("ChatGPT ");
        } else if (main || (child && gui)) && line.starts_with('n') && line.ends_with(&destination)
        {
            return true;
        }
    }
    false
}

async fn connected(parent: u32, port: u16) -> bool {
    let out = Command::new("/usr/sbin/lsof")
        .args([
            "-nP",
            "-a",
            "-c",
            "Codex",
            "-c",
            "ChatGPT",
            &format!("-iTCP:{port}"),
            "-sTCP:ESTABLISHED",
            "-FpcRn",
        ])
        .output()
        .await;
    out.is_ok_and(|result| {
        result.status.success()
            && desktop_connection(&String::from_utf8_lossy(&result.stdout), parent, port)
    })
}

fn dialog(key: &str) -> AsyncMessageDialog {
    let message = format!("chatgpt.{key}");
    AsyncMessageDialog::new()
        .set_title(t!("tray.open_chatgpt").to_string())
        .set_description(t!(&message).to_string())
}

async fn open(client: &NyanpasuClient) -> Result<(), &'static str> {
    if !Path::new(EXECUTABLE).is_file() {
        return Err("missing");
    }
    let endpoint = Endpoint::current(client).ok_or("unavailable")?;
    if !endpoint.listening().await {
        return Err("unavailable");
    }
    if !endpoint.probe().await {
        return Err("probe");
    }
    if let Some(pid) = running()? {
        if connected(pid, endpoint.port).await {
            let activated = Command::new("/usr/bin/open").arg(APP).status().await;
            if !activated.is_ok_and(|status| status.success()) {
                return Err("failed");
            }
            return Ok(());
        }
        let decision = dialog("wait")
            .set_buttons(MessageButtons::YesNo)
            .show()
            .await;
        if decision != MessageDialogResult::Yes {
            return Ok(());
        }
        let end = Instant::now() + Duration::from_secs(300);
        while running()?.is_some() {
            if Instant::now() >= end {
                return Err("timeout");
            }
            sleep(Duration::from_secs(1)).await;
        }
        if Endpoint::current(client) != Some(endpoint) || !endpoint.listening().await {
            return Err("unavailable");
        }
        if !endpoint.probe().await {
            return Err("probe");
        }
    }
    if Endpoint::current(client) != Some(endpoint) || !endpoint.listening().await {
        return Err("unavailable");
    }
    if running()?.is_some() {
        return Err("changed");
    }
    let proxy = format!("--proxy-server={}", endpoint.proxy());
    let bypass = bypass_argument(&client.app_config_snapshot().system_proxy_bypass);
    let status = Command::new("/usr/bin/open")
        .args([APP, "--args", &proxy, &bypass])
        .status()
        .await
        .map_err(|_| "failed")?;
    if !status.success() {
        return Err("failed");
    }
    for _ in 0..18 {
        sleep(Duration::from_secs(1)).await;
        if let Some(pid) = running()?
            && connected(pid, endpoint.port).await
        {
            return Ok(());
        }
    }
    Err("unconfirmed")
}

pub(super) fn request(app: &AppHandle) {
    let Some(state) = app.try_state::<TrayState<Wry>>() else {
        return;
    };
    let Ok(guard) = state.chatgpt.clone().try_lock_owned() else {
        return;
    };
    let client = app
        .try_state::<NyanpasuClient>()
        .map(|state| state.inner().clone());
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        let result = match client {
            Some(client) => open(&client).await,
            None => Err("unavailable"),
        };
        if let Err(reason) = result {
            tracing::warn!(reason, "ChatGPT tray launch could not be confirmed");
            dialog(reason).set_level(MessageLevel::Warning).show().await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_must_establish_tunnel_and_receive_success_or_redirect() {
        for ok in [b"200 200", b"200 302"] {
            assert!(accepted(ok));
        }
        for bad in [b"000 200", b"200 000", b"200 403", b"407 200", b"200 500"] {
            assert!(!accepted(bad));
        }
    }

    #[test]
    fn distinguishes_desktop_sockets_from_cli_and_unrelated_connections() {
        let child = "p1754\nR1728\ncCodex (Aperitif)\nf32\nn127.0.0.1:56000->127.0.0.1:17890";
        assert!(desktop_connection(child, 1728, 17890));
        assert!(!desktop_connection(child, 1728, 7890));
        assert!(!desktop_connection(child, 19, 17890));
        let cli = "p1779\nR1769\nccodex\nf12\nn127.0.0.1:56000->127.0.0.1:17890";
        assert!(!desktop_connection(cli, 1728, 17890));
        assert!(!desktop_connection(cli, 1769, 17890));
        let combined = format!("{child}0\n{cli}");
        assert!(!desktop_connection(&combined, 1728, 17890));
    }

    #[test]
    fn uses_the_active_mixed_port() {
        assert_eq!(
            Endpoint {
                pid: 1,
                port: 17890
            }
            .proxy(),
            "http://127.0.0.1:17890"
        );
    }

    #[test]
    fn combines_local_defaults_and_configured_exceptions() {
        let rules = bypass_argument(" *.example.org ; 192.0.2.42,\n198.51.100.0/24; ");
        assert!(rules.starts_with("--proxy-bypass-list=<local>;"));
        assert!(rules.split(';').any(|rule| rule == "127.0.0.0/8"));
        assert!(rules.ends_with(";*.example.org;192.0.2.42;198.51.100.0/24"));
    }

    #[test]
    fn preserves_loopback_and_skips_malformed_entries() {
        for input in ["", " ;, ", "<-loopback>", "bad host", "bad\0host"] {
            assert_eq!(bypass_argument(input), DEFAULT_BYPASS);
        }
    }
}
