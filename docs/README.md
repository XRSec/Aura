<div align="center">
  <img src="screenshots/aura-icon.png" alt="Aura" width="120" />
  <h1>Aura</h1>
  <p><strong>把 AI 安全地连接到你的本地电脑。</strong></p>
  <p>轻量、可控、面向本地能力的桌面 MCP Bridge（基于 Tauri 2 与 Rust 原生 Stateless Streamable HTTP MCP Runtime）。</p>

  <p>
    <a href="README.md">简体中文</a> ·
    <a href="README_EN.md">English</a>
  </p>

  <p>
    <img src="https://img.shields.io/badge/version-1.1.0-blue" alt="Version" />
    <img src="https://img.shields.io/badge/license-MIT-green" alt="License" />
    <img src="https://img.shields.io/badge/MCP-compatible-6f42c1" alt="MCP" />
    <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey" alt="Platform" />
  </p>
</div>

---

## Aura 是什么？

**Aura 是一个运行在你电脑上的桌面 MCP Bridge。**

它把本地文件、终端命令、Skills，以及本机 **Pi 1.5+（原生 Codemode + 插件生态 + 内置 MCP Client）** 的能力，通过受控的 **HTTPS Streamable HTTP MCP** 接口与标准 **OAuth 2.1** 授权暴露给 **Google Gemini 自定义连接器**、**ChatGPT** 及其他支持 MCP 的远程 AI 客户端。

你不需要分别搭建 MCP Server、OAuth 2.1 授权服务、Token 管理、反向代理 Tunnel、诊断日志和本地权限边界。Aura 将这些能力收敛进一个 ~4–5 MB 的零框架桌面应用，让你的电脑成为安全可控的本地能力节点。

```text
Google Gemini / ChatGPT / MCP Client
               │
               │ HTTPS / Streamable HTTP (OAuth 2.1)
               ▼
Cloudflare Named / Quick Tunnel · OpenAI Secure Tunnel · Custom Proxy
               │
               ▼
      Aura (Tauri 2 + Rust rmcp)
  ┌─────┬────────┬────────┬──────────────────────────────┐
  │     │        │        │                              │
Files  Shell   Skills   Pi 1.5+ (Codemode · Plugins · MCP)
  │     │        │        │                              │
  └─────┴────────┴─── Policy & Auth Gate ────────────────┘
                       │
                       ▼
                 Your Local Machine
```

## 核心特性（v1.1.0）

- **极简极轻（Tauri 2 + Rust + 纯原生 HTML/CSS/JS）**：零重型前端框架与 Node/Chromium 捆绑，安装包仅约 4–5 MB。
- **Google Gemini 自定义连接器原生适配 + 保留 ChatGPT 完整兼容**：
  - 支持 **Stateless Streamable HTTP + JSON Response**、标准 **OAuth 2.1（PKCE `S256` + DCR + RFC 9728/8414/9207 `iss`）**，并支持可选静态预注册 `OAuth Client ID / Client Secret`；
  - 完整保留 **ChatGPT** 回调、OpenAI Secure MCP Tunnel 以及 `request_capabilities → execute_pi_tool` 兼容路径；
  - 一键 **更换新路径（Rotate URL）**，随时生成新的 64 位随机端点并自动重启生效。
- **深度集成 Pi 1.5+ 原生 `codemode` 与内置 MCP**：
  - 自动发现 pnpm（含 v10/v11 哈希全局目录与 cmd-shim）、npm、nvm、Homebrew、Bun、Volta、fnm、mise、asdf 及本机 Node；
  - 支持 **`关闭（直连）` / `混合模式` / `仅 Codemode`** 三种暴露模式；
  - 通过 `DefaultResourceLoader` 接入 Pi 原生 `codemode`（QuickJS 沙箱）与 `~/.pi/agent/mcp.json` 内置 MCP 工具，并通过反向 IPC `tool_call` 钩子将 Aura 的 allowlist、Filesystem Root、Shell Policy 与 `piAllowModelTools` 统一覆盖到沙箱内部。
- **内置 Cloudflare Named Tunnel 配置指南 & 子进程防泄漏**：
  - 内置 4 步可复制的 `cloudflared` 创建/配置 `config.yml`/绑定 DNS 引导；
  - Quick Tunnel 自动使用 `--protocol http2 --config /dev/null` 与动态 `resource_url` 同步；
  - 三重子进程生命周期清理（`RunEvent::Exit` + `SIGINT/SIGTERM` 信号捕获 + `aura-tunnel.pid` 崩溃孤儿清理），杜绝僵尸隧道进程堆积。
- **工作室级桌面 UI 与控制台诊断**：
  - 暖纸白默认浅色外观（同步支持暖炭黑深色与中英双语），218px macOS 侧边栏 + 5 聚焦工作区；
  - 控制台级活动诊断（MCP 请求 / 隧道日志 / 应用运行时 + 遥测筛选条 + 可上下拖拽调整高度的 3-Tab Inspector）。

## 核心能力

### 原生 Rust MCP Server

| Tool | 作用 |
| :--- | :--- |
| `read_file` | 读取 Filesystem Root 范围内的 UTF-8 文件 |
| `write_file` | 创建或覆盖 Filesystem Root 范围内的 UTF-8 文件 |
| `execute_shell` | 按 Aura Shell Policy 执行本地命令（带 120s 超时、`kill_on_drop` 与 512KB 输出截断） |
| `list_skills` | 列出 Aura 可访问的 Skills |
| `read_skill` | 读取 Skill 的 `SKILL.md` 及相对引用文件 |

### Pi 能力与 Codemode 模式

