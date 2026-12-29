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
- **本地数据聚合统计**：多维度汇总统计本地 Token 使用详情、缓存复用情况与速度表现，全局消耗一目了然。
- **零侵入直读本地文件**：直接只读访问各 AI Harness 在本地生成的文件，不劫持网络流量、不安装证书、不改动原有工具的任何配置，纯本地运行，安全无感。
- **Rust + `cpui` 高效快速**：底层使用 Rust 编写，UI 采用 [DEEIX-AI/cpui](https://github.com/DEEIX-AI/cpui)（即时模式、纯 CPU 渲染原生桌面框架），无需 Electron/WebView 或重型 GPU 上下文，轻量快速地呈现本地 Token 详情与统计数据。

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

### 下载预编译二进制（GitHub Releases）

前往项目的 **GitHub Releases** 页面下载对应系统与 CPU 架构的归档包以及校验清单 `SHA256SUMS.txt`：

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

本地命令行自检（只读扫描并输出 JSON 汇总）：

```bash
./target/release/token-trace --verify-local --json
```

## 发布流程（GitHub Actions）

所有多平台构建与发布逻辑集中在单一工作流 [.github/workflows/release.yml](.github/workflows/release.yml) 中，仅依赖 GitHub 内置令牌（零外部 Secrets）：

- **手动演练（`workflow_dispatch`）**：在任意非 `v*` 分支手动触发 `Release` 工作流，将编译并校验全部 6 个目标平台，生成 6 个归档包和 `SHA256SUMS.txt`，打包为可下载的 `token-trace-release-assets` 工作流产物，**不会**创建或修改任何 GitHub Release。
- **正式发布（推送 `v*` 标签）**：推送匹配 `v*` 的标签（例如 `git tag v0.1.1 && git push origin v0.1.1`；包含 `-` 的预发布标签如 `v0.1.1-rc.1` 会自动标记为 Pre-release），工作流在全部 6 个平台编译与校验通过后自动创建或幂等更新对应 GitHub Release，附带自动生成的 Release Notes 与全部 7 个发布文件。

## 技术栈

- **开发语言**：[Rust](https://www.rust-lang.org/)
- **UI 框架**：[cpui](https://github.com/DEEIX-AI/cpui)

## 许可证

[Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0)
