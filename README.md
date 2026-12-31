<p>
  <img src="assets/icon.svg" alt="Token Trace" width="64" height="64" />
</p>

# Token Trace

> 轻量、极速、零侵入的本地 AI Harness 请求追踪与 Token 统计桌面工具。

[![Language](https://img.shields.io/badge/Language-Rust-orange)](https://www.rust-lang.org/) [![UI](https://img.shields.io/badge/UI-cpui-blue)](https://github.com/DEEIX-AI/cpui) ![Mode](https://img.shields.io/badge/Mode-Local--First%20%7C%20Zero--Intrusion-success) [![License](https://img.shields.io/badge/License-Apache--2.0-green)](https://www.apache.org/licenses/LICENSE-2.0)

**Token Trace** 是一款使用 **Rust** 编写的本地桌面工具，专为追踪和分析各类本地 AI Harness（CLI 编程代理、AI IDE 及插件）的模型请求而设计。它直接读取各工具保存在本地的会话与日志文件，**无需配置反向代理、无需修改 API 地址、无需注入任何 Hook**，即可高效直观地展示每一条请求的 Token 用量、缓存命中率、响应速度以及全局数据统计。

界面基于纯 Rust 原生 UI 框架 **[cpui](https://github.com/DEEIX-AI/cpui)** 构建，脱离臃肿的 WebView，兼具极快的启动速度、低内存占用与流畅的数据展示体验。

## 核心特性

- **逐条请求级追踪**：直观展示每条请求的输入/输出 Token 用量、**缓存率（Cache Hit Rate）** 与 **生成速度（Tokens/s）** 等详情信息。
- **星轨遥测工作台与取证级检查器**：内置深空星轨/瓷白实验室双主题、`⌘K` 全局命令面板与可折叠侧栏；`数据概览` 集成交互式 32 分片微型图、实时异常诊断脉冲条、移动平均趋势图、371 天活跃热力图与双维下钻健康度时间轴；`请求追踪` 支撑 `50,000+` 行 10 列零裁切虚拟列表、行右键取证菜单以及带 `TTFT`/`Streaming` 时延瀑布流与上下文分类占比的滑出式详情检查器。
- **零侵入直读本地文件**：直接只读访问各 AI Harness 在本地生成的文件，不劫持网络流量、不安装证书、不改动原有工具的任何配置，纯本地运行，安全无感。
- **一键原生桌面集成与自动更新**：支持通过 npm（`npx` / `npm i -g`）跨平台分发并原生安装至系统应用目录，内置纯 Rust 应用内自动更新（支持 `registry.npmjs.org` 与 `registry.npmmirror.com` 镜像回退，强制先验 `SHA-512` 完整性摘要再原子替换重启）。
- **Rust + `cpui` 低内存高性能运行**：底层使用 Rust 编写，UI 采用 [DEEIX-AI/cpui](https://github.com/DEEIX-AI/cpui)（即时模式、纯 CPU 渲染原生桌面框架），无需 Electron/WebView 或重型 GPU 上下文；配合紧凑字符串驻留、流式增量刷新与快照记忆化，以及 Unix 平台 `mimalloc` 低碎片全局内存分配器，在大体量本地请求数据下依旧保持低驻留内存与流畅渲染体验。

## 本地工具支持列表

以下为计划支持的常见本地 AI Harness 列表：

### CLI 与终端 AI Harness

- [ ] Claude Code
- [ ] Codex CLI
- [x] Antigravity CLI
- [ ] OpenCode
- [ ] Aider
- [ ] Goose
- [ ] Amp
- [ ] Pi
- [ ] Crush
- [ ] GitHub Copilot CLI
- [ ] Qwen Code
- [ ] Kimi CLI
- [ ] Factory Droid
- [ ] OpenClaw

### AI IDE 与桌面客户端

- [ ] Cursor
- [ ] Windsurf
- [x] Google Antigravity
- [ ] Codex App
- [ ] Zed AI
- [ ] Trae

### IDE 扩展与插件 Harness

- [ ] Cline
- [ ] Roo Code
- [ ] Kilo Code
- [ ] Continue
- [ ] GitHub Copilot (VS Code / JetBrains)

## 安装与下载

### 通过 npm 安装与运行（推荐）

Token Trace 通过作用域包 `@token-trace/app` 与 6 个平台原生二进制包（`win32`/`darwin`/`linux` × `x64`/`arm64`）分发，安装过程无需编译、不执行远程二进制下载脚本。

#### 1. 一键安装为原生桌面应用（推荐）

```bash
npx @token-trace/app@latest --install
```

执行后自动完成当前系统的原生桌面集成（可附加 `--quiet` 静默输出）：
- **Windows**：安装至 `%LOCALAPPDATA%\Programs\Token Trace\token-trace.exe` 并通过原生 Win32 COM 创建「开始菜单」与「桌面」快捷方式。
- **macOS**：将 `Token Trace.app` 安装至 `/Applications`（无写权限时自动回退至 `~/Applications`）。
- **Linux**：安装可执行文件与图标至 `${XDG_DATA_HOME:-~/.local/share}/token-trace/` 并注册 XDG 桌面入口。

#### 2. 即开即用（零残留体验）

```bash
npx @token-trace/app
```

直接从临时 `npx` 缓存启动 Token Trace，不创建任何桌面快捷方式或系统目录文件。

#### 3. 全局安装 CLI 与桌面入口

```bash
npm i -g @token-trace/app
token-trace
```

- 在非 CI 交互式终端执行 `npm i -g @token-trace/app` 时，`postinstall` 会自动调用 `--install --quiet` 创建原生桌面入口（任何异常均只输出提示且不阻断 `npm install`）。
- 通过全局 `token-trace` 启动时会自动与已安装桌面副本执行双向高版本对齐：若全局包更新则静默升级桌面副本，若桌面副本已通过应用内更新升至更高版本则自动转发执行桌面副本。
- 若仅需命令行工具、不希望创建或自动同步桌面快捷方式，可设置环境变量 `TOKEN_TRACE_NO_DESKTOP=1`：
  ```bash
  TOKEN_TRACE_NO_DESKTOP=1 npm i -g @token-trace/app
  ```

#### 4. 卸载原生桌面集成

```bash
npx @token-trace/app --uninstall
# 或已全局安装时：
token-trace --uninstall
```

幂等移除系统桌面快捷方式、应用包与安装目录（保留用户历史数据与设置）。

#### 5. 应用内自动更新

- 应用启动时默认按 6 小时冷却自动检查新版本（可在设置面板开关自动检查，也可点击顶栏版本标识或设置页「立即检查更新」手动触发）。
- 优先查询 `https://registry.npmjs.org`，网络受限或超时时自动回退至 `https://registry.npmmirror.com`。
- 发现新版本后需经用户点击确认才会开始下载；下载完成后先在内存中校验 `SHA-512` 完整性摘要，再执行原子替换并重启（若当前运行于 `npx` 临时缓存或只读目录，则自动安装至原生桌面应用目录后启动新版本）。

### 下载预编译二进制（GitHub Releases 离线归档）

如需离线分发或不使用 Node.js，可前往项目的 **GitHub Releases** 页面下载对应系统与 CPU 架构的归档包以及校验清单 `SHA256SUMS.txt`：

| 平台 | CPU 架构 | 发布文件名 | 安装内容 / 可执行文件 |
| :--- | :--- | :--- | :--- |
| Windows | `x86_64` | `token-trace-windows-x86_64.zip` | `token-trace.exe` |
| Windows | `aarch64` | `token-trace-windows-aarch64.zip` | `token-trace.exe` |
| macOS | `x86_64` (Intel) | `token-trace-macos-x86_64.dmg` | `Token Trace.app` |
| macOS | `aarch64` (Apple Silicon) | `token-trace-macos-aarch64.dmg` | `Token Trace.app` |
| Linux | `x86_64` | `token-trace-linux-x86_64.tar.gz` | `token-trace` |
| Linux | `aarch64` | `token-trace-linux-aarch64.tar.gz` | `token-trace` |

#### 校验 `SHA256SUMS.txt` 并安装 / 解压

- **Linux**:
  ```bash
  sha256sum -c SHA256SUMS.txt --ignore-missing
  tar -xzf token-trace-linux-x86_64.tar.gz
  ```
- **macOS**:
  ```bash
  shasum -a 256 -c SHA256SUMS.txt --ignore-missing
  # 双击 token-trace-macos-aarch64.dmg（Intel 机型为 token-trace-macos-x86_64.dmg），
  # 在挂载的磁盘映像中将 Token Trace.app 拖拽至 Applications 即可完成安装。

  # 安装后也可通过命令行直接调用应用包内嵌 CLI 执行只读自检：
  "/Applications/Token Trace.app/Contents/MacOS/token-trace" --verify-local --json
  ```
- **Windows (PowerShell)**:
  ```powershell
  Get-FileHash token-trace-windows-x86_64.zip -Algorithm SHA256
  # 将输出的 Hash 与 SHA256SUMS.txt 中对应条目比对一致后解压：
  Expand-Archive token-trace-windows-x86_64.zip -DestinationPath .
  ```

> **未公证 / 未签名说明**：当前发布产物通过无外部密钥的 GitHub Actions 自动构建（macOS `.app` 应用包使用本地临时签名 ad-hoc signing，暂未进行 Apple Developer ID 公证或 Windows Authenticode 签名）。校验 `SHA256SUMS.txt` 通过后：
> - **macOS**：若通过浏览器下载并安装到 `/Applications` 后被 Gatekeeper 拦截，可执行 `xattr -cr "/Applications/Token Trace.app"` 移除隔离属性后再打开。
> - **Windows**：若触发 SmartScreen 提示，可点击 **更多信息** → **仍要运行**。

### 从源码构建

需要 Rust `1.89+` 工具链：

```bash
cargo build --release --locked --bin token-trace
```

本地命令行自检（查看版本号或只读扫描并输出 JSON 汇总）：

```bash
./target/release/token-trace --version
./target/release/token-trace --verify-local --json
```

## 发布流程（GitHub Actions 双通道零密钥发布）

所有多平台构建、GitHub Releases 与 npm OIDC Trusted Publishing 逻辑集中在单一工作流 [.github/workflows/release.yml](.github/workflows/release.yml) 中，全程**零外部 Secrets**（不使用静态 `NPM_TOKEN` 或签名证书密钥）：

- **版本一致性强校验**：工作流严格校验 `Cargo.toml` `[workspace.package].version`、全部 7 个 `npm/*/package.json`（含 `@token-trace/app` 的精确 `optionalDependencies`）以及 `v*` 标签去掉前缀后的版本号完全一致，不一致时立即失败（`exit 1`）并阻断所有发布。
- **手动演练（`workflow_dispatch`）**：在任意非 `v*` 分支手动触发 `Release` 工作流，将编译并校验全部 6 个目标平台，生成 6 个 GitHub Release 归档包 + `SHA256SUMS.txt`（上传为 `token-trace-release-assets`），同时通过 `pack-npm` 打包并离线校验全部 7 个 `@token-trace/*` `.tgz` 包（上传为 `token-trace-npm-tarballs`），**不会**创建或修改任何 GitHub Release，也**不会**执行 `npm publish`。
- **正式发布（推送 `v*` 标签）**：推送匹配 `v*` 的标签（例如 `git tag v0.6.0 && git push origin v0.6.0`；包含 `-` 的预发布标签如 `v0.6.0-rc.1` 会自动标记为 GitHub Pre-release 并以 npm `--tag next` 发布），工作流在全部 6 个平台构建、`bundle` 与 `pack-npm` 校验通过后：
  1. 自动创建或幂等更新对应 GitHub Release，附带自动生成的 Release Notes、6 个归档包与 `SHA256SUMS.txt`。
  2. 通过 npm OIDC Trusted Publishing（`permissions: id-token: write`、`Node.js >= 22.14`、`npm >= 11.5.1`、`--provenance --access public`）按序幂等发布：先发布全部 6 个 `@token-trace/<os>-<arch>` 平台包，轮询确认全部 6 个平台包在 `registry.npmjs.org` 可解析后，最后发布 `@token-trace/app`。

## 技术栈

- **开发语言**：[Rust](https://www.rust-lang.org/)
- **UI 框架**：[cpui](https://github.com/DEEIX-AI/cpui)

## 许可证

[Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0)