| 模式 | MCP `tools/list` 暴露内容 | 适用场景 |
| :--- | :--- | :--- |
| **仅 Codemode（`only`）** | 仅暴露 `codemode`（以及可选的 Aura 核心工具） | **推荐用于 Gemini 自定义连接器**：零多余激活步骤，单次脚本并行编排全部已授权 Pi 工具、插件与外部 MCP |
| **混合模式（`hybrid`，默认）** | 同时暴露 `codemode` 与 `request_capabilities` / `execute_pi_tool` | 兼顾 Gemini Codemode 与 ChatGPT 动态/兼容路径 |
| **关闭直连（`off`）** | 仅暴露 `request_capabilities` / `describe_pi_tool` / `execute_pi_tool` | 传统按需激活直连模式 |

> 全局指令严格通过标准 MCP `initialize.instructions` 下发，保持工具自身描述干净纯粹；所有工具均声明准确的 `ToolAnnotations`（`readOnlyHint` / `destructiveHint` / `idempotentHint` / `openWorldHint`）。

## Tunnel / 连接方式

| 模式 | 适用场景 | 本地依赖 |
| :--- | :--- | :--- |
| **Cloudflare Named Tunnel** | 已有域名、长期稳定连接（应用内含 4 步配置指南） | `cloudflared` + `config.yml` |
| **Cloudflare Quick Tunnel** | 临时测试、快速生成随机 `*.trycloudflare.com` 地址 | `cloudflared` |
| **OpenAI Secure MCP Tunnel** | 使用 OpenAI 官方 Secure MCP Tunnel（ChatGPT 专用） | `tunnel-client` |
| **Custom / BYO Tunnel** | 已有 Caddy、FRP、ngrok 或自定义反向代理 | 由你自行提供 HTTPS 入口 |

## 安全边界

- **Filesystem Root**：所有文件读写（包括 Pi 路径前缀 `@`、`~/`、`file://`）严格限制在配置根目录内。
- **Shell Policy**：支持 `unrestricted`、`allowlist`、`denylist`（含路径/引号/`env`/`command`/`exec` 包装与 `${...}` 展开防护）。
- **沙箱双向门控**：Pi `codemode` 沙箱内部仅可见 Aura allowlist 放行的工具，每次嵌套调用均经反向 IPC 走 Rust `validate_authority` 校验。
- **Host / Origin 防护**：严格校验 `Host` 与浏览器 `Origin` 白名单，防止 DNS Rebinding。
- **随机 MCP Path 与一键轮换**：默认生成 64 字符高熵随机路径，支持在应用内一键 **更换新路径（Rotate URL）**。
- **OAuth 2.1 授权与独立会话撤销**：支持 PKCE `S256`、DCR、静态 Client ID/Secret、30 天独立 Refresh Token 与按 `token_family` 精细撤销；凭据直接保存在本地 `aura-config.json` 中，无系统密码库弹窗干扰。

## 快速开始

### 从源码运行

```bash
git clone https://github.com/XRSec/Aura.git
cd Aura
npm install
npm run dev
```

### 连接 Google Gemini 自定义连接器

1. 启动 Aura，选择 **Cloudflare Named Tunnel**（或 Quick Tunnel）并点击 **连接（Connect）**。
2. 在 **隧道与沙箱** 中设置管理员密码（用于 OAuth 网页授权）。
3. 在 **能力配置** 中按需启用 Pi 并选择 **仅 Codemode** 或 **混合模式**，勾选允许放行的工具。
4. 在 **连接** 页面点击 **复制服务器 URL** 和 **打开 Gemini 连接器 ↗**（`https://gemini.google.com/customize/connectors`），粘贴 URL 并完成 OAuth 审批即可使用。

## 构建与测试

```bash
# 运行 Rust 单元与集成测试
cargo test --manifest-path src-tauri/Cargo.toml

# 开发调试模式
npm run dev

# 默认 Release 构建
npm run build

# 平台打包
npm run build:mac    # macOS App / DMG
npm run build:win    # Windows NSIS
npm run build:linux  # Linux AppImage / DEB
```

## 项目结构

```text
Aura/
├── src/                        # 纯原生前端界面 (HTML / CSS / JS)
│   ├── index.html              # 主界面与 Open-Claude-UI (CDS) 样式体系
│   ├── renderer.js             # 状态管理、连接引导、诊断检查器与 i18n
│   └── tauri-shim.js           # Tauri IPC 桥接层（含无 Tauri 安全兜底）
├── src-tauri/                  # Rust 后端 (Tauri 2 + rmcp 3.2)
│   ├── src/
│   │   ├── main.rs             # Tauri 启动入口
│   │   ├── lib.rs              # Tauri Commands、信号退出清理与托盘集成
│   │   ├── runtime.rs          # Stateless Streamable HTTP MCP、OAuth 2.1 与 Tunnel 调度
│   │   ├── pi.rs               # Pi 1.5+ 自动发现、Codemode 桥接与反向 IPC 鉴权
│   │   ├── security.rs         # Filesystem Root 路径规范化与 Shell Policy 引擎
│   │   ├── http_logger.rs      # HTTP / OAuth / MCP 日志采集与敏感信息脱敏
│   │   ├── skills.rs           # 本地 Skill 发现与读取
│   │   └── config.rs           # 原子配置读写、损坏备份与默认指令模板
│   ├── pi-worker.cjs           # Pi 1.5+ SDK Worker（原生 Codemode + 内置 MCP + 策略钩子）
│   ├── Cargo.toml
│   └── tauri.conf.json
├── scripts/macos/              # macOS 签名证书导入与验签脚本
├── docs/                       # 中英文文档与截图
└── .github/workflows/          # GitHub Actions 跨平台 Release 工作流
```

## License

MIT
