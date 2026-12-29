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

## 技术栈

- **开发语言**：[Rust](https://www.rust-lang.org/)
- **UI 框架**：[cpui](https://github.com/DEEIX-AI/cpui)

## 许可证

[Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0)
