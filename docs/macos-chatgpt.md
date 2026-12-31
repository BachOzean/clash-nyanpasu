# 通过 Clash 打开 ChatGPT

这是 [Clash Nyanpasu](https://github.com/libnyanpasu/clash-nyanpasu) 的非官方 macOS 定制版，初始版本基于 [v2.0.1](https://github.com/libnyanpasu/clash-nyanpasu/releases/tag/v2.0.1)。菜单功能在 `macos-chatgpt` 分支中。安装官方发行包会替换定制版。

## 使用菜单

本分支针对安装在 `/Applications/ChatGPT.app` 的 Chromium 桌面客户端，进程识别使用 Bundle ID `com.openai.codex`。其他同名客户端可能不支持这些启动参数。可以先在终端核对应用标识。

```sh
/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' /Applications/ChatGPT.app/Contents/Info.plist
```

1. 在 Nyanpasu 中启动内核，选好可用节点。
2. 点击 macOS 菜单栏里的 Nyanpasu 图标，选择 **通过 Clash 打开 ChatGPT**。
3. 如果 ChatGPT 已经连上当前混合端口，菜单会将它切到前台。若无法确认连接，可以取消，也可以让 Nyanpasu 等待至多 5 分钟。保存工作后手动按 ⌘Q，Nyanpasu 会重新检查代理并启动应用。它不会强制退出正在运行的会话。
4. 打开后发起一次请求，在 Nyanpasu 的「连接」页检查实际流量。菜单能检测到桌面进程与本地代理的连接，无法保证每个请求都经过代理。

菜单会先检查端口归属，再通过该端口向 `https://chatgpt.com/` 发送一次 HEAD 请求。代理隧道必须建立成功，目标站点须返回 2xx 或 3xx。站点若返回 403，启动检查也会失败。

启动参数只传给这个应用。菜单不会切换 TUN、改写系统代理、修改 VPN 路由或代理 SSH。默认直连本机、局域网和链路本地地址。需要额外直连的域名或网段时，在 Nyanpasu 的系统代理绕过列表中配置，例如 `*.example.org;192.0.2.0/24`。菜单在下次启动时读取该设置，支持分号、逗号和换行分隔。启用系统代理时，这项共享设置也会影响使用系统代理的应用。

## 从源码构建

```sh
git clone --recursive --branch macos-chatgpt https://github.com/BachOzean/clash-nyanpasu.git
cd clash-nyanpasu
git remote add upstream https://github.com/libnyanpasu/clash-nyanpasu.git
```

按照 [构建说明](../CONTRIBUTING.md) 安装对应版本的工具，在 macOS 上运行以下命令。

```sh
pnpm i
deno task prepare:check
pnpm build
```

在已准备好资源和前端产物的工作区内运行托盘测试。

```sh
cargo test --locked --release --manifest-path backend/Cargo.toml -p clash-nyanpasu --lib core::tray::chatgpt::tests
```

## 同步上游更新

`main` 用于跟踪官方仓库，定制改动保留在 `macos-chatgpt`。两个分支都在 `BachOzean/clash-nyanpasu`。

1. 打开 [本仓库的 main](https://github.com/BachOzean/clash-nyanpasu/tree/main)，使用 **Sync fork → Update branch** 同步官方代码。若提示分叉，先检查差异，保留自己的提交。详见 [GitHub 同步指南](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/working-with-forks/syncing-a-fork)。
2. 打开 [本仓库的更新比较页](https://github.com/BachOzean/clash-nyanpasu/compare/macos-chatgpt...main?expand=1)。确认目标仓库是 **BachOzean/clash-nyanpasu**，目标分支（base）为 `macos-chatgpt`，来源分支（compare）为 `main`，再创建 PR。
3. 在合并结果上构建并运行托盘测试。手动检查内核停止、换端口、已有会话、取消等待和重新启动。确认系统代理与 VPN 路由保持原样。发生冲突时，从 `macos-chatgpt` 新建临时分支，在临时分支合并 `main` 并解决冲突，再从临时分支向 `macos-chatgpt` 提 PR。
4. 选择 **Create a merge commit** 保留上游提交历史，方便下次只比较新的改动。

只想跟进稳定版时，可以从官方版本标签创建临时分支作为 PR 来源。只想引入某个独立功能时，从定制分支创建临时分支，用 `git cherry-pick -x` 选取对应提交并检查依赖，然后向定制分支提 PR。
