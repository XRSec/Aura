<div align="center">
  <img src="screenshots/aura-icon.png" alt="Aura" width="120" />
  <h1>Aura</h1>
  <p><strong>Securely connect AI to your local machine.</strong></p>
  <p>A lightweight, zero-config desktop MCP Bridge powered by Tauri 2 and a Rust Stateless Streamable HTTP MCP Runtime.</p>

  <p>
    <a href="README.md">简体中文</a> ·
    <a href="README_EN.md">English</a>
  </p>

  <p>
    <img src="https://img.shields.io/badge/version-1.1.2-blue" alt="Version" />
    <img src="https://img.shields.io/badge/license-MIT-green" alt="License" />
    <img src="https://img.shields.io/badge/MCP-compatible-6f42c1" alt="MCP" />
    <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey" alt="Platform" />
  </p>
</div>

---

## What is Aura?

**Aura is a desktop MCP Bridge that runs locally on your computer.**

It exposes local files, shell commands, Skills, and your local **Pi 1.5+ runtime (native Codemode + plugins + built-in MCP client)** over a bounded **HTTPS Streamable HTTP MCP** endpoint with standard **OAuth 2.1** authorization for **Google Gemini Custom Connectors**, **ChatGPT**, and other remote MCP clients.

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

## Highlights (v1.1.2)

- **Ultra Lightweight (Tauri 2 + Rust + Vanilla HTML/CSS/JS)**: ~4–5 MB desktop bundle with zero bundled Node/Chromium or heavy frontend frameworks.
- **First-Class Google Gemini Custom Connectors + Full ChatGPT Compatibility**:
  - **Stateless Streamable HTTP + JSON Response**, full **OAuth 2.1 (PKCE `S256`, DCR, RFC 9728/8414/9207 `iss`)**, and optional static pre-registered `OAuth Client ID / Client Secret`;
  - Preserves ChatGPT callbacks and OpenAI Secure MCP Tunnel support;
  - 1-click **Rotate URL** generates a fresh 8-char random endpoint path and restarts cleanly.
- **Pi 1.5+ Native `codemode` & Built-in MCP Integration**:
  - Auto-discovers Pi & Node across pnpm (including v10/v11 hashed global stores & cmd-shims), npm, nvm, Homebrew, Bun, Volta, fnm, mise, and asdf;
  - Supports **`Hybrid`** (`codemode` first + direct file tools) and **`Codemode-Only`** exposure modes;
  - Loads Pi's native `codemode` (QuickJS sandbox) and `~/.pi/agent/mcp.json` servers via `DefaultResourceLoader`, enforcing Aura's allowlist, Filesystem Root, Shell Policy, and `piAllowModelTools` via reverse IPC `tool_call` hooks.
- **Built-in Cloudflare Named Tunnel Guide & Zero Orphan Processes**:
  - Collapsible 4-step `cloudflared` setup guide with live-templated `config.yml` (including `protocol: http2`) and 1-click copy;
  - Both Named Tunnel and Quick Tunnel default to `--protocol http2` (avoiding UDP QUIC timeouts behind proxies/TUN/firewalls), with `--config /dev/null` and live dynamic `resource_url` updates for Quick Tunnel;
  - Triple-layer child process cleanup (`RunEvent::Exit`, `SIGINT`/`SIGTERM` handlers, and `aura-tunnel.pid` stale-process cleanup).
- **Studio-Grade Desktop UI & Resizable Diagnostics Inspector**:
  - Warm editorial light theme by default (plus warm charcoal dark mode & EN/ZH i18n);
  - Live MCP/Tunnel/Runtime log streams with telemetry filter chips and a draggable 3-tab bottom Inspector.

## Quick Start

```bash
git clone https://github.com/XRSec/Aura.git
cd Aura
npm install
npm run dev
```

Connect in **Google Gemini** (`https://gemini.google.com/customize/connectors`) or **ChatGPT** (`https://chatgpt.com/#settings/Connectors`) using the endpoint URL shown in Aura's **Connect** workspace.

## Build & Test

```bash
# Rust tests
cargo test --manifest-path src-tauri/Cargo.toml

# Development
npm run dev

# Release Build
npm run build
npm run build:mac
npm run build:win
npm run build:linux
```

## License

MIT
