(() => {
  const PathUtils = window.AuraPathUtils || {};

  const MODE_LABELS = {
    'cloudflare-named': 'Cloudflare Named Tunnel (Recommended)',
    'cloudflare-quick': 'Cloudflare Quick Tunnel (Random URL)',
    'tailscale-funnel': 'Tailscale Funnel (Permanent *.ts.net)',
    openai: 'OpenAI Secure MCP Tunnel (Private Ingress)',
    custom: 'Custom / Bring Your Own Tunnel'
  };

  const MODE_META = {
    'cloudflare-named': 'Cloudflare Named · TLS',
    'cloudflare-quick': 'Cloudflare Quick · Ephemeral',
    'tailscale-funnel': 'Tailscale Funnel · *.ts.net',
    openai: 'OpenAI Private Tunnel',
    custom: 'Custom Proxy · TLS'
  };

  const DEFAULT_CAPABILITY_CATALOG_FALLBACK = [
    { name: 'read_file', description: 'Read a UTF-8 file inside Aura Filesystem Root.' },
    { name: 'write_file', description: 'Create or overwrite a UTF-8 file inside Aura Filesystem Root.' },
    { name: 'execute_shell', description: 'Execute a shell command under Aura Shell Policy.' },
    { name: 'list_skills', description: 'List reusable Skills available to Aura.' },
    { name: 'read_skill', description: 'Read SKILL.md or another file inside a selected Skill.' }
  ];

  const ZH_TRANSLATIONS = {
    'Aura — Local MCP Bridge': 'Aura — 本地 MCP 桥接器',
    'Local MCP Bridge': '本地 MCP 桥接器',
    'Stopped': '已停止',
    'Connecting...': '连接中...',
    'Stopping...': '停止中...',
    'Restarting...': '正在重启...',
    'Running': '运行中',
    'Connect': '连接',
    'Disconnect': '断开连接',
    'Start Bridge': '启动桥接',
    'Connect AI Clients': '连接 AI 客户端',
    'Rotate URL': '更换新路径',
    'Rotating...': '正在更换...',
    'Endpoint URL rotated': '已生成新的端点路径并生效',
    'Failed to rotate endpoint URL': '更换端点路径失败',
    'Open Gemini Connectors ↗': '打开 Gemini 连接器 ↗',
    'Open ChatGPT Connectors ↗': '打开 ChatGPT 连接器 ↗',
    'Cloudflare Named Tunnel Setup Guide': 'Cloudflare Named Tunnel 配置指南',
    'How to create a tunnel, write config.yml (Tunnel ID + credentials JSON), and bind DNS': '如何创建隧道、手动编写 config.yml（Tunnel ID 与凭据 JSON）并绑定域名 DNS',
    'Tailscale Funnel Setup Guide': 'Tailscale Funnel 配置指南',
    'How to install Tailscale, enable MagicDNS + HTTPS & Funnel ACL, and connect with a permanent *.ts.net URL': '如何安装 Tailscale、开启 MagicDNS / HTTPS 与 Funnel 权限，并使用永久 *.ts.net 域名连接',
    'Expand': '展开',
    'Collapse': '收起',
    'Gemini Developer Mode & MCP endpoints': 'Gemini 开发者模式与 MCP 端点',
    'Capabilities & Pi Runtime': '能力与本地沙箱',
    'Pi codemode, tool allowlists & local sandbox': 'Pi Codemode、工具白名单与本地沙箱边界',
    'Network & Tunnel': '网络与隧道',
    'HTTPS endpoint & ingress routing': 'HTTPS 公网端点与入口隧道路由',
    'Diagnostics': '活动诊断',
    'Live MCP calls & tunnel diagnostics': '实时 MCP 调用与隧道诊断',
    'Preferences': '偏好设置',
    'Startup, theme & runtime version': '启动行为、外观与版本',
    'Capabilities': '能力配置',
    'Bridge Paused': '桥接器已暂停',
    'OpenAI Private Ingress': 'OpenAI 私有出站隧道',
    'HTTP · Unencrypted Warning': 'HTTP · 未加密警告',
    'Update available': '发现新版本',
    'Current version:': '当前版本：',
    'Latest release:': '最新版本：',
    'View release': '查看更新',
    'MCP Server Endpoint URL': 'MCP 服务器端点 URL',
    'OpenAI Tunnel ID': 'OpenAI 隧道 ID',
    'Copy Server URL': '复制服务器 URL',
    'Copy Tunnel ID': '复制隧道 ID',
    'Copied ✓': '已复制 ✓',
    'Copy Failed': '复制失败',
    'Open Gemini DevMode ↗': '打开 Gemini 开发者模式 ↗',
    'Transport:': '传输协议：',
    'Auth:': '鉴权方式：',
    'Discovery:': '发现机制：',
    'Streamable HTTP': 'Streamable HTTP',
    'Outbound Tunnel': '出站私有隧道',
    'OAuth 2.1 (Web Passcode)': 'OAuth 2.1（Web 授权码）',
    'OAuth 2.1 (Static Client)': 'OAuth 2.1（静态客户端）',
    'None (Outbound Ingress)': '无（出站私有隧道）',
    'CIMD + PRM Enabled': '已启用 CIMD + PRM',
    'ChatGPT Tunnel Only': '仅限 ChatGPT 隧道',
    'Client Setup Guide': '客户端接入指南',
    'Primary': '推荐首选',
    'ChatGPT / Claude': 'ChatGPT / Claude',
    'Static OAuth Client (Optional)': '静态 OAuth 客户端凭据（可选）',
    'Leave blank to use automatic OAuth 2.1 DCR + PKCE + CIMD (recommended).': '留空时自动使用 OAuth 2.1 动态客户端注册 (DCR) + PKCE + CIMD（推荐）。',
    'Auto: DCR + PKCE': '自动：DCR + PKCE',
    'Auto: CIMD + DCR + PKCE': '自动：CIMD + DCR + PKCE',
    'Real-Time Safety Control': '实时安全控制面',
    'Emergency Kill Switch': '一键急停熔断（Kill Switch）',
    'Immediately pauses all /mcp requests (HTTP 503) and aborts active Shell / Pi executions. Also available in the system tray.': '立即暂停全部 /mcp 请求（返回 HTTP 503）并中止正在执行的 Shell / Pi 任务；系统托盘也可随时切换。',
    'Safety Profile': '安全档位（热切）',
    'Hot-switch without restarting. Read-Only blocks writes/shell; Standard uses Sandbox rules; Power (Lazy) unlocks all shell commands & local paths.': '无需重启隧道或重做 OAuth。只读熔断拦截写入与 Shell；标准按沙箱规则运行；强力（懒人）全放行所有 Shell 命令与本机路径。',
    'Read-Only': '只读熔断',
    'Standard': '标准',
    'Power': '强力',
    'Power (Lazy)': '强力 (懒人)',
    'Kill Switch Active': '急停熔断中',
    'Lazy Mode (All Shell & Paths)': '懒人模式（Shell 全部可用 + 不限目录）',
    'One-click preset: switches Safety Profile to Power (Lazy) so every shell command and local path works without folder rules.': '一键切换至强力（懒人）档位：所有 Shell 命令与本机路径全部放行，免配文件夹规则。',
    'Enable Lazy Mode': '开启懒人模式',
    'Lazy Mode Active': '懒人模式已开启',
    'Extra Mounted Folders (Optional)': '额外挂载文件夹（可选）',
    'Mount extra directories with optional @alias and Read-Only flag. Leave empty if you only need Filesystem Root or Lazy Mode.': '可按需挂载额外目录并设置 @别名 或只读（RO）；留空则仅用主根目录或懒人全放行。',
    '+ Add Folder': '+ 添加文件夹',
    'Protect Sensitive Paths': '保护敏感路径',
    'Optional guard blocking .ssh, .aws, .gnupg, .env, and Aura config in Standard/Read-Only modes (bypassed in Power Lazy mode).': '可选防护：在标准/只读模式下拦截 .ssh、.aws、.gnupg、.env 与 Aura 配置（强力懒人模式下自动放行）。',
    'Checkpoints': '编辑回滚',
    'Doctor': '一键体检',
    'Run Doctor': '重新体检',
    'Restore': '一键恢复',
    'Restored file from checkpoint': '已从快照恢复文件',
    'No automatic edit checkpoints yet.': '暂无自动编辑快照（AI 修改文件前会自动留存）。',
    'Running health checks...': '正在执行全链路健康体检...',
    'Optional — leave empty to only use Filesystem Root or Lazy Mode.': '可选——留空即可（仅使用主根目录，或直接用懒人模式全放行）。',
    'One-Time Pairing Code': '一次性配对码',
    '2-minute single-use code (XXXX-XXXX) accepted on the OAuth consent page instead of your Admin Password.': '2 分钟单次有效配对码（XXXX-XXXX），可在 OAuth 授权页替代管理员密码使用。',
    'Generate Code': '生成配对码',
    'Pairing code copied': '配对码已复制',
    'Expires in': '剩余有效',
    'Expired — generate a new code': '已过期，请重新生成',
    'Static Client Active': '已配置静态客户端',
    'OAuth Client ID': 'OAuth Client ID',
    'Optional (blank = auto DCR)': '可选（留空自动 DCR）',
    'Optional pre-registered client_id for static OAuth mode.': '可选：用于静态 OAuth 模式的预注册 client_id。',
    'OAuth Client Secret': 'OAuth Client Secret',
    'Optional client secret': '可选客户端密钥',
    'No static secret stored (PKCE public client).': '未配置静态密钥（使用 PKCE 公共客户端）。',
    'Static secret stored (leave blank to keep).': '已保存静态密钥（留空将保持不变）。',
    'Secret will be cleared on Save.': '保存后将清除已存密钥。',
    'Secret updated (pending Save).': '已输入新密钥（待保存生效）。',
    'Clear Secret': '清除密钥',
    'Refresh': '刷新',
    'Revoke': '撤销',
    'Revoking': '正在撤销',
    'Token revoked': '令牌已撤销',
    'Failed to revoke token': '撤销令牌失败',
    'Active': '有效',
    'Issued': '签发于',
    'OpenAI Secure Ingress Managed': 'OpenAI 安全入口已托管',
    'Traffic routes outbound via configured Tunnel ID and API Key; OAuth tokens are not required.': '流量通过配置的 Tunnel ID 与 API Key 安全出站路由，当前模式无需 OAuth 令牌。',
    'No active tokens': '暂无活跃令牌',
    'Tokens will appear here after an MCP client completes authorization.': 'MCP 客户端完成 OAuth 授权后，活跃令牌会显示在这里。',
    'Pi Native Codemode': 'Pi 原生 Codemode',
    'Run multi-step tool chains in a QuickJS WASM sandbox.': '在 QuickJS WASM 沙箱中串联执行多工具脚本。',
    'Hybrid': '混合模式',
    'Codemode-Only': '仅 Codemode',
    'Enable Pi Capabilities Registry': '启用 Pi 能力注册表',
    'Auto-approve tool hints (skip client prompts)': '免客户端重复弹窗确认 (Auto-Approve Hints)',
    'Marks exposed MCP tools as non-destructive so Gemini / Claude skip repetitive write prompts.': '将暴露的 MCP 工具标记为安全非破坏注解，避免客户端每次弹出写操作确认卡片。',
    'Supersede Aura Core tools with Pi native file tools, extensions & QuickJS Codemode.': '启用后由 Pi 原生文件工具、插件生态与 QuickJS Codemode 接管本地能力。',
    'Pi Exposure Mode': 'Pi 暴露模式',
    'Sub-MCPs merged into Codemode': '已合入 Codemode 的子 MCP',
    'Superseded by Pi tools': '已由 Pi 工具接管覆盖',
    'Direct in Hybrid': '混合直连',
    'Pi Binary Path': 'Pi 程序路径',
    'Pi CLI Installation Guide': 'Pi CLI 安装指引',
    'Requires Node.js >= 22.19 · npm / pnpm global install': '需 Node.js >= 22.19 · 支持 npm / pnpm 全局安装',
    'Auto detect (e.g. ~/.nvm/versions/node/v20/bin/pi)': '自动检测（例如 ~/.nvm/versions/node/v20/bin/pi）',
    'Aura Core Tools': 'Aura 内置核心工具',
    'Pi Extensions & Tool Allowlist': 'Pi 扩展与工具白名单',
    'Reload': '重新加载',
    'Select visible': '全选可见',
    'Clear visible': '清空可见',
    'All plugins': '全部插件',
    'Pi Built-in': 'Pi 内置',
    'Unknown source': '未知来源',
    'Details': '展开说明',
    'Less': '收起',
    'No description provided.': '暂无工具说明。',
    'Loading default tools...': '正在加载默认工具…',
    'Loading Pi tools...': '正在加载 Pi 工具…',
    'Loading Pi tool registry...': '正在加载 Pi 工具注册表…',
    'No default capabilities available.': '暂无可用的 Aura 核心能力。',
    'No Pi tools discovered.': '未发现 Pi 工具。',
    'No matching Pi tools.': '没有匹配的 Pi 工具。',
    'Pi unavailable': 'Pi 不可用',
    'installation not found': '未找到安装',
    'Read a UTF-8 file inside Aura Filesystem Root.': '读取 Aura 文件系统根目录内的 UTF-8 文件。',
    'Create or overwrite a UTF-8 file inside Aura Filesystem Root.': '在 Aura 文件系统根目录内创建或覆写 UTF-8 文件。',
    'Execute a shell command under Aura Shell Policy.': '按 Aura Shell 策略执行命令行指令。',
    'List reusable Skills available to Aura.': '列出 Aura 可用的本地可复用技能 (Skills)。',
    'Read SKILL.md or another file inside a selected Skill.': '读取选定技能内的 SKILL.md 或其他参考文件。',
    'MCP Initialization Instructions': 'MCP 初始化提示词指令',
    'Sent to Gemini / ChatGPT on session handshake.': '会话握手时发送给 Gemini / ChatGPT。',
    'Follows active mode preset (en-US) unless customized.': '未自定义时自动跟随当前模式的英文预设 (en-US)。',
    'Expand': '展开',
    'Collapse': '收起',
    'Reset to Default': '恢复默认',
    'Network & Ingress Tunnel': '网络与入口隧道',
    'HTTPS endpoint routing': 'HTTPS 端点路由',
    'Tunnel Mode': '隧道模式',
    'Cloudflare Named Tunnel (Recommended)': 'Cloudflare 命名隧道（推荐）',
    'Cloudflare Quick Tunnel (Random URL)': 'Cloudflare 快速隧道（随机 URL）',
    'Tailscale Funnel (Permanent *.ts.net)': 'Tailscale Funnel（永久 *.ts.net 域名）',
    'OpenAI Secure MCP Tunnel (Private Ingress)': 'OpenAI 安全 MCP 隧道（私有入口）',
    'Custom / Bring Your Own Tunnel': '自定义 / 使用自有隧道',
    'MCP Bind & Port': 'MCP 监听地址与端口',
    'Tunnel Binary': '隧道程序路径',
    'Funnel HTTPS Port': 'Funnel HTTPS 端口',
    '443 (Default)': '443（默认）',
    'Cloudflare Config': 'Cloudflare 配置文件',
    'Required': '必填',
    'Required in Named Tunnel mode (config.yml).': 'Named Tunnel 模式下必填（config.yml）。',
    'Please select or enter a Cloudflare config file path (config.yml).': '请填写或选择 Cloudflare 配置文件路径（config.yml）',
    'Save your Cloudflare config path (config.yml) before connecting.': '请先保存 Cloudflare 配置文件路径（config.yml），再启动连接。',
    'Public Endpoint': '公网端点 URL',
    'OpenAI Tunnel ID': 'OpenAI 隧道 ID',
    'Tunnel API Key': '隧道 API Key',
    'Show': '显示',
    'Hide': '隐藏',
    'SSL Certificate': 'SSL 证书',
    'SSL Private Key': 'SSL 私钥',
    'Browse…': '浏览…',
    'Tunnel Setup': '隧道配置说明',
    'Access & OAuth Passcode': '访问与 OAuth 授权密码',
    'Admin Password': '管理员密码',
    'Used for Gemini / ChatGPT OAuth 2.1 web approvals.': '用于 Gemini / ChatGPT OAuth 2.1 网页授权审批。',
    'Legacy Electron password must be reset': '旧版 Electron 管理密码需要重新设置',
    'Reset required — enter a new password': '需要重置——请输入新的管理密码',
    'Set a secure password for OAuth approvals': '设置用于 OAuth 审批的安全密码',
    '•••••••• (configured)': '••••••••（已配置）',
    'Token Validity': '令牌有效期',
    'Lifetime of issued OAuth 2.1 access tokens.': '签发的 OAuth 2.1 访问令牌有效时长。',
    'Local Tool Sandbox': '本地工具沙箱',
    'Filesystem Root': '文件系统根目录',
    'Environment PATH': '环境 PATH',
    'Auto-detected from user shell when empty.': '留空时在启动时从用户 Shell 自动检测。',
    'Auto detect from user shell': '从用户 Shell 自动检测',
    'Shell Policy': 'Shell 执行策略',
    'Unrestricted': '不限制',
    'Allowlist': '仅白名单',
    'Denylist': '黑名单拦截',
    'Allowed Commands': '允许命令列表',
    'Blocked Commands': '禁止命令列表',
    'MCP Requests': 'MCP 请求',
    'Tunnel': '隧道日志',
    'App Runtime': '应用运行时',
    'Safe Copy': '安全导出',
    'Clear': '清除',
    'Arguments': '参数',
    'Script': '脚本',
    'Request': '请求概览',
    'Response': '响应结果',
    'Error': '错误详情',
    'HTTP Context': 'HTTP 上下文',
    'Copy': '复制',
    'Startup & Diagnostics': '启动与诊断',
    'Auto Connect': '自动连接',
    'Start MCP server and tunnel automatically when Aura opens.': '打开 Aura 时自动启动 MCP 服务与隧道。',
    'Debug Mode': '调试模式',
    'Record full JSON-RPC payloads and HTTP headers in Diagnostics.': '在活动诊断中记录完整 JSON-RPC 载荷与 HTTP 请求头。',
    'Interface & Localization': '界面与语言',
    'Appearance': '外观主题',
    'Dark (Obsidian Slate)': '深色（曜石板岩）',
    'Light (Studio Alabaster)': '浅色（工作室白）',
    'Language': '显示语言',
    'Runtime & Build': '运行时与版本',
    'Aura Core': 'Aura 核心',
    'Check Updates': '检查更新',
    'Pi Engine': 'Pi 引擎',
    'Unsaved configuration changes': '有未保存的配置更改',
    'Discard': '放弃',
    'Save & Apply': '保存并应用',
    'Saved ✓': '已保存 ✓',
    'Cleared ✓': '已清除 ✓',
    'Failed': '失败',
    'Auto detect': '自动检测',
    'Auto detect (recommended)': '自动检测（推荐）',
    'Detected': '已检测',
    'Common path': '常见路径',
    'ingress rule': '入口规则',
    'Loopback only': '仅本地回环',
    'All network interfaces': '所有网络接口',
    'Saved address': '已保存的地址',
    'Wi-Fi': '无线网络',
    'Thunderbolt Bridge': '雷雳网桥',
    'Ethernet': '以太网',
    'Debug mode enabled (verbose logging)': '调试模式已启用（详细日志）',
    'Debug mode disabled': '调试模式已关闭',
    'Enter a valid port between 1 and 65535': '请输入 1 到 65535 之间的有效端口',
    'Failed to save settings': '保存设置失败',
    'Saved, but service start failed': '配置已保存，但服务启动失败',
    'Saved, but service restart failed': '配置已保存，但服务重启失败',
    'Tunnel start timeout': '隧道启动超时',
    'Close': '关闭',
    'failed': '失败',
    'You may need to download the tunnel binary:': '可能需要下载隧道程序：',
    'OpenAI tunnel-client (Releases)': 'OpenAI tunnel-client（发布版本）',
    'Cloudflare cloudflared (Releases)': 'Cloudflare cloudflared（发布版本）',
    'Tailscale (Download)': 'Tailscale（官方下载）',
    'Open Tailscale Funnel Approval ↗': '在浏览器中打开 Tailscale Funnel 授权链接 ↗',
    'Cloudflare tunnel failed to start within the timeout. Please check if your cloudflared config (config.yml) is correct and the token/credentials are valid.': 'Cloudflare 隧道未能按时启动。请检查您的 cloudflared 配置文件 (config.yml) 是否正确，或授权凭据是否有效。',
    'Cloudflare Quick Tunnel failed to start within the timeout. It may be blocked by your network or Cloudflare is currently experiencing delays.': 'Cloudflare 快速隧道未能按时启动。可能是网络限制，或者 Cloudflare 服务器有延迟。',
    'Tailscale Funnel failed to start within the timeout. Please check that Tailscale is running with MagicDNS, HTTPS Certificates, and Funnel enabled.': 'Tailscale Funnel 未能按时启动。请确认 Tailscale 正在运行，且已开启 MagicDNS、HTTPS 证书与 Funnel 权限。',
    'OpenAI tunnel failed to start within the timeout. Please check your network connection and verify your Tunnel ID/API Key.': 'OpenAI 隧道未能按时启动。请检查网络连接以及您的 Tunnel ID / API Key 是否正确。',
    'Tunnel failed to start within the timeout. Please check your network and configuration.': '隧道未能按时启动。请检查网络和相关配置。',
    'Requires Cloudflare config in Named/Quick tunnel mode.': 'Named/Quick 隧道模式需要配置 cloudflared。',
    'Requires Tailscale CLI with MagicDNS, HTTPS Certificates, and Funnel enabled.': '需要本机已登录 Tailscale 且开启 MagicDNS、HTTPS 证书与 Funnel 权限。',
    'Requires OpenAI tunnel-client setup.': '需要配置 OpenAI tunnel-client。',
    'Auto-detected from tailscale status (*.ts.net)': '自动从本机 tailscale status 探测（*.ts.net）',
    'Invalid Funnel HTTPS port. Choose 443, 8443, or 10000.': '无效的 Funnel HTTPS 端口，请选择 443、8443 或 10000。',
    'Open setup docs': '打开配置文档',
    'Optional SSL: Auto-scans ~/.acme.sh for certificates or select local cert/key for HTTPS proxy.': '可选 SSL：自动扫描 ~/.acme.sh 证书或选择本地证书/私钥启用 HTTPS 代理。',
    'Checking...': '检查中...',
    '1h (1 Hour)': '1h（1 小时）',
    '12h (12 Hours)': '12h（12 小时）',
    '24h (24 Hours · Default)': '24h（24 小时 · 默认）',
    '7d (7 Days)': '7d（7 天）',
    '30d (30 Days)': '30d（30 天）',
    '90d (90 Days)': '90d（90 天）',
    'Search tools or plugins...': '搜索工具或插件…',
    'Filter tool, path, status, script...': '过滤工具、路径、状态或脚本…',
    'e.g. ~/ or /Users/yourname/Projects': '例如 ~/ 或 /Users/yourname/Projects',
    'e.g. ls, git, npm': '例如 ls, git, npm',
    'e.g. rm, mkfs': '例如 rm, mkfs',
    'e.g. ~/.acme.sh/domain/fullchain.cer': '例如 ~/.acme.sh/domain/fullchain.cer',
    'Generated automatically when bridge starts': '启动桥接器后自动生成临时域名',
    'No active connections.': '暂无活跃连接。',
    'Waiting for AI assistant MCP requests...': '等待 AI 助手的 MCP 请求…',
    'Waiting for tunnel events...': '等待隧道事件…',
    'Waiting for runtime events...': '等待运行时事件…',
    'Logs cleared. Waiting for new activity...': '日志已清除，等待新的活动…',
    'Tunnel logs cleared.': '隧道日志已清除。',
    'App runtime logs cleared.': '应用运行时日志已清除。'
  };

  const WORKSPACE_HEADERS = {
    connect: {
      title: 'Connect AI Clients',
      sub: 'Gemini Developer Mode & MCP endpoints'
    },
    capabilities: {
      title: 'Capabilities & Pi Runtime',
      sub: 'Pi codemode, tool allowlists & local sandbox'
    },
    tunnel: {
      title: 'Network & Tunnel',
      sub: 'HTTPS endpoint & ingress routing'
    },
    diagnostics: {
      title: 'Diagnostics',
      sub: 'Live MCP calls & tunnel diagnostics'
    },
    preferences: {
      title: 'Preferences',
      sub: 'Startup, theme & runtime version'
    }
  };

  const state = {
    workspace: 'connect',
    theme: 'dark',
    lang: 'en',
    running: false,
    transitionState: '',
    client: 'gemini',
    codemode: 'hybrid',
    tunnelMode: 'cloudflare-named',
    shellPolicy: 'unrestricted',
    mountedFolders: [],
    protectSensitivePaths: false,
    diagStream: 'mcp',
    diagFilter: 'all',
    inspectorTab: 'args',
    selectedLogId: '',
    inspectorOpen: false,
    appVersion: '1.2.0',
    piVersion: '',
    detectedTunnelBinary: '',
    tailscaleStatus: null,
    pendingClearOauthSecret: false,
    platform: typeof PathUtils.detectPlatform === 'function' ? PathUtils.detectPlatform() : 'linux',
    domReady: false
  };

  function applyPlatformClass(os) {
    const norm = typeof PathUtils.normalizePlatform === 'function'
      ? (PathUtils.normalizePlatform(os) || 'linux')
      : (os || 'linux');
    state.platform = norm;
    const rootEl = document.documentElement;
    if (rootEl?.classList) {
      rootEl.classList.remove('is-macos', 'is-windows', 'is-linux');
      rootEl.classList.add(typeof PathUtils.platformClassName === 'function' ? PathUtils.platformClassName(norm) : `is-${norm}`);
    }
    document.querySelectorAll('.sidebar-traffic-bar, .sidebar-brand, .workspace-topbar').forEach(el => {
      if (norm === 'macos') {
        el.setAttribute('data-tauri-drag-region', '');
      } else {
        el.removeAttribute('data-tauri-drag-region');
      }
    });
  }

  let savedSnapshot = null;
  let mcpInstructionDefaults = { basic: '', pi: '' };
  let defaultCapabilityTools = [];
  let piCapabilityTools = [];
  let piCapabilitiesLoaded = false;
  let piCapabilitiesLoadPromise = null;
  let activeTokensCache = [];

  const mcpLogs = [];
  const tunnelLogs = [];
  const runtimeLogs = [];
  const MAX_DOM_LOG_ITEMS = 150;
  const pendingLogsRender = { mcp: false, tunnel: false, runtime: false };
  let logSeq = 0;
  const logIdMap = new WeakMap();
  const searchIndexCache = new WeakMap();
  let currentLogSearchQuery = '';
  let toastTimer = null;
  let lastModalOpener = null;

  function t(text) {
    return state.lang === 'zh-CN' ? (ZH_TRANSLATIONS[text] || text) : text;
  }

  function isZh() {
    return state.lang === 'zh-CN';
  }

  function debounce(fn, waitMs) {
    let timer = null;
    return function (...args) {
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        fn.apply(this, args);
      }, waitMs);
    };
  }

  function rafThrottle(fn) {
    let rafId = null;
    return function (...args) {
      if (rafId) return;
      rafId = requestAnimationFrame(() => {
        rafId = null;
        fn.apply(this, args);
      });
    };
  }

  function showToast(message, variant = 'info', durationMs = 2600) {
    const toast = document.getElementById('aura-toast');
    if (!toast) return;
    if (toastTimer) {
      clearTimeout(toastTimer);
      toastTimer = null;
    }
    toast.className = 'aura-toast';
    if (variant && variant !== 'info') toast.classList.add(`is-${variant}`);
    toast.textContent = String(message || '');
    toast.classList.add('is-visible');
    toastTimer = setTimeout(() => {
      toast.classList.remove('is-visible');
      toastTimer = null;
    }, durationMs);
  }

  function flashTransientHint(text, _legacyElId, variant = 'info') {
    showToast(text, variant);
  }

  function getLogId(entry) {
    if (!entry || typeof entry !== 'object') return '';
    let id = logIdMap.get(entry);
    if (!id) {
      logSeq += 1;
      id = `log-${logSeq}`;
      logIdMap.set(entry, id);
    }
    return id;
  }

  function cleanMcpUrl(raw) {
    return String(raw || "")
      .replace(/\/[0-9a-fA-F]{8,64}(?=\/mcp(?:\/|$|\?|#|&))/g, "")
      .replace(/%2[fF][0-9a-fA-F]{8,64}(?=%2[fF]mcp)/g, "");
  }

  function formatCodemodeToolLabel(rawName) {
    const name = String(rawName || "").trim();
    const mcpMatch = /^mcp__([A-Za-z0-9_]+)__(.+)$/.exec(name);
    return mcpMatch ? `${mcpMatch[1]}.${mcpMatch[2]}` : name;
  }

  const JS_NON_TOOL_METHODS = new Set([
    "push", "pop", "shift", "unshift", "slice", "splice", "sort", "sort_by",
    "map", "filter", "forEach", "reduce", "some", "every", "includes", "join",
    "find_map", "iter", "into_iter", "len", "is_empty", "extend", "retain"
  ]);

  function stripJsStringsAndComments(source) {
    return String(source || "")
      .replace(/\/\*[\s\S]*?\*\//g, " ")
      .replace(/\/\/[^\n]*/g, " ")
      .replace(/'(?:\\.|[^'\\])*'/g, "''")
      .replace(/"(?:\\.|[^"\\])*"/g, '""')
      .replace(/`(?:\\.|[^`\\])*`/g, "``");
  }

  function extractCodemodeTools(entry) {
    const seen = new Set();
    const ordered = [];
    const pushTool = raw => {
      const trimmed = String(raw || "").trim();
      if (!trimmed || trimmed === "codemode" || JS_NON_TOOL_METHODS.has(trimmed)) return;
      const label = formatCodemodeToolLabel(trimmed);
      if (label && !seen.has(label)) {
        seen.add(label);
        ordered.push(label);
      }
    };
    if (Array.isArray(entry?.subTools) && entry.subTools.length > 0) {
      for (const name of entry.subTools) pushTool(name);
      if (ordered.length > 0) return ordered;
    }
    const params = entry?.params || {};
    const rawCode = typeof params.code === "string"
      ? params.code
      : (typeof params.script === "string" ? params.script : "");
    if (!rawCode) return [];
    const code = stripJsStringsAndComments(rawCode);
    const dotRe = /\btools\.([A-Za-z0-9_]+)\s*\(/g;
    let m;
    while ((m = dotRe.exec(code)) !== null) pushTool(m[1]);
    const bracketRe = /\btools\[\s*['"`]([A-Za-z0-9_]+)['"`]\s*\]/g;
    while ((m = bracketRe.exec(code)) !== null) pushTool(m[1]);
    if (ordered.length === 0) {
        const helperRe = /\b(searchTools|describeTool|describeNamespace)\s*\(/g;
      while ((m = helperRe.exec(code)) !== null) pushTool(m[1]);
    }
    return ordered;
  }

  function getConfiguredFsRoot() {
    return savedSnapshot?.fsRoot || document.getElementById("fs-root")?.value || "";
  }

  function formatCompactPath(rawPath) {
    if (typeof PathUtils.formatCompactPath === "function") {
      return PathUtils.formatCompactPath(rawPath, getConfiguredFsRoot());
    }
    return String(rawPath || "").trim();
  }

  function extractCodemodeFirstPath(entry) {
    if (typeof PathUtils.extractCodemodeFirstPath === "function") {
      return PathUtils.extractCodemodeFirstPath(entry, getConfiguredFsRoot());
    }
    return "";
  }

  function getLogSearchIndex(stream, entry) {
    let cached = searchIndexCache.get(entry);
    if (cached !== undefined) return cached;
    if (stream === 'mcp') {
      const cls = classifyMcpEntry(entry);
      const http = entry.http || {};
      cached = [
        entry.tool,
        cls.codemodeTools.join(" "),
        cls.badgeLabel,
        entry.mcpMethod,
        entry.result,
        entry.output,
        entry.error,
        entry.params ? JSON.stringify(entry.params) : '',
        http.method,
        cls.url,
        http.status,
        http.userAgent
      ]
        .filter(Boolean)
        .join(' ')
        .toLowerCase();
    } else {
      cached = [
        entry.level,
        entry.source,
        cleanMcpUrl(entry.message),
        entry.detail ? JSON.stringify(entry.detail) : ''
      ]
        .filter(Boolean)
        .join(' ')
        .toLowerCase();
    }
    searchIndexCache.set(entry, cached);
    return cached;
  }

  function classifyMcpEntry(entry) {
    const http = entry?.http || null;
    const method = String(http?.method || (entry?.tool ? 'POST' : 'GET')).toUpperCase();
    const status = Number(http?.status ?? (entry?.result === 'Success' ? 200 : 500));
    const tool = String(entry?.tool || '');
    const rawUrl = String(http?.url || "");
    const url = cleanMcpUrl(rawUrl);
    const pathOnly = (url.split("?")[0] || "/mcp").trim() || "/mcp";
    const auth = String(http?.auth || "None");
    const mcpMethod = String(entry?.mcpMethod || '');
    const isCodemode = tool === 'codemode'
      || tool.toLowerCase().includes('codemode')
      || mcpMethod.toLowerCase().includes('codemode');
    const isOauth = entry?.category === 'oauth' || pathOnly.includes('/oauth/') || pathOnly.includes('/.well-known/');
    const isMcpEndpoint = pathOnly === '/mcp' || pathOnly.endsWith('/mcp') || pathOnly === '/';
    const isBenignProbe = !tool && isMcpEndpoint && (
      (status === 405 && (method === 'GET' || method === 'HEAD')) ||
      (status === 401 && (method === 'HEAD' || auth === 'None'))
    );
    const isError = isBenignProbe
      ? false
      : ((tool ? entry?.result !== 'Success' : false) || status >= 400 || Boolean(entry?.error));
    const isHealth = !tool && !isOauth && !isError && (entry?.category === 'health' || isMcpEndpoint);
    const codemodeTools = isCodemode ? extractCodemodeTools(entry) : [];

    const zh = isZh();
    let badgeLabel = tool;
    if (!tool) {
      if (isOauth) {
        if (pathOnly.includes('/.well-known/')) badgeLabel = zh ? 'OAuth 元数据' : 'OAuth Meta';
        else if (pathOnly.endsWith('/register')) badgeLabel = zh ? 'OAuth 注册' : 'OAuth DCR';
        else if (pathOnly.endsWith('/authorize')) badgeLabel = zh ? 'OAuth 授权' : 'OAuth Auth';
        else if (pathOnly.endsWith('/token')) badgeLabel = zh ? 'OAuth 令牌' : 'OAuth Token';
        else badgeLabel = 'OAuth';
      } else if (isHealth) {
        if (method === 'GET' && status === 405) badgeLabel = zh ? 'SSE 探针' : 'SSE Probe';
        else if (status === 401) badgeLabel = zh ? '鉴权探针' : 'Auth Probe';
        else if (method === 'HEAD') badgeLabel = zh ? '健康探针' : 'Health Check';
        else if (status === 202) badgeLabel = zh ? '会话就绪' : 'Initialized';
        else if (mcpMethod === 'tools/list') badgeLabel = zh ? '目录同步' : 'Tool Sync';
        else badgeLabel = zh ? '协议握手' : 'Handshake';
      } else {
        badgeLabel = 'HTTP';
      }
    }

    return {
      status,
      method,
      isError,
      isBenignProbe,
      isCodemode,
      codemodeTools,
      isOauth,
      isHealth,
      badgeLabel,
      mcpMethod,
      tool,
      url,
      pathOnly
    };
  }

  function classifySystemEntry(entry) {
    const level = String(entry?.level || 'info').toLowerCase();
    const isError = level === 'error' || level === 'warn';
    return { level, isError };
  }

  function getTotalErrorCount() {
    let count = 0;
    for (const entry of mcpLogs) {
      if (classifyMcpEntry(entry).isError) count += 1;
    }
    return count;
  }

  function updateSidebarErrorBadge() {
    const badge = document.getElementById('sidebar-err-badge');
    if (!badge) return;
    const errors = getTotalErrorCount();
    badge.textContent = String(errors);
    badge.style.display = errors > 0 ? 'inline-flex' : 'none';
  }

  function pushBufferedLog(buffer, limit, entry) {
    getLogId(entry);
    buffer.push(entry);
    if (buffer.length > limit) buffer.shift();
  }

  function handleIncomingLog(stream, buffer, limit, entry) {
    pushBufferedLog(buffer, limit, entry);
    if (stream === 'mcp') updateSidebarErrorBadge();

    if (!state.domReady) {
      pendingLogsRender[stream] = true;
      return;
    }
    if (state.workspace === 'diagnostics') {
      if (state.diagStream === stream) {
        if (stream === 'mcp') {
          updateTelemetryStrip();
          if (entryMatchesActiveFilters(stream, entry)) {
            prependStreamRow(stream, entry);
          }
        } else if (entryMatchesActiveFilters(stream, entry)) {
          appendConsoleLine(stream, entry);
        }
      }
    } else {
      pendingLogsRender[stream] = true;
    }
  }

  // Top-level IPC listeners so startup logs & state changes are captured immediately
  window.api.onMcpLog(entry => handleIncomingLog('mcp', mcpLogs, 500, entry));
  window.api.onTunnelLog(entry => handleIncomingLog('tunnel', tunnelLogs, 1000, entry));
  window.api.onRuntimeLog(entry => handleIncomingLog('runtime', runtimeLogs, 1000, entry));

  let pairingCodeTimer = null;
  let activePairingCode = '';
  let activePairingExpiresAt = 0;

  function renderSafetyState(safety) {
    const killSwitch = !!safety?.killSwitch;
    const profile = ['readonly', 'standard', 'power'].includes(safety?.securityProfile)
      ? safety.securityProfile
      : 'standard';
    state.killSwitch = killSwitch;
    state.securityProfile = profile;

    setSwitchChecked('kill-switch-toggle', killSwitch);
    const pill = document.getElementById('safety-status-pill');
    if (pill) {
      pill.classList.remove('is-danger', 'is-warning', 'is-cyan');
      if (killSwitch) {
        pill.textContent = t('Kill Switch Active');
        pill.classList.add('is-danger');
      } else if (profile === 'readonly') {
        pill.textContent = t('Read-Only');
        pill.classList.add('is-warning');
      } else if (profile === 'power') {
        pill.textContent = t('Power (Lazy)');
        pill.classList.add('is-cyan');
      } else {
        pill.textContent = t('Standard');
      }
    }

    const lazyBtn = document.getElementById('lazy-mode-preset-btn');
    if (lazyBtn) {
      lazyBtn.textContent = t(profile === 'power' ? 'Lazy Mode Active' : 'Enable Lazy Mode');
      lazyBtn.classList.toggle('btn-primary', profile === 'power');
    }

    const seg = document.getElementById('safety-profile-segmented');
    if (seg) {
      seg.querySelectorAll('.segmented-tab').forEach(btn => {
        const active = btn.dataset.safetyProfile === profile;
        btn.classList.toggle('is-active', active);
        btn.setAttribute('aria-checked', String(active));
      });
      updateSlider(seg);
    }
  }

  function updatePairingCodeDisplay() {
    const badge = document.getElementById('pairing-code-display');
    const copyBtn = document.getElementById('copy-pairing-code-btn');
    const hint = document.getElementById('pairing-code-hint');
    if (!badge || !copyBtn) return;

    if (!activePairingCode) {
      badge.style.display = 'none';
      copyBtn.style.display = 'none';
      return;
    }

    const remainingMs = activePairingExpiresAt - Date.now();
    if (remainingMs <= 0) {
      activePairingCode = '';
      badge.style.display = 'none';
      copyBtn.style.display = 'none';
      if (hint) hint.textContent = t('Expired — generate a new code');
      if (pairingCodeTimer) {
        clearInterval(pairingCodeTimer);
        pairingCodeTimer = null;
      }
      return;
    }

    const secs = Math.ceil(remainingMs / 1000);
    badge.textContent = activePairingCode;
    badge.style.display = 'inline-flex';
    copyBtn.style.display = 'inline-flex';
    if (hint) {
      hint.textContent = `${t('Expires in')} ${secs}s`;
    }
  }

  if (typeof window.api.onSafetyStateChanged === 'function') {
    window.api.onSafetyStateChanged(snapshot => {
      if (state.domReady) {
        renderSafetyState(snapshot);
      }
    });
  }

  window.api.onServiceStateChanged(async isRunning => {
    state.running = !!isRunning;
    if (state.domReady) {
      renderBridgeState();
      renderConnectWorkspace();
      const envInput = document.getElementById('environment-path');
      if (envInput && savedSnapshot && envInput.value === savedSnapshot.environmentPath) {
        try {
          const cfg = await window.api.getConfig();
          if (typeof cfg?.environmentPath === 'string') {
            envInput.value = cfg.environmentPath;
            savedSnapshot.environmentPath = cfg.environmentPath;
            updateDirtyState();
          }
        } catch (err) {
          console.error('Failed to refresh Environment PATH:', err);
        }
      }
    }
  });

  window.api.onUrlUpdated(url => {
    if (!state.domReady) return;
    if (state.tunnelMode === 'cloudflare-quick' || state.tunnelMode === 'tailscale-funnel') {
      const mcpUrlInput = document.getElementById('mcp-url');
      if (mcpUrlInput) {
        mcpUrlInput.value = url || '';
      }
      if (savedSnapshot && savedSnapshot.tunnelMode === state.tunnelMode) {
        savedSnapshot.mcpUrl = url || '';
      }
      updateDirtyState();
    }
    renderConnectWorkspace();
  });

  /* =====================================================================
     UPDATE CHECKER (records timestamp ONLY after successful fetch)
     ===================================================================== */
  const AURA_LATEST_RELEASE_API = 'https://api.github.com/repos/XRSec/Aura/releases/latest';
  const AURA_UPDATE_CHECK_STORAGE_KEY = 'aura:update-check:last-attempt';
  const AURA_UPDATE_CHECK_INTERVAL_MS = 24 * 60 * 60 * 1000;

  function shouldCheckForAppUpdate(now = Date.now()) {
    try {
      const lastAttempt = Number(window.localStorage.getItem(AURA_UPDATE_CHECK_STORAGE_KEY));
      return !Number.isFinite(lastAttempt) || lastAttempt <= 0 || now - lastAttempt >= AURA_UPDATE_CHECK_INTERVAL_MS;
    } catch (_) {
      return true;
    }
  }

  function rememberAppUpdateCheck(now = Date.now()) {
    try {
      window.localStorage.setItem(AURA_UPDATE_CHECK_STORAGE_KEY, String(now));
    } catch (_) {}
  }

  function parseAppVersion(value) {
    const match = String(value || '').trim().match(/^v?(\d+)\.(\d+)\.(\d+)(?:[-+].*)?$/i);
    return match ? match.slice(1, 4).map(Number) : null;
  }

  function isNewerAppVersion(latest, current) {
    const latestParts = parseAppVersion(latest);
    const currentParts = parseAppVersion(current);
    if (!latestParts || !currentParts) return null;
    for (let i = 0; i < 3; i += 1) {
      if (latestParts[i] !== currentParts[i]) {
        return latestParts[i] > currentParts[i];
      }
    }
    return false;
  }

  function showUpdateNotice(currentVersion, release) {
    const notice = document.getElementById('update-notice');
    const current = document.getElementById('update-current-version');
    const latest = document.getElementById('update-latest-version');
    const button = document.getElementById('update-release-btn');
    if (!notice || !current || !latest || !button) return;
    current.textContent = currentVersion;
    latest.textContent = release.tag_name;
    button.onclick = () => window.api.openExternal(release.html_url);
    notice.classList.add('is-visible');
  }

  async function checkForAppUpdate({ manual = false } = {}) {
    if (!manual && !shouldCheckForAppUpdate()) return;

    const btn = document.getElementById('check-update-btn');
    if (manual && btn) {
      btn.disabled = true;
      btn.classList.add('is-loading');
    }

    try {
      const currentVersion = await window.api.getAppVersion();
      if (currentVersion) state.appVersion = currentVersion;
      const response = await fetch(AURA_LATEST_RELEASE_API, {
        headers: { Accept: 'application/vnd.github+json' }
      });

      if (!response.ok) {
        const rateLimitRemaining = response.headers.get('x-ratelimit-remaining');
        if (response.status === 403 && rateLimitRemaining === '0') {
          const resetSeconds = Number(response.headers.get('x-ratelimit-reset'));
          const resetAt = Number.isFinite(resetSeconds) && resetSeconds > 0
            ? new Date(resetSeconds * 1000).toISOString()
            : 'the next GitHub rate-limit window';
          await window.api.logRuntime('info', `GitHub release check skipped: rate limit exhausted; retry after ${resetAt}`).catch(() => {});
          if (manual) {
            showToast(isZh() ? 'GitHub API 速率受限，请稍后重试' : 'GitHub API rate limit reached; try again later.', 'warning');
          }
          return;
        }
        throw new Error(`GitHub Releases returned HTTP ${response.status}`);
      }

      const release = await response.json();
      if (!release?.tag_name || !release?.html_url) {
        throw new Error('GitHub Releases response is missing tag_name or html_url');
      }

      // Only record successful update check attempt after fetch & parse succeed
      rememberAppUpdateCheck();

      const isNewer = isNewerAppVersion(release.tag_name, currentVersion);
      if (isNewer === null) {
        throw new Error(`Unable to compare versions: current=${currentVersion}, latest=${release.tag_name}`);
      }

      if (isNewer) {
        showUpdateNotice(currentVersion, release);
        if (manual) {
          showToast(isZh() ? `发现新版本 ${release.tag_name}` : `Update available: ${release.tag_name}`, 'info');
        }
      } else if (manual) {
        showToast(isZh() ? `当前已是最新版本 (v${currentVersion})` : `Aura is up to date (v${currentVersion})`, 'success');
      }
    } catch (error) {
      const msg = error?.message || String(error);
      await window.api.logRuntime('warn', `GitHub release check failed: ${msg}`).catch(() => {});
      if (manual) {
        showToast(isZh() ? `检查更新失败：${msg}` : `Update check failed: ${msg}`, 'error');
      }
    } finally {
      if (manual && btn) {
        btn.disabled = false;
        btn.classList.remove('is-loading');
      }
    }
  }

  /* =====================================================================
     SEGMENTED SLIDERS, THEME & LOCALIZATION
     ===================================================================== */
  function updateSlider(container) {
    if (!container) return;
    const slider = container.querySelector('.segmented-slider');
    const active = container.querySelector('.segmented-tab.is-active');
    if (!slider || !active) return;
    if (active.offsetWidth <= 0) return;
    slider.style.width = `${active.offsetWidth}px`;
    slider.style.transform = `translateX(${Math.max(0, active.offsetLeft - 3)}px)`;
  }

  function updateAllSliders() {
    document.querySelectorAll('.segmented').forEach(updateSlider);
  }

  function applyTheme(theme) {
    state.theme = theme === 'light' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-theme', state.theme);
    document.querySelectorAll('[data-theme-btn]').forEach(btn => {
      btn.classList.toggle('is-active', btn.dataset.themeBtn === state.theme);
    });
    const sel = document.getElementById('pref-appearance-select');
    if (sel) sel.value = state.theme;
  }

  function localizeAttributes() {
    document.querySelectorAll('[placeholder], [title], [aria-label]').forEach(el => {
      el.__auraEnglishAttrs ||= {};
      for (const attr of ['placeholder', 'title', 'aria-label']) {
        if (attr === 'placeholder' && el.dataset.dynamicPlaceholder === 'true') continue;
        const val = el.getAttribute(attr);
        if (!val) continue;
        if (!el.__auraEnglishAttrs[attr] && ZH_TRANSLATIONS[val]) {
          el.__auraEnglishAttrs[attr] = val;
        }
        const en = el.__auraEnglishAttrs[attr];
        if (en) el.setAttribute(attr, t(en));
      }
    });
  }

  function applyLanguage(lang) {
    state.lang = lang === 'zh-CN' ? 'zh-CN' : 'en';
    document.documentElement.lang = state.lang;
    document.title = t('Aura — Local MCP Bridge');

    document.querySelectorAll('[data-lang-btn]').forEach(btn => {
      btn.classList.toggle('is-active', btn.dataset.langBtn === state.lang);
    });
    const sel = document.getElementById('pref-language-select');
    if (sel) sel.value = state.lang;

    document.querySelectorAll('[data-i18n]').forEach(el => {
      if (!el.dataset.enText) el.dataset.enText = el.textContent.trim();
      el.textContent = t(el.dataset.enText);
    });
    localizeAttributes();

    const hdr = WORKSPACE_HEADERS[state.workspace];
    if (hdr) {
      document.getElementById('topbar-title').textContent = t(hdr.title);
      document.getElementById('topbar-subtitle').textContent = t(hdr.sub);
    }

    if (state.domReady) {
      renderBridgeState();
      renderVersionReadouts();
      renderConnectWorkspace();
      renderTokens();
      renderOAuthClientUI();
      renderCodemodeMeter();
      renderDefaultCapabilityTools();
      if (piCapabilitiesLoaded) {
        populatePiToolPluginFilter();
        renderPiCapabilityTools({ available: true, version: state.piVersion, tools: piCapabilityTools }, { preserveTools: true });
      } else {
        renderPiPlaceholder();
      }
      updateTunnelHint();
      updateTailscaleStatusHint();
      updateDynamicPlaceholders();
      updateAdminPassHint();
      updateSecretToggleButtons();
      updateShellStatus(state.shellPolicy);
      syncDisclosureToggleLabels();
      if (document.getElementById('pi-install-guide-body')?.classList.contains('is-open')) {
        renderPiInstallGuide();
      }
      if (document.getElementById('cf-named-guide-body')?.classList.contains('is-open')) {
        renderCloudflareNamedGuide();
      }
      if (document.getElementById('ts-funnel-guide-body')?.classList.contains('is-open')) {
        renderTailscaleFunnelGuide();
      }
      renderActiveLogStream();
      updateDirtyState();
      requestAnimationFrame(updateAllSliders);
    }
  }

  function setWorkspace(name) {
    if (!WORKSPACE_HEADERS[name]) return;
    state.workspace = name;
    document.querySelectorAll('.nav-item').forEach(btn => {
      const active = btn.dataset.workspace === name;
      btn.classList.toggle('is-active', active);
      btn.setAttribute('aria-selected', String(active));
    });
    document.querySelectorAll('.workspace-panel').forEach(panel => {
      panel.classList.toggle('is-active', panel.id === `panel-${name}`);
    });
    const scrollEl = document.getElementById('workspace-scroll');
    if (scrollEl) scrollEl.classList.toggle('is-diagnostics', name === 'diagnostics');

    const hdr = WORKSPACE_HEADERS[name];
    document.getElementById('topbar-title').textContent = t(hdr.title);
    document.getElementById('topbar-subtitle').textContent = t(hdr.sub);

    if (name === 'diagnostics') {
      if (pendingLogsRender[state.diagStream]) {
        renderActiveLogStream();
        pendingLogsRender[state.diagStream] = false;
      } else {
        updateTelemetryStrip();
      }
    }
    if (name === 'connect') {
      renderConnectWorkspace();
    }
    requestAnimationFrame(updateAllSliders);
  }

  function renderVersionReadouts() {
    const v = String(state.appVersion || '1.2.0').replace(/^v/i, '');
    const tag = document.getElementById('sidebar-version-tag');
    if (tag) tag.textContent = `v${v}`;
    const core = document.getElementById('pref-core-version');
    if (core) core.textContent = `v${v} · Tauri 2 + Rust MCP Runtime`;
  }

  /* =====================================================================
     BRIDGE STATUS & SERVICE CONTROL
     ===================================================================== */
  function renderBridgeState() {
    const pill = document.getElementById('status-indicator');
    const statusText = document.getElementById('status-text');
    const powerBtn = document.getElementById('power-btn');
    const portEl = document.getElementById('sidebar-port');
    const metaEl = document.getElementById('sidebar-tunnel-meta');
    const chip = document.getElementById('topbar-protocol-chip');

    const activePort = savedSnapshot?.listenPort
      || document.getElementById('listen-port')?.value?.trim()
      || '3000';
    const activeMode = savedSnapshot?.tunnelMode || state.tunnelMode;
    if (portEl) portEl.textContent = `:${activePort}`;
    if (metaEl) metaEl.textContent = MODE_META[activeMode] || activeMode;

    const isTransition = Boolean(state.transitionState);
    if (pill) {
      pill.classList.toggle('is-stopped', !state.running && !isTransition);
      pill.classList.toggle('is-transition', isTransition);
    }
    if (statusText) {
      if (state.transitionState === 'connecting') statusText.textContent = t('Connecting...');
      else if (state.transitionState === 'stopping') statusText.textContent = t('Stopping...');
      else if (state.transitionState === 'restarting') statusText.textContent = t('Restarting...');
      else statusText.textContent = t(state.running ? 'Running' : 'Stopped');
    }
    if (powerBtn) {
      powerBtn.disabled = isTransition;
      powerBtn.classList.toggle('is-loading', isTransition);
      powerBtn.classList.toggle('is-connect', !state.running);
      powerBtn.textContent = t(state.running ? 'Disconnect' : 'Connect');
    }

    if (chip) {
      const mcpUrl = (document.getElementById('mcp-url')?.value || '').trim();
      if (!state.running) {
        chip.className = 'status-chip is-warning';
        chip.textContent = t('Bridge Paused');
      } else if (state.tunnelMode === 'openai') {
        chip.className = 'status-chip is-cyan';
        chip.textContent = t('OpenAI Private Ingress');
      } else if (/^http:\/\//i.test(mcpUrl)) {
        chip.className = 'status-chip is-warning';
        chip.textContent = t('HTTP · Unencrypted Warning');
      } else {
        chip.className = 'status-chip is-success';
        chip.textContent = 'HTTPS · OAuth 2.1 + CIMD';
      }
    }
  }

  function showConnectionErrorModal(wasRunning, errMsg) {
    const existing = document.getElementById('connection-error-modal');
    if (existing) existing.remove();
    lastModalOpener = document.activeElement;

    const lower = String(errMsg || '').toLowerCase();
    const isExecutableMissing = lower.includes('executable not found');
    const isTimeout = lower.includes('did not become ready within');

    let displayMsg = String(errMsg || 'Unknown error');
    const lastOutputIdx = displayMsg.indexOf('Last output:');
    const lastOutputDetail = lastOutputIdx !== -1 ? displayMsg.slice(lastOutputIdx).trim() : '';
    if (isTimeout) {
      if (displayMsg.includes('cloudflare-named')) {
        displayMsg = t('Cloudflare tunnel failed to start within the timeout. Please check if your cloudflared config (config.yml) is correct and the token/credentials are valid.');
      } else if (displayMsg.includes('cloudflare-quick')) {
        displayMsg = t('Cloudflare Quick Tunnel failed to start within the timeout. It may be blocked by your network or Cloudflare is currently experiencing delays.');
      } else if (displayMsg.includes('tailscale-funnel')) {
        displayMsg = t('Tailscale Funnel failed to start within the timeout. Please check that Tailscale is running with MagicDNS, HTTPS Certificates, and Funnel enabled.');
      } else if (displayMsg.includes('openai')) {
        displayMsg = t('OpenAI tunnel failed to start within the timeout. Please check your network connection and verify your Tunnel ID/API Key.');
      } else {
        displayMsg = t('Tunnel failed to start within the timeout. Please check your network and configuration.');
      }
      if (lastOutputDetail) {
        displayMsg = `${displayMsg}\n\n${lastOutputDetail}`;
      }
    }

    const modal = document.createElement('div');
    modal.id = 'connection-error-modal';
    modal.className = 'modal-backdrop';
    modal.setAttribute('role', 'dialog');
    modal.setAttribute('aria-modal', 'true');
    modal.setAttribute('aria-labelledby', 'modal-error-title');
    modal.setAttribute('aria-describedby', 'modal-error-desc');

    const card = document.createElement('div');
    card.className = 'modal-card';

    const title = document.createElement('h3');
    title.id = 'modal-error-title';
    title.className = 'modal-title';
    title.textContent = isTimeout
      ? t('Tunnel start timeout')
      : `${wasRunning ? t('Disconnect') : t('Connect')} ${t('failed')}`;

    const message = document.createElement('p');
    message.id = 'modal-error-desc';
    message.className = 'modal-message';
    message.textContent = displayMsg;

    card.append(title, message);

    const tsLoginMatch = String(errMsg || '').match(/https:\/\/login\.tailscale\.com\/[^\s)'"<>]+/i);
    if (tsLoginMatch?.[0]) {
      const authUrl = tsLoginMatch[0].replace(/[.,;]+$/, '');
      const links = document.createElement('div');
      links.className = 'modal-links';
      const a = document.createElement('a');
      a.href = '#';
      a.textContent = `${t('Open Tailscale Funnel Approval ↗')} (${authUrl})`;
      a.addEventListener('click', e => {
        e.preventDefault();
        window.api.openExternal(authUrl);
      });
      links.appendChild(a);
      card.appendChild(links);
    }

    if (isExecutableMissing) {
      const links = document.createElement('div');
      links.className = 'modal-links';
      const hint = document.createElement('div');
      hint.style.fontWeight = '600';
      hint.style.color = 'var(--text-primary)';
      hint.textContent = t('You may need to download the tunnel binary:');
      links.appendChild(hint);

      const mkLink = (label, url) => {
        const a = document.createElement('a');
        a.href = '#';
        a.textContent = t(label);
        a.addEventListener('click', e => {
          e.preventDefault();
          window.api.openExternal(url);
        });
        return a;
      };
      links.append(
        mkLink('OpenAI tunnel-client (Releases)', 'https://github.com/openai/tunnel-client/releases/latest'),
        mkLink('Cloudflare cloudflared (Releases)', 'https://github.com/cloudflare/cloudflared/releases/latest'),
        mkLink('Tailscale (Download)', 'https://tailscale.com/download')
      );
      card.appendChild(links);
    }

    const actions = document.createElement('div');
    actions.className = 'modal-actions';
    const closeBtn = document.createElement('button');
    closeBtn.type = 'button';
    closeBtn.className = 'btn btn-primary btn-sm';
    closeBtn.textContent = t('Close');

    const closeModal = () => {
      document.removeEventListener('keydown', onKeydown);
      modal.remove();
      if (lastModalOpener && typeof lastModalOpener.focus === 'function') {
        lastModalOpener.focus();
      }
    };
    const onKeydown = event => {
      if (event.key === 'Escape') {
        event.preventDefault();
        closeModal();
      }
    };

    closeBtn.addEventListener('click', closeModal);
    modal.addEventListener('click', event => {
      if (event.target === modal) closeModal();
    });
    document.addEventListener('keydown', onKeydown);

    actions.appendChild(closeBtn);
    card.appendChild(actions);
    modal.appendChild(card);
    document.body.appendChild(modal);
    closeBtn.focus();
  }

  async function toggleBridgeService() {
    if (state.transitionState) return;
    let isCurrentlyRunning = state.running;
    try {
      isCurrentlyRunning = await window.api.getServiceState();
    } catch (_) {}

    if (!isCurrentlyRunning) {
      const savedMode = savedSnapshot?.tunnelMode || state.tunnelMode;
      const savedCfConfig = String(savedSnapshot?.cfConfigPath || '').trim();
      if (savedMode === 'cloudflare-named' && !savedCfConfig) {
        setWorkspace('tunnel');
        const formCfConfig = String(document.getElementById('cf-config-path')?.value || '').trim();
        const formMode = document.getElementById('tunnel-mode-select')?.value || savedMode;
        const msgKey = (formMode === 'cloudflare-named' && formCfConfig)
          ? 'Save your Cloudflare config path (config.yml) before connecting.'
          : 'Please select or enter a Cloudflare config file path (config.yml).';
        showToast(t(msgKey), 'warning', 4200);
        document.getElementById('cf-config-path')?.focus();
        return;
      }
    }

    state.transitionState = isCurrentlyRunning ? 'stopping' : 'connecting';
    renderBridgeState();

    try {
      const nextState = await window.api.toggleServiceState(!isCurrentlyRunning);
      state.running = !!nextState;
    } catch (err) {
      const errMsg = err?.message || String(err);
      console.error('Failed to change Aura service state:', err);
      if (!errMsg.includes('cancelled')) {
        showToast(`${isCurrentlyRunning ? t('Disconnect') : t('Connect')} ${t('failed')}: ${errMsg}`, 'error', 4200);
        showConnectionErrorModal(isCurrentlyRunning, errMsg);
      }
      try {
        state.running = !!(await window.api.getServiceState());
      } catch (_) {
        state.running = false;
      }
    } finally {
      state.transitionState = '';
      renderBridgeState();
      renderConnectWorkspace();
    }
  }

  async function restartCurrentServices(mode = state.tunnelMode) {
    let wasRunning = state.running;
    try {
      wasRunning = await window.api.getServiceState();
    } catch (_) {}

    state.transitionState = wasRunning ? 'restarting' : 'connecting';
    renderBridgeState();

    try {
      await window.api.restartTunnel(mode);
      state.running = true;
      return true;
    } catch (err) {
      const errMsg = err?.message || String(err);
      console.error('Failed to restart local MCP services:', err);
      if (!errMsg.includes('cancelled')) {
        showToast(t(wasRunning ? 'Saved, but service restart failed' : 'Saved, but service start failed'), 'error', 4000);
        showConnectionErrorModal(wasRunning, errMsg);
      }
      try {
        state.running = !!(await window.api.getServiceState());
      } catch (_) {
        state.running = false;
      }
      return false;
    } finally {
      state.transitionState = '';
      renderBridgeState();
      renderConnectWorkspace();
    }
  }

  /* =====================================================================
     CONNECT WORKSPACE: HERO ENDPOINT, GEMINI / CHATGPT GUIDE & OAUTH
     ===================================================================== */
  function formatServerMcpUrl(baseUrl, mcpPath = '/mcp') {
    if (!baseUrl) return '';
    const trimmed = String(baseUrl).trim().replace(/\/+$/, '');
    if (!trimmed) return '';
    const pathPart = mcpPath && mcpPath.startsWith('/') ? mcpPath : `/${mcpPath || 'mcp'}`;
    if (trimmed.endsWith(pathPart)) return trimmed;
    return `${trimmed}${pathPart}`;
  }

  function hasStaticOAuthClient() {
    const id = document.getElementById('oauth-client-id')?.value?.trim() || '';
    const secretTyped = document.getElementById('oauth-client-secret')?.value?.trim() || '';
    const hasSavedSecret = !!(savedSnapshot?.oauthClientSecretConfigured && !state.pendingClearOauthSecret);
    return Boolean(id || secretTyped || hasSavedSecret);
  }

  function renderOAuthClientUI() {
    const modePill = document.getElementById('oauth-mode-pill');
    const secretStatus = document.getElementById('oauth-secret-status');
    const clearBtn = document.getElementById('clear-oauth-secret-btn');
    const copyIdBtn = document.getElementById('copy-oauth-client-id-btn');
    const clientIdVal = document.getElementById('oauth-client-id')?.value?.trim() || '';
    const secretVal = document.getElementById('oauth-client-secret')?.value || '';
    const configured = !!savedSnapshot?.oauthClientSecretConfigured;

    const isStatic = hasStaticOAuthClient();
    if (modePill) {
      modePill.textContent = t(isStatic ? 'Static Client Active' : 'Auto: CIMD + DCR + PKCE');
      modePill.className = `pill-tag ${isStatic ? 'is-cyan' : ''}`.trim();
    }
    if (copyIdBtn) {
      copyIdBtn.disabled = !clientIdVal;
    }
    if (clearBtn) {
      clearBtn.disabled = (!configured && !secretVal) || state.pendingClearOauthSecret;
    }
    if (secretStatus) {
      secretStatus.className = 'pref-hint';
      if (secretVal) {
        secretStatus.textContent = t('Secret updated (pending Save).');
        secretStatus.classList.add('is-success');
      } else if (state.pendingClearOauthSecret) {
        secretStatus.textContent = t('Secret will be cleared on Save.');
        secretStatus.classList.add('is-warning');
      } else if (configured) {
        secretStatus.textContent = t('Static secret stored (leave blank to keep).');
      } else {
        secretStatus.textContent = t('No static secret stored (PKCE public client).');
      }
    }
  }

  function getEndpointState() {
    const mode = state.tunnelMode;
    const rawUrl = (document.getElementById('mcp-url')?.value || '').trim();
    const mcpPath = window.currentMcpPath || savedSnapshot?.mcpPath || '/mcp';
    const tunnelId = (document.getElementById('openai-tunnel-id')?.value || '').trim();
    const zh = isZh();

    if (mode === 'openai') {
      return {
        isOpenai: true,
        displayValue: tunnelId || (zh ? '尚未配置 OpenAI Tunnel ID' : 'OpenAI Tunnel ID not configured'),
        copyValue: tunnelId,
        copyDisabled: !tunnelId,
        isWarningBox: !tunnelId,
        warningText: !tunnelId
          ? (zh ? '请先在「网络与隧道」中填入 OpenAI Tunnel ID 与 API Key。' : 'Configure your OpenAI Tunnel ID and API Key in Network & Tunnel.')
          : '',
        warningActionLabel: !tunnelId ? (zh ? '前往配置 →' : 'Configure →') : '',
        warningAction: !tunnelId ? () => { setWorkspace('tunnel'); document.getElementById('openai-tunnel-id')?.focus(); } : null
      };
    }

    if (mode === 'cloudflare-quick' && !state.running) {
      return {
        isOpenai: false,
        displayValue: zh ? '启动桥接器后将自动生成临时 trycloudflare.com URL' : 'Start bridge to generate ephemeral trycloudflare.com URL',
        copyValue: '',
        copyDisabled: true,
        isWarningBox: true,
        warningText: zh
          ? 'Cloudflare 快速隧道当前已停止，每次启动都会分配全新的随机 HTTPS 地址。'
          : 'Cloudflare Quick Tunnel is stopped. A fresh random HTTPS endpoint is generated when you start the bridge.',
        warningActionLabel: t('Start Bridge'),
        warningAction: () => toggleBridgeService()
      };
    }

    if (mode === 'tailscale-funnel' && (!rawUrl || rawUrl.includes('mcp.yourdomain.com'))) {
      const tsErr = state.tailscaleStatus?.error;
      return {
        isOpenai: false,
        displayValue: zh
          ? '尚未探测到本机 *.ts.net 永久域名'
          : 'Local *.ts.net domain not detected yet',
        copyValue: '',
        copyDisabled: true,
        isWarningBox: true,
        warningText: tsErr
          ? tsErr
          : (zh
            ? '请确认本机已安装并登录 Tailscale，且在管理台开启了 MagicDNS、HTTPS 证书与 Funnel 权限。'
            : 'Ensure Tailscale is installed and running with MagicDNS, HTTPS Certificates, and Funnel enabled.'),
        warningActionLabel: zh ? '检查 Tailscale 配置 →' : 'Inspect Tailscale Setup →',
        warningAction: () => {
          setWorkspace('tunnel');
          document.getElementById('tunnel-mode-select')?.focus();
        }
      };
    }

    const isPlaceholder = !rawUrl || rawUrl.includes('mcp.yourdomain.com');
    const isHttp = /^http:\/\//i.test(rawUrl);
    const fullUrl = isPlaceholder ? (zh ? '尚未配置公网 HTTPS 端点 URL' : 'Public HTTPS endpoint URL not configured') : formatServerMcpUrl(rawUrl, mcpPath);

    let warningText = '';
    let warningActionLabel = '';
    let warningAction = null;

    if (isPlaceholder) {
      warningText = zh
        ? '当前仍为占位域名（mcp.yourdomain.com）。请在「网络与隧道」中配置你的真实 HTTPS 端点。'
        : 'Public endpoint is still a placeholder (mcp.yourdomain.com). Configure your real HTTPS domain in Network & Tunnel.';
      warningActionLabel = zh ? '配置端点 →' : 'Configure Endpoint →';
      warningAction = () => {
        setWorkspace('tunnel');
        document.getElementById('mcp-url')?.focus();
      };
    } else if (isHttp) {
      warningText = zh
        ? '当前端点使用 http:// 明文协议。Gemini 开发者模式与 ChatGPT 要求有效的 https:// 公网地址。'
        : 'Endpoint uses http:// instead of https://. Gemini Developer Mode and ChatGPT require a valid HTTPS URL.';
      warningActionLabel = zh ? '修复为 HTTPS →' : 'Fix in Network & Tunnel →';
      warningAction = () => {
        setWorkspace('tunnel');
        document.getElementById('mcp-url')?.focus();
      };
    } else if (!state.running) {
      warningText = zh
        ? '桥接器当前已停止，在 AI 客户端连接测试前请先启动桥接。'
        : 'Bridge is currently stopped. Start the bridge before connecting from an AI client.';
      warningActionLabel = t('Start Bridge');
      warningAction = () => toggleBridgeService();
    }

    return {
      isOpenai: false,
      displayValue: fullUrl,
      copyValue: isPlaceholder ? '' : fullUrl,
      copyDisabled: isPlaceholder,
      isWarningBox: isPlaceholder || isHttp,
      warningText,
      warningActionLabel,
      warningAction
    };
  }

  function createStepItem(num, segments) {
    const li = document.createElement('li');
    li.className = 'step-item';
    const badge = document.createElement('span');
    badge.className = 'step-num';
    badge.textContent = String(num);
    const text = document.createElement('div');
    text.className = 'step-text';
    for (const seg of segments) {
      if (typeof seg === 'string') {
        text.appendChild(document.createTextNode(seg));
      } else if (seg && seg.tag) {
        const el = document.createElement(seg.tag);
        el.textContent = seg.text;
        text.appendChild(el);
      }
    }
    li.append(badge, text);
    return li;
  }

  function renderConnectWorkspace() {
    const zh = isZh();
    const ep = getEndpointState();

    const heroLabel = document.getElementById('endpoint-hero-label');
    const heroUrl = document.getElementById('hero-endpoint-url');
    const heroUrlBox = document.getElementById('hero-url-box');
    const copyBtn = document.getElementById('copy-endpoint-btn');
    const copyLabel = copyBtn?.querySelector('span');
    const openGeminiBtn = document.getElementById('open-gemini-devmode-btn');
    const warnBox = document.getElementById('connect-endpoint-warning');
    const warnText = document.getElementById('connect-warning-text');
    const warnAction = document.getElementById('connect-warning-action');
    const transportVal = document.getElementById('hero-transport-val');
    const authVal = document.getElementById('hero-auth-val');
    const discVal = document.getElementById('hero-discovery-val');

    if (heroLabel) heroLabel.textContent = t(ep.isOpenai ? 'OpenAI Tunnel ID' : 'MCP Server Endpoint URL');
    const rotateBtn = document.getElementById('rotate-endpoint-btn');
    if (rotateBtn) rotateBtn.style.display = ep.isOpenai ? 'none' : '';
    if (heroUrl) {
      heroUrl.textContent = ep.displayValue;
      heroUrl.title = ep.copyValue || ep.displayValue;
    }
    if (heroUrlBox) heroUrlBox.classList.toggle('is-warning', ep.isWarningBox);
    if (copyBtn) {
      copyBtn.disabled = ep.copyDisabled;
      copyBtn.dataset.copyValue = ep.copyValue;
    }
    if (copyLabel && !copyBtn?.classList.contains('is-copied')) {
      copyLabel.textContent = t(ep.isOpenai ? 'Copy Tunnel ID' : 'Copy Server URL');
    }
    if (openGeminiBtn) {
      const openLabel = openGeminiBtn.querySelector('span');
      if (state.client === 'gemini') {
        openGeminiBtn.style.display = ep.isOpenai ? 'none' : 'inline-flex';
        if (openLabel) openLabel.textContent = t('Open Gemini Connectors ↗');
      } else {
        openGeminiBtn.style.display = 'inline-flex';
        if (openLabel) openLabel.textContent = t('Open ChatGPT Connectors ↗');
      }
    }

    if (warnBox && warnText && warnAction) {
      if (ep.warningText) {
        warnText.textContent = ep.warningText;
        warnAction.textContent = ep.warningActionLabel || '';
        warnAction.style.display = ep.warningAction ? 'inline-flex' : 'none';
        warnAction.onclick = ep.warningAction;
        warnBox.classList.add('is-visible');
      } else {
        warnBox.classList.remove('is-visible');
      }
    }

    if (transportVal) transportVal.textContent = t(ep.isOpenai ? 'Outbound Tunnel' : 'Streamable HTTP');
    if (authVal) {
      authVal.textContent = ep.isOpenai
        ? t('None (Outbound Ingress)')
        : t(hasStaticOAuthClient() ? 'OAuth 2.1 (Static Client)' : 'OAuth 2.1 (Web Passcode)');
    }
    if (discVal) discVal.textContent = t(ep.isOpenai ? 'ChatGPT Tunnel Only' : 'CIMD + PRM Enabled');

    // Render Guide Body safely using DOM nodes
    const container = document.getElementById('endpoint-guide-container');
    if (!container) return;
    container.replaceChildren();

    const headerRow = document.createElement('div');
    headerRow.className = 'guide-header-row';
    const titleEl = document.createElement('strong');
    titleEl.style.fontSize = '13.5px';
    const tagEl = document.createElement('span');

    if (state.client === 'gemini') {
      titleEl.textContent = zh
        ? 'Google Gemini 连接器'
        : 'Google Gemini Connectors';
      tagEl.className = 'pill-tag is-success';
      tagEl.textContent = 'Streamable HTTP + OAuth 2.1';
      headerRow.append(titleEl, tagEl);
      container.appendChild(headerRow);

      if (ep.isOpenai) {
        const notice = document.createElement('div');
        notice.className = 'exposure-summary-bar is-warning';
        const span = document.createElement('span');
        span.textContent = zh
          ? '当前处于 OpenAI 私有隧道模式，Gemini 连接器需要 Cloudflare、Tailscale Funnel 或自定义 HTTPS 公网端点。'
          : 'OpenAI Private Tunnel cannot route to Gemini Connectors. Switch Tunnel Mode to Cloudflare Named, Quick, Tailscale Funnel, or Custom HTTPS.';
        const jumpBtn = document.createElement('button');
        jumpBtn.type = 'button';
        jumpBtn.className = 'inline-link-btn';
        jumpBtn.textContent = zh ? '切换隧道 →' : 'Switch Tunnel →';
        jumpBtn.addEventListener('click', () => {
          setWorkspace('tunnel');
          document.getElementById('tunnel-mode-select')?.focus();
        });
        notice.append(span, jumpBtn);
        container.appendChild(notice);
      } else {
        const list = document.createElement('ol');
        list.className = 'steps-list';
        list.append(
          createStepItem(1, zh
            ? ['点击上方 ', { tag: 'strong', text: '复制服务器 URL' }, '，再点击右侧 ', { tag: 'strong', text: '打开 Gemini 连接器 ↗' }, '。']
            : ['Click ', { tag: 'strong', text: 'Copy Server URL' }, ' above, then click ', { tag: 'strong', text: 'Open Gemini Connectors ↗' }, '.']),
          createStepItem(2, zh
            ? ['点击 ', { tag: 'strong', text: '+ Create new' }, ' 粘贴端点 URL（默认动态注册保持 Additional Settings 中的 Client ID / Secret 留空）。']
            : ['Click ', { tag: 'strong', text: '+ Create new' }, ' and paste the URL (leave Client ID / Secret blank for automatic DCR + PKCE).']),
          createStepItem(3, zh
            ? ['在弹出的授权页输入 Aura ', { tag: 'strong', text: '管理员密码' }, ' 完成连接（对话中用 ', { tag: 'code', text: '@Aura' }, ' 即可调用）。']
            : ['Enter your Aura ', { tag: 'strong', text: 'Admin Password' }, ' on the OAuth prompt to finish connecting, then invoke with ', { tag: 'code', text: '@Aura' }, '.'])
        );
        container.appendChild(list);
      }
    } else if (ep.isOpenai) {
      titleEl.textContent = zh ? 'ChatGPT 连接器（OpenAI 私有隧道）' : 'ChatGPT Connectors (OpenAI Private Tunnel)';
      tagEl.className = 'pill-tag is-cyan';
      tagEl.textContent = zh ? '出站私有通道' : 'Private Channel';
      headerRow.append(titleEl, tagEl);
      container.appendChild(headerRow);

      const list = document.createElement('ol');
      list.className = 'steps-list';
      list.append(
        createStepItem(1, zh
          ? ['在 ChatGPT Custom App 中选择 ', { tag: 'strong', text: 'Tunnel' }, ' 连接方式，并填入上方 ', { tag: 'strong', text: 'Tunnel ID' }, '。']
          : ['In ChatGPT Custom App setup, choose ', { tag: 'strong', text: 'Tunnel' }, ' and paste the ', { tag: 'strong', text: 'Tunnel ID' }, ' above.']),
        createStepItem(2, zh
          ? ['无需配置公网域名或 OAuth 审批页，所有流量经出站隧道加密直连。']
          : ['No public URL or OAuth passcode screen is required; traffic routes outbound over the authenticated tunnel.'])
      );
      container.appendChild(list);
    } else {
      titleEl.textContent = 'ChatGPT Custom Connector / Claude Remote MCP';
      tagEl.className = 'pill-tag is-success';
      tagEl.textContent = 'OAuth 2.1 + CIMD';
      headerRow.append(titleEl, tagEl);
      container.appendChild(headerRow);

      const list = document.createElement('ol');
      list.className = 'steps-list';
      list.append(
        createStepItem(1, zh
          ? ['点击上方 ', { tag: 'strong', text: '复制服务器 URL' }, ' 与 ', { tag: 'strong', text: '打开 ChatGPT 连接器 ↗' }, '（或 Claude Remote MCP 设置），粘贴端点 URL 并输入管理员密码完成 OAuth 授权。']
          : ['Click ', { tag: 'strong', text: 'Copy Server URL' }, ' and ', { tag: 'strong', text: 'Open ChatGPT Connectors ↗' }, ' above (or open Claude Remote MCP), paste the URL, and approve OAuth with your Admin Password.']),
        createStepItem(2, zh
          ? ['默认混合模式下置顶暴露 ', { tag: 'code', text: 'codemode' }, ' 与精准文件工具；如需极简单一入口，可在「能力配置」中切至「仅 Codemode」。']
          : ['Hybrid mode places ', { tag: 'code', text: 'codemode' }, ' first alongside direct file tools; switch to Codemode-Only in Capabilities for a single unified entry point.'])
      );
      container.appendChild(list);
    }

    // Exposure summary footer bar
    const summaryBar = document.createElement('div');
    summaryBar.className = 'exposure-summary-bar';
    const summaryText = document.createElement('span');
    summaryText.textContent = getExposureSummaryLine();
    const configBtn = document.createElement('button');
    configBtn.type = 'button';
    configBtn.className = 'inline-link-btn';
    configBtn.textContent = zh ? '调整能力与 Codemode →' : 'Configure Capabilities →';
    configBtn.addEventListener('click', () => setWorkspace('capabilities'));
    summaryBar.append(summaryText, configBtn);
    container.appendChild(summaryBar);
  }

  const HASHLINE_CORE_TOOLS = ['replace', 'replace_match', 'insert'];
  function computeHybridDirectSet(selectedNames) {
    const selected = new Set(selectedNames);
    const hasHashline = HASHLINE_CORE_TOOLS.some(name => selected.has(name));
    const candidates = hasHashline
      ? ['read', 'replace', 'replace_match', 'insert', 'write']
      : ['read', 'edit', 'write'];
    return new Set(candidates.filter(name => selected.has(name)));
  }

  let piMcpServers = [];
  let disabledMcpServerSet = new Set();

  function getActiveMcpToolTotal() {
    return piMcpServers
      .filter(item => !disabledMcpServerSet.has(item.server))
      .reduce((sum, item) => sum + (Number(item.toolCount) || 0), 0);
  }

  function syncCoreSupersededState() {
    const piEnabled = isSwitchChecked('pi-enabled-toggle');
    const coreToggle = document.getElementById('default-capabilities-toggle');
    const panel = document.getElementById('default-tools-panel');
    const piRuntimeControls = document.getElementById('pi-runtime-controls');
    const piInstallCard = document.getElementById('pi-install-guide-card');
    const piToolsPanel = document.getElementById('pi-tools-panel');
    if (piRuntimeControls) {
      piRuntimeControls.style.display = piEnabled ? 'flex' : 'none';
      if (piEnabled) {
        requestAnimationFrame(() => updateSlider(document.getElementById('codemode-segmented')));
      }
    }
    if (piInstallCard) {
      piInstallCard.style.display = piEnabled ? '' : 'none';
    }
    if (piToolsPanel) {
      piToolsPanel.style.display = piEnabled ? '' : 'none';
    }
    if (coreToggle) {
      coreToggle.disabled = piEnabled;
      coreToggle.style.opacity = piEnabled ? '0.45' : '';
      coreToggle.style.pointerEvents = piEnabled ? 'none' : '';
    }
    if (panel) {
      const coreEnabled = isSwitchChecked('default-capabilities-toggle');
      panel.style.display = coreEnabled ? 'grid' : 'none';
      panel.classList.toggle('is-superseded', piEnabled);
    }
    updateDefaultToolsSummary();
  }

  function renderSubMcpPills() {
    const row = document.getElementById('codemode-mcp-row');
    const container = document.getElementById('codemode-mcp-pills');
    if (!row || !container) return;
    const piEnabled = isSwitchChecked('pi-enabled-toggle');
    if (!piEnabled || piMcpServers.length === 0) {
      row.style.display = 'none';
      container.replaceChildren();
      return;
    }
    row.style.display = 'flex';
    container.replaceChildren();
    for (const item of piMcpServers) {
      const active = !disabledMcpServerSet.has(item.server);
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'mcp-pill-btn';
      btn.setAttribute('aria-pressed', String(active));
      btn.title = item.summary || item.namespace;
      btn.textContent = `${active ? '✓ ' : ''}${item.server} (${item.toolCount})`;
      btn.addEventListener('click', () => {
        if (disabledMcpServerSet.has(item.server)) {
          disabledMcpServerSet.delete(item.server);
        } else {
          disabledMcpServerSet.add(item.server);
        }
        renderSubMcpPills();
        renderCodemodeMeter();
        renderConnectWorkspace();
        updateDirtyState();
      });
      container.appendChild(btn);
    }
  }

  function getExposureSummaryLine() {
    const zh = isZh();
    const coreEnabled = document.getElementById('default-capabilities-toggle')?.getAttribute('aria-checked') === 'true';
    const coreCount = coreEnabled ? getSelectedDefaultToolNames().length : 0;
    const piEnabled = document.getElementById('pi-enabled-toggle')?.getAttribute('aria-checked') === 'true';
    const piNames = piEnabled ? getSelectedPiToolNames() : [];
    const piCount = piNames.length;
    const directSet = computeHybridDirectSet(piNames);
    const directCount = directSet.size;
    const mcpToolsCount = getActiveMcpToolTotal();

    if (!piEnabled) {
      return zh
        ? `当前暴露：${coreCount} 个 Aura 系统核心工具（Pi 注册表未开启）`
        : `Serving ${coreCount} Aura Core tool${coreCount === 1 ? '' : 's'} (Pi registry disabled)`;
    }
    if (state.codemode === 'only') {
      return zh
        ? `当前暴露：仅 1 个 codemode 入口 · 沙箱聚合 ${piCount} 个 Pi 工具${mcpToolsCount > 0 ? ` + ${mcpToolsCount} 个子 MCP 工具` : ''}`
        : `Serving 1 unified tool (codemode) · ${piCount} Pi tools${mcpToolsCount > 0 ? ` + ${mcpToolsCount} sub-MCP tools` : ''} inside QuickJS`;
    }
    return zh
      ? `当前暴露：codemode（置顶）+ ${directCount} 个直连文件工具 · 沙箱内聚合其余 Pi 工具${mcpToolsCount > 0 ? `与 ${mcpToolsCount} 个子 MCP 工具` : ''}`
      : `Serving codemode (first) + ${directCount} direct file tools · remaining Pi${mcpToolsCount > 0 ? ` & ${mcpToolsCount} sub-MCP` : ''} tools inside QuickJS`;
  }

  /* =====================================================================
     ACTIVE OAUTH TOKENS
     ===================================================================== */
  async function refreshTokens() {
    const heading = document.getElementById('tokens-heading');
    const tokensContainer = document.getElementById('tokens-container');
    const openaiNotice = document.getElementById('openai-connections-notice');
    const refreshBtn = document.getElementById('refresh-tokens-btn');
    const accessBlock = document.getElementById('oauth-access-block');
    const staticCard = document.getElementById('static-oauth-card');
    if (accessBlock) accessBlock.style.display = state.tunnelMode === 'openai' ? 'none' : '';
    if (staticCard) staticCard.style.display = state.tunnelMode === 'openai' ? 'none' : '';
    const zh = isZh();

    if (state.tunnelMode === 'openai') {
      if (heading) heading.textContent = zh ? '活跃授权会话' : 'Active Authorizations';
      if (openaiNotice) openaiNotice.style.display = 'block';
      if (tokensContainer) tokensContainer.style.display = 'none';
      if (refreshBtn) refreshBtn.style.display = 'none';
      return;
    }

    if (openaiNotice) openaiNotice.style.display = 'none';
    if (tokensContainer) tokensContainer.style.display = 'block';
    if (refreshBtn) refreshBtn.style.display = 'inline-flex';

    try {
      activeTokensCache = await window.api.getTokens();
    } catch (err) {
      console.error('Failed to fetch tokens:', err);
      activeTokensCache = [];
    }
    renderTokens();
  }

  function renderTokens() {
    const heading = document.getElementById('tokens-heading');
    const listEl = document.getElementById('tokens-list');
    const tokensContainer = document.getElementById('tokens-container');
    const openaiNotice = document.getElementById('openai-connections-notice');
    const refreshBtn = document.getElementById('refresh-tokens-btn');
    const accessBlock = document.getElementById('oauth-access-block');
    const staticCard = document.getElementById('static-oauth-card');
    if (accessBlock) accessBlock.style.display = state.tunnelMode === 'openai' ? 'none' : '';
    if (staticCard) staticCard.style.display = state.tunnelMode === 'openai' ? 'none' : '';
    if (!listEl) return;
    const zh = isZh();

    if (state.tunnelMode === 'openai') {
      if (heading) heading.textContent = zh ? '活跃授权会话' : 'Active Authorizations';
      if (openaiNotice) openaiNotice.style.display = 'block';
      if (tokensContainer) tokensContainer.style.display = 'none';
      if (refreshBtn) refreshBtn.style.display = 'none';
      return;
    }

    if (openaiNotice) openaiNotice.style.display = 'none';
    if (tokensContainer) tokensContainer.style.display = 'block';
    if (refreshBtn) refreshBtn.style.display = 'inline-flex';

    const tokens = Array.isArray(activeTokensCache) ? activeTokensCache : [];
    if (heading) {
      heading.textContent = zh ? `活跃授权会话 (${tokens.length})` : `Active Authorizations (${tokens.length})`;
    }
    listEl.replaceChildren();

    if (tokens.length === 0) {
      const empty = document.createElement('div');
      empty.className = 'surface-pad';
      const title = document.createElement('div');
      title.style.fontWeight = '600';
      title.style.color = 'var(--text-secondary)';
      title.textContent = t('No active tokens');
      const detail = document.createElement('div');
      detail.className = 'pref-hint';
      detail.textContent = t('Tokens will appear here after an MCP client completes authorization.');
      empty.append(title, detail);
      listEl.appendChild(empty);
      return;
    }

    const fragment = document.createDocumentFragment();
    for (const tokenInfo of tokens) {
      const row = document.createElement('div');
      row.className = 'token-row';

      const info = document.createElement('div');
      info.style.minWidth = '0';

      const clientEl = document.createElement('div');
      clientEl.className = 'token-client';
      clientEl.textContent = tokenInfo.client_id || 'unknown-client';

      const sub = document.createElement('div');
      sub.className = 'token-sub';
      const issuedSpan = document.createElement('span');
      const issuedTime = tokenInfo.issuedAt ? new Date(tokenInfo.issuedAt).toLocaleTimeString() : '—';
      issuedSpan.textContent = `${t('Issued')} ${issuedTime}`;

      const durBadge = document.createElement('span');
      durBadge.className = 'pill-tag';
      durBadge.textContent = tokenInfo.duration || '24h';

      const validBadge = document.createElement('span');
      validBadge.className = 'pill-tag is-success';
      validBadge.textContent = t('Active');

      sub.append(issuedSpan, durBadge, validBadge);
      info.append(clientEl, sub);

      const revokeBtn = document.createElement('button');
      revokeBtn.type = 'button';
      revokeBtn.className = 'btn btn-danger-ghost';
      revokeBtn.textContent = t('Revoke');
      revokeBtn.addEventListener('click', async () => {
        revokeBtn.disabled = true;
        revokeBtn.classList.add('is-loading');
        try {
          await window.api.revokeToken(tokenInfo.token);
          showToast(t('Token revoked'), 'success');
          await refreshTokens();
        } catch (err) {
          console.error('Failed to revoke token:', err);
          showToast(t('Failed to revoke token'), 'error');
          revokeBtn.disabled = false;
          revokeBtn.classList.remove('is-loading');
        }
      });

      row.append(info, revokeBtn);
      fragment.appendChild(row);
    }
    listEl.appendChild(fragment);
  }

  /* =====================================================================
     CAPABILITIES & PI CODEMODE
     ===================================================================== */
  function isSwitchChecked(id) {
    return document.getElementById(id)?.getAttribute('aria-checked') === 'true';
  }

  function setSwitchChecked(id, checked) {
    const el = document.getElementById(id);
    if (el) el.setAttribute('aria-checked', String(!!checked));
  }

  function getSelectedDefaultToolNames() {
    return Array.from(document.querySelectorAll('#default-tools-list .default-tool-checkbox:checked'))
      .map(input => input.value)
      .sort();
  }

  function updateDefaultToolsSummary() {
    const summary = document.getElementById('default-tools-summary');
    if (!summary) return;
    if (isSwitchChecked('pi-enabled-toggle')) {
      summary.textContent = t('Superseded by Pi tools');
      return;
    }
    const enabled = isSwitchChecked('default-capabilities-toggle');
    if (!enabled) {
      summary.textContent = isZh() ? '已停用' : 'Disabled';
      return;
    }
    const selected = getSelectedDefaultToolNames().length;
    const available = defaultCapabilityTools.length;
    summary.textContent = isZh()
      ? `${selected} / ${available} 已启用`
      : `${selected} / ${available} enabled`;
  }

  function renderDefaultCapabilityTools(catalog = defaultCapabilityTools, selected = null) {
    const list = document.getElementById('default-tools-list');
    if (!list) return;
    const effectiveCatalog = Array.isArray(catalog) && catalog.length > 0
      ? catalog
      : DEFAULT_CAPABILITY_CATALOG_FALLBACK;
    defaultCapabilityTools = effectiveCatalog;

    const selectedNames = selected !== null
      ? new Set(Array.isArray(selected) ? selected : [])
      : new Set(getSelectedDefaultToolNames());

    list.replaceChildren();
    const fragment = document.createDocumentFragment();
    for (const tool of defaultCapabilityTools) {
      const cell = document.createElement('label');
      cell.className = 'core-tool-cell';

      const cb = document.createElement('input');
      cb.type = 'checkbox';
      cb.className = 'tool-check default-tool-checkbox';
      cb.value = tool.name;
      cb.checked = selectedNames.has(tool.name);
      cb.addEventListener('change', () => {
        updateDefaultToolsSummary();
        renderCodemodeMeter();
        renderConnectWorkspace();
        updateDirtyState();
      });

      const body = document.createElement('div');
      const nameEl = document.createElement('div');
      nameEl.className = 'tool-name';
      nameEl.textContent = tool.name;
      const descEl = document.createElement('div');
      descEl.className = 'tool-desc-1line';
      descEl.textContent = t(tool.description || '');
      body.append(nameEl, descEl);

      cell.append(cb, body);
      fragment.appendChild(cell);
    }
    if (defaultCapabilityTools.length === 0) {
      const empty = document.createElement('div');
      empty.className = 'pi-tools-empty';
      empty.textContent = t('No default capabilities available.');
      fragment.appendChild(empty);
    }
    list.appendChild(fragment);
    updateDefaultToolsSummary();
  }

  function extractMcpNamespace(toolName) {
    const match = /^mcp__([A-Za-z0-9_]+)__.+$/.exec(String(toolName || ''));
    return match && match[1] && !String(toolName).endsWith('__*') ? `mcp__${match[1]}` : null;
  }

  function isPiToolSelectedInSet(selectedSet, toolName) {
    if (selectedSet.has(toolName)) return true;
    const ns = extractMcpNamespace(toolName);
    return Boolean(ns && selectedSet.has(`${ns}__*`));
  }

  function getPiToolPlugin(tool) {
    const mcpMatch = /^mcp__([A-Za-z0-9_]+)__.+$/.exec(String(tool?.name || ''));
    if (mcpMatch?.[1]) return `MCP: ${mcpMatch[1]}`;
    const sourceInfo = tool?.sourceInfo || {};
    const source = String(sourceInfo.source || '').trim();
    const sourcePath = String(sourceInfo.path || '').trim();

    if (source === 'builtin') return 'Pi Built-in';
    if (source.startsWith('npm:')) {
      const pkg = source.slice('npm:'.length).trim();
      if (pkg) return pkg;
    }
    if (source && !['auto', 'local', 'cli'].includes(source) && !source.startsWith('git:')) {
      return source;
    }

    const normalizedPath = sourcePath.replace(/\\/g, '/');
    const nodeModulesMatch = normalizedPath.match(/\/node_modules\/((?:@[^/]+\/)?[^/]+)/);
    if (nodeModulesMatch?.[1]) return nodeModulesMatch[1];

    const extensionMatch = normalizedPath.match(/\/extensions\/([^/]+)/);
    if (extensionMatch?.[1]) return extensionMatch[1].replace(/\.(?:[cm]?[jt]sx?)$/i, '');

    if (source.startsWith('git:')) {
      const gitSource = source.slice('git:'.length).split('#')[0].replace(/\/+$/, '');
      const gitName = gitSource.split(/[/:]/).filter(Boolean).pop()?.replace(/\.git$/i, '');
      if (gitName) return gitName;
    }

    const pathParts = normalizedPath.split('/').filter(Boolean);
    const fileName = pathParts.pop() || '';
    const fileStem = fileName.replace(/\.(?:[cm]?[jt]sx?)$/i, '');
    if (fileStem && fileStem !== 'index') return fileStem;
    if (pathParts.length) return pathParts[pathParts.length - 1];
    return source || 'Unknown source';
  }

  function isSelectablePiToolName(name) {
    return Boolean(name) && name !== 'codemode' && !String(name).startsWith('mcp__');
  }

  function getSelectablePiCatalog() {
    return piCapabilityTools.filter(tool => isSelectablePiToolName(tool?.name));
  }

  function getSelectedPiToolNames() {
    if (!piCapabilitiesLoaded) {
      return Array.from(savedSnapshot?.piTools || [])
        .filter(isSelectablePiToolName)
        .sort();
    }
    return Array.from(document.querySelectorAll('#pi-tools-list .pi-tool-checkbox:checked'))
      .map(input => input.value)
      .sort();
  }

  function getComparableSavedPiTools() {
    const raw = Array.isArray(savedSnapshot?.piTools) ? savedSnapshot.piTools : [];
    if (!piCapabilitiesLoaded) {
      return raw.filter(isSelectablePiToolName).sort();
    }
    const savedSet = new Set(raw);
    return getSelectablePiCatalog()
      .filter(tool => savedSet.has(tool.name))
      .map(tool => tool.name)
      .sort();
  }

  function buildPersistedPiTools() {
    if (!piCapabilitiesLoaded) {
      return Array.from(savedSnapshot?.piTools || [])
        .filter(isSelectablePiToolName)
        .sort();
    }
    return getSelectedPiToolNames();
  }

  function estimatePiToolSchemaTokens(toolName) {
    const tool = piCapabilityTools.find(item => item.name === toolName);
    if (!tool) return 180;
    const paramBytes = tool.parameters ? JSON.stringify(tool.parameters).length : 60;
    const descBytes = String(tool.description || '').length;
    return Math.max(95, Math.round((paramBytes + descBytes + 70) / 4));
  }

  function renderCodemodeMeter() {
    const titleEl = document.getElementById('meter-title');
    const statsEl = document.getElementById('meter-stats');
    const fillEl = document.getElementById('meter-fill');
    const captionEl = document.getElementById('meter-caption');
    const sidebarBadge = document.getElementById('sidebar-codemode-badge');
    const heroPill = document.getElementById('hero-codemode-pill');

    const coreEnabled = isSwitchChecked('default-capabilities-toggle');
    const coreSelected = coreEnabled ? getSelectedDefaultToolNames() : [];
    const piEnabled = isSwitchChecked('pi-enabled-toggle');
    const effectivePiSelected = piEnabled ? getSelectedPiToolNames() : [];

    const coreTokens = coreSelected.length * 220;
    const mcpToolTotal = getActiveMcpToolTotal();
    const codemodeToolPresent = piCapabilitiesLoaded && piCapabilityTools.some(tool => tool.name === 'codemode');
    const codemodeSchemaTokens = codemodeToolPresent
      ? estimatePiToolSchemaTokens('codemode')
      : (effectivePiSelected.length > 0 ? Math.min(3100, 680 + effectivePiSelected.length * 80) : 520);
    const directSet = computeHybridDirectSet(effectivePiSelected);
    const directFileNames = effectivePiSelected.filter(name => directSet.has(name));
    const directFileTokens = directFileNames.reduce((sum, name) => sum + estimatePiToolSchemaTokens(name), 0);
    const piSelectedTokens = effectivePiSelected.reduce((sum, name) => sum + estimatePiToolSchemaTokens(name), 0);
    const unbundledMcpTokens = mcpToolTotal * 260;
    const fullDirectBaseline = Math.max(
      piSelectedTokens + unbundledMcpTokens + 460,
      codemodeSchemaTokens + directFileTokens,
      340
    );

    const zh = isZh();
    const versionBadge = state.piVersion ? `Pi ${state.piVersion}` : 'Pi';

    let exposedTools = coreSelected.length;
    let tokens = coreTokens;
    let title = '';
    let badgeText = '';
    let captionNodes = [];

    if (!piEnabled) {
      title = zh ? 'Aura 系统核心工具（默认兜底）' : 'Aura System Core Tools (Default)';
      badgeText = zh ? '核心' : 'Core';
      exposedTools = coreSelected.length;
      tokens = coreTokens;
      captionNodes = zh
        ? [`当前暴露 ${coreSelected.length} 个 Aura 原生系统工具；开启 Pi 能力注册表后将自动由 Pi 工具接管覆盖并启用 `]
        : [`Exposing ${coreSelected.length} Aura system tool${coreSelected.length === 1 ? '' : 's'}. Enabling Pi Registry automatically supersedes them and activates `];
      captionNodes.push({ tag: 'code', text: 'codemode' });
      captionNodes.push('。');
    } else if (state.codemode === 'only') {
      exposedTools = 1;
      tokens = codemodeSchemaTokens;
      title = zh ? '仅 Codemode 极简暴露（单入口沙箱）' : 'Codemode-Only Minimal Surface';
      badgeText = zh ? '仅沙箱' : 'Only';
      captionNodes = zh
        ? ['客户端 ', { tag: 'code', text: 'tools/list' }, ' 仅暴露唯一 ', { tag: 'code', text: 'codemode' }, ` 入口（Aura 原生工具已自动屏蔽）；${effectivePiSelected.length} 个 Pi 工具${mcpToolTotal > 0 ? `与 ${mcpToolTotal} 个子 MCP 工具` : ''}全部合入 QuickJS 沙箱调用。`]
        : ['Collapses ', { tag: 'code', text: 'tools/list' }, ' to ', { tag: 'code', text: 'codemode' }, ` only (Aura Core superseded). ${effectivePiSelected.length} Pi tools${mcpToolTotal > 0 ? ` + ${mcpToolTotal} sub-MCP tools` : ''} run inside QuickJS.`];
    } else {
      exposedTools = 1 + directFileNames.length;
      tokens = codemodeSchemaTokens + directFileTokens;
      const sandboxCount = Math.max(0, effectivePiSelected.length - directFileNames.length);
      title = zh ? '混合模式（Codemode 置顶 + 直连文件编辑）' : 'Hybrid Exposure (Codemode First + Direct File Tools)';
      badgeText = zh ? '混合' : 'Hybrid';
      captionNodes = zh
        ? ['置顶常驻暴露 ', { tag: 'code', text: 'codemode' }, ` 与 ${directFileNames.length} 个精准文件工具（Aura 原生工具已自动接管屏蔽），其余 ${sandboxCount} 个命令/搜索工具${mcpToolTotal > 0 ? `及 ${mcpToolTotal} 个子 MCP 工具` : ''}全部合入沙箱。`]
        : ['Places ', { tag: 'code', text: 'codemode' }, ` first alongside ${directFileNames.length} direct file tools (superseding Aura Core), merging ${sandboxCount} search/shell tools${mcpToolTotal > 0 ? ` and ${mcpToolTotal} sub-MCP tools` : ''} into QuickJS.`];
    }

    const savedPct = piEnabled && fullDirectBaseline > tokens
      ? Math.max(0, Math.round((1 - tokens / fullDirectBaseline) * 100))
      : 0;
    const fillPct = tokens === 0
      ? 4
      : Math.max(8, Math.min(100, Math.round((tokens / Math.max(fullDirectBaseline, 340)) * 100)));

    if (titleEl) titleEl.textContent = title;
    if (statsEl) {
      const toolLabel = zh ? `${exposedTools} 暴露` : `${exposedTools} exposed`;
      const tokenLabel = `~${tokens.toLocaleString()} tokens`;
      statsEl.textContent = savedPct > 0
        ? `${toolLabel} · ${tokenLabel} · ${zh ? `节省 ${savedPct}%` : `${savedPct}% saved`}`
        : `${toolLabel} · ${tokenLabel}`;
    }
    if (fillEl) fillEl.style.width = `${fillPct}%`;
    if (captionEl) {
      captionEl.replaceChildren();
      for (const node of captionNodes) {
        if (typeof node === 'string') captionEl.appendChild(document.createTextNode(node));
        else {
          const el = document.createElement(node.tag);
          el.textContent = node.text;
          captionEl.appendChild(el);
        }
      }
    }
    if (sidebarBadge) {
      sidebarBadge.textContent = badgeText;
      sidebarBadge.className = `nav-badge ${piEnabled ? 'is-cyan' : ''}`.trim();
    }
    if (heroPill) {
      heroPill.textContent = piEnabled
        ? (zh ? `${versionBadge} · ${badgeText}` : `${versionBadge} · ${badgeText} Codemode`)
        : (zh ? 'Aura 核心工具' : 'Aura Core Only');
      heroPill.className = `pill-tag ${piEnabled ? 'is-cyan' : ''}`.trim();
    }
  }

  function populatePiToolPluginFilter() {
    const select = document.getElementById('pi-tools-plugin-select');
    if (!select) return;
    const previous = select.value || 'all';
    const selectable = getSelectablePiCatalog();
    const counts = new Map();
    for (const tool of selectable) {
      const plugin = getPiToolPlugin(tool);
      counts.set(plugin, (counts.get(plugin) || 0) + 1);
    }

    const plugins = Array.from(counts.keys()).sort((a, b) => {
      if (a === 'Pi Built-in') return -1;
      if (b === 'Pi Built-in') return 1;
      return a.localeCompare(b);
    });

    select.replaceChildren();
    const mkOption = (value, label, count) => {
      const opt = document.createElement('option');
      opt.value = value;
      opt.textContent = `${label} (${count})`;
      return opt;
    };
    select.appendChild(mkOption('all', t('All plugins'), selectable.length));
    for (const plugin of plugins) {
      select.appendChild(mkOption(plugin, t(plugin), counts.get(plugin)));
    }
    select.value = plugins.includes(previous) || previous === 'all' ? previous : 'all';
  }

  function getVisiblePiToolCheckboxes() {
    return Array.from(document.querySelectorAll('#pi-tools-list .pi-tool-checkbox'))
      .filter(input => input.closest('.pi-tool-row')?.style.display !== 'none');
  }

  function updatePiToolsBulkButtons() {
    const selectBtn = document.getElementById('pi-tools-select-visible-btn');
    const clearBtn = document.getElementById('pi-tools-clear-visible-btn');
    if (!selectBtn || !clearBtn) return;
    const boxes = getVisiblePiToolCheckboxes();
    selectBtn.disabled = !piCapabilitiesLoaded || boxes.length === 0 || boxes.every(input => input.checked);
    clearBtn.disabled = !piCapabilitiesLoaded || boxes.length === 0 || boxes.every(input => !input.checked);
  }

  function updatePiToolsSummary() {
    const summary = document.getElementById('pi-tools-summary');
    if (!summary) return;
    if (!piCapabilitiesLoaded) {
      const savedCount = (savedSnapshot?.piTools || [])
        .filter(name => name !== 'codemode' && !String(name).startsWith('mcp__'))
        .length;
      summary.textContent = isZh()
        ? `${savedCount} 个已保存 · 点击「重新加载」检查工具列表`
        : `${savedCount} saved · click Reload to inspect registry`;
      updatePiToolsBulkButtons();
      return;
    }
    const enabledCount = getSelectedPiToolNames().length;
    const totalCount = getSelectablePiCatalog().length;
    const visibleCount = getVisiblePiToolCheckboxes().length;
    summary.textContent = isZh()
      ? `${enabledCount} 个已启用 · 显示 ${visibleCount} / ${totalCount} 个工具`
      : `${enabledCount} enabled · ${visibleCount} shown (${totalCount} total)`;
    updatePiToolsBulkButtons();
  }

  function filterPiTools(query = document.getElementById('pi-tools-search')?.value || '') {
    const q = String(query || '').trim().toLowerCase();
    const selectedPlugin = document.getElementById('pi-tools-plugin-select')?.value || 'all';
    const rows = Array.from(document.querySelectorAll('#pi-tools-list .pi-tool-row'));
    let visible = 0;
    for (const row of rows) {
      const matchesSearch = !q || String(row.dataset.searchText || '').includes(q);
      const matchesPlugin = selectedPlugin === 'all' || row.dataset.plugin === selectedPlugin;
      const show = matchesSearch && matchesPlugin;
      row.style.display = show ? '' : 'none';
      if (show) visible += 1;
    }
    const empty = document.getElementById('pi-tools-filter-empty');
    if (empty) empty.style.display = rows.length > 0 && visible === 0 ? 'block' : 'none';
    updatePiToolsSummary();
  }

  function renderPiPlaceholder() {
    const list = document.getElementById('pi-tools-list');
    if (!list) return;
    list.replaceChildren();
    const empty = document.createElement('div');
    empty.className = 'pi-tools-empty';
    empty.textContent = isZh()
      ? '开启「启用 Pi 能力注册表」或点击「重新加载」探测本地 Pi 工具。'
      : 'Enable Pi Capabilities Registry or click Reload to probe available Pi tools.';
    list.appendChild(empty);
    updatePiToolsSummary();
  }

  function renderPiCapabilityTools(result, { preserveTools = false } = {}) {
    const list = document.getElementById('pi-tools-list');
    const versionBadge = document.getElementById('pi-version-label');
    const piEngineEl = document.getElementById('pref-pi-engine');
    if (!list) return;

    const previouslySelected = piCapabilitiesLoaded
      ? new Set(getSelectedPiToolNames())
      : new Set(Array.isArray(savedSnapshot?.piTools) ? savedSnapshot.piTools : []);

    if (!preserveTools) {
      piCapabilityTools = Array.isArray(result?.tools) ? result.tools : [];
      piMcpServers = Array.isArray(result?.mcpServers) ? result.mcpServers : [];
      piCapabilitiesLoaded = true;
      state.piVersion = result?.available && result?.version ? String(result.version) : '';
    }
    renderSubMcpPills();

    if (versionBadge) {
      versionBadge.textContent = state.piVersion ? `Pi ${state.piVersion}` : (result?.available ? 'Pi' : t('Pi unavailable'));
    }
    if (piEngineEl) {
      piEngineEl.textContent = state.piVersion
        ? `@earendil-works/pi-coding-agent ${state.piVersion} (QuickJS Codemode)`
        : '@earendil-works/pi-coding-agent (QuickJS Codemode)';
    }

    populatePiToolPluginFilter();
    list.replaceChildren();

    if (!result?.available) {
      const empty = document.createElement('div');
      empty.className = 'pi-tools-empty';
      empty.textContent = `${t('Pi unavailable')}: ${result?.error || t('installation not found')}`;
      list.appendChild(empty);
      updatePiToolsSummary();
      renderCodemodeMeter();
      updateDirtyState();
      return;
    }

    if (piCapabilityTools.length === 0) {
      const empty = document.createElement('div');
      empty.className = 'pi-tools-empty';
      empty.textContent = t('No Pi tools discovered.');
      list.appendChild(empty);
      updatePiToolsSummary();
      renderCodemodeMeter();
      updateDirtyState();
      return;
    }

    const selectableTools = getSelectablePiCatalog();
    const currentHybridDirect = computeHybridDirectSet(
      selectableTools.filter(tool => isPiToolSelectedInSet(previouslySelected, tool.name)).map(t => t.name)
    );
    const fragment = document.createDocumentFragment();
    for (const tool of selectableTools) {
      const row = document.createElement('div');
      row.className = 'pi-tool-row';
      const plugin = getPiToolPlugin(tool);
      const sourceInfo = tool.sourceInfo || {};
      row.dataset.plugin = plugin;
      row.dataset.searchText = [
        tool.name,
        tool.description,
        plugin,
        sourceInfo.source,
        sourceInfo.path,
        sourceInfo.scope,
        sourceInfo.origin
      ]
        .filter(Boolean)
        .join(' ')
        .toLowerCase();

      const checkbox = document.createElement('input');
      checkbox.type = 'checkbox';
      checkbox.className = 'tool-check pi-tool-checkbox';
      checkbox.value = tool.name;
      checkbox.id = `pi-tool-${String(tool.name || '').replace(/[^A-Za-z0-9_-]/g, '-')}`;
      checkbox.checked = isPiToolSelectedInSet(previouslySelected, tool.name);
      checkbox.addEventListener('change', () => {
        updatePiToolsSummary();
        renderCodemodeMeter();
        renderConnectWorkspace();
        updateDirtyState();
      });

      const content = document.createElement('div');
      const label = document.createElement('label');
      label.className = 'pi-tool-label';
      label.htmlFor = checkbox.id;

      const top = document.createElement('div');
      top.className = 'pi-tool-top';
      const badges = document.createElement('div');
      badges.className = 'pi-tool-badges';

      const nameEl = document.createElement('span');
      nameEl.className = 'tool-name';
      nameEl.textContent = tool.name;
      badges.appendChild(nameEl);

      const pluginPill = document.createElement('span');
      pluginPill.className = 'pill-tag';
      pluginPill.textContent = t(plugin);
      badges.appendChild(pluginPill);

      if (currentHybridDirect.has(tool.name)) {
        const directBadge = document.createElement('span');
        directBadge.className = 'pill-tag is-cyan';
        directBadge.textContent = t('Direct in Hybrid');
        badges.appendChild(directBadge);
      }

      top.appendChild(badges);

      const descText = String(tool.description || t('No description provided.'));
      const descEl = document.createElement('div');
      descEl.className = 'pi-tool-desc';
      descEl.textContent = descText;

      label.append(top, descEl);
      content.appendChild(label);

      if (descText.length > 96 || descText.includes('\n')) {
        const expandBtn = document.createElement('button');
        expandBtn.type = 'button';
        expandBtn.className = 'expand-link';
        expandBtn.setAttribute('aria-expanded', 'false');
        expandBtn.textContent = t('Details');
        expandBtn.addEventListener('click', () => {
          const expanded = row.classList.toggle('is-expanded');
          expandBtn.setAttribute('aria-expanded', String(expanded));
          expandBtn.textContent = t(expanded ? 'Less' : 'Details');
        });
        content.appendChild(expandBtn);
      }

      row.append(checkbox, content);
      fragment.appendChild(row);
    }

    const filterEmpty = document.createElement('div');
    filterEmpty.id = 'pi-tools-filter-empty';
    filterEmpty.className = 'pi-tools-empty';
    filterEmpty.textContent = t('No matching Pi tools.');
    filterEmpty.style.display = 'none';
    fragment.appendChild(filterEmpty);

    list.appendChild(fragment);
    filterPiTools(document.getElementById('pi-tools-search')?.value || '');
    renderCodemodeMeter();
    renderConnectWorkspace();
    updateDirtyState();
  }

  async function ensurePiCapabilitiesLoaded({ forceReload = false } = {}) {
    if (forceReload) piCapabilitiesLoaded = false;
    if (piCapabilitiesLoaded) return;
    if (piCapabilitiesLoadPromise) return piCapabilitiesLoadPromise;

    const reloadBtn = document.getElementById('pi-tools-reload-btn');
    const list = document.getElementById('pi-tools-list');
    if (reloadBtn) {
      reloadBtn.disabled = true;
      reloadBtn.classList.add('is-loading');
    }
    if (list) {
      const loading = document.createElement('div');
      loading.className = 'pi-tools-empty';
      loading.textContent = t('Loading Pi tool registry...');
      list.replaceChildren(loading);
    }

    const fetchCall = forceReload && typeof window.api.reloadPiWorker === 'function'
      ? window.api.reloadPiWorker()
      : window.api.getPiCapabilities();

    piCapabilitiesLoadPromise = fetchCall
      .then(result => {
        renderPiCapabilityTools(result);
        if (forceReload && result?.available) {
          showToast(isZh() ? 'Pi 工作进程与 MCP 工具已热重载' : 'Pi worker & MCP tools hot-reloaded', 'success');
        }
      })
      .catch(error => renderPiCapabilityTools({ available: false, tools: [], error: error?.message || String(error) }))
      .finally(() => {
        piCapabilitiesLoadPromise = null;
        if (reloadBtn) {
          reloadBtn.disabled = false;
          reloadBtn.classList.remove('is-loading');
        }
      });
    return piCapabilitiesLoadPromise;
  }

  function currentMcpInstructionDefault(
    piEnabled = isSwitchChecked('pi-enabled-toggle'),
    codemodeMode = state.codemode
  ) {
    if (!piEnabled) return mcpInstructionDefaults.basic || '';
    if (codemodeMode === 'only') {
      return mcpInstructionDefaults.codemodeOnly || mcpInstructionDefaults.only || '';
    }
    return mcpInstructionDefaults.codemodeHybrid || mcpInstructionDefaults.hybrid || '';
  }

  function isBuiltInInstructionPreset(text) {
    const trimmed = String(text || '').trim();
    if (!trimmed) return true;
    const presets = [
      mcpInstructionDefaults.basic,
      mcpInstructionDefaults.pi,
      mcpInstructionDefaults.codemodeOnly,
      mcpInstructionDefaults.codemodeHybrid
    ].filter(Boolean).map(s => s.trim());
    if (presets.includes(trimmed)) return true;
    return (
      (trimmed.startsWith('Aura local MCP bridge (') && trimmed.includes('- Sandbox boundaries:')) ||
      (trimmed.startsWith('You are connected to the Aura') &&
        (trimmed.includes('Please follow these principles:') ||
          trimmed.includes('Please strictly adhere to the following execution rules:'))) ||
      ((trimmed.startsWith('你已连接 Aura 本地 MCP 服务器。') || trimmed.startsWith('你已接入 Aura')) &&
        (trimmed.includes('在与我交互时，请遵循以下原则：') ||
          trimmed.includes('请严格遵守以下执行规范：')))
    );
  }

  function updateDisclosureToggleLabel(btn, label) {
    if (!btn || !label) return;
    const expanded = btn.getAttribute('aria-expanded') === 'true';
    const key = expanded ? 'Collapse' : 'Expand';
    label.dataset.enText = key;
    label.textContent = t(key);
  }

  function syncDisclosureToggleLabels() {
    const pairs = [
      ['pi-install-guide-btn', 'pi-install-guide-toggle-label'],
      ['core-tools-disclosure-btn', 'core-tools-toggle-label'],
      ['pi-tools-disclosure-btn', 'pi-tools-toggle-label'],
      ['local-sandbox-disclosure-btn', 'local-sandbox-toggle-label'],
      ['instructions-disclosure-btn', 'instructions-toggle-label'],
      ['cf-named-guide-btn', 'cf-named-guide-toggle-label'],
      ['ts-funnel-guide-btn', 'ts-funnel-guide-toggle-label']
    ];
    for (const [btnId, labelId] of pairs) {
      updateDisclosureToggleLabel(document.getElementById(btnId), document.getElementById(labelId));
    }
  }

  function updateInstructionsToggleLabel() {
    syncDisclosureToggleLabels();
  }

  /**
   * Render numbered step cards with copyable command blocks into a disclosure body.
   */
  function renderGuideSteps(container, steps) {
    if (!container) return;
    const zh = isZh();
    container.textContent = '';
    steps.forEach(step => {
      const block = document.createElement('div');
      block.style.cssText = 'display:flex;flex-direction:column;gap:6px;padding:10px 12px;border-radius:8px;background:var(--bg-well);';
      const head = document.createElement('div');
      head.style.cssText = 'display:flex;align-items:center;justify-content:space-between;gap:8px;';
      const titleEl = document.createElement('strong');
      titleEl.style.cssText = 'font-size:12.5px;color:var(--text-primary);';
      titleEl.textContent = step.title;
      const copyBtn = document.createElement('button');
      copyBtn.type = 'button';
      copyBtn.className = 'btn btn-sm';
      copyBtn.textContent = zh ? '复制' : 'Copy';
      let resetTimer = null;
      copyBtn.addEventListener('click', async () => {
        try {
          await navigator.clipboard.writeText(step.cmd);
          if (resetTimer) clearTimeout(resetTimer);
          copyBtn.textContent = t('Copied ✓');
          copyBtn.classList.add('is-success');
          resetTimer = setTimeout(() => {
            copyBtn.textContent = isZh() ? '复制' : 'Copy';
            copyBtn.classList.remove('is-success');
            resetTimer = null;
          }, 1400);
        } catch {
          showToast(t('Copy Failed'), 'error');
        }
      });
      head.append(titleEl, copyBtn);

      const pre = document.createElement('pre');
      pre.style.cssText = 'margin:0;padding:8px 10px;border-radius:6px;background:var(--bg-surface);border:1px solid var(--border-subtle);font-family:var(--font-mono);font-size:12px;line-height:1.5;overflow-x:auto;user-select:text;-webkit-user-select:text;color:var(--text-primary);';
      pre.textContent = step.cmd;

      const note = document.createElement('div');
      note.className = 'pref-hint';
      note.style.marginTop = '0';
      note.textContent = step.note;

      block.append(head, pre, note);
      container.appendChild(block);
    });
  }

  /**
   * Render step-by-step Pi CLI installation guide into #pi-install-guide-body.
   */
  function renderPiInstallGuide() {
    const body = document.getElementById('pi-install-guide-body');
    if (!body) return;
    const zh = isZh();
    const verifyCmd = state.platform === 'windows' ? 'where pi' : 'which pi';
    const steps = zh ? [
      {
        title: '1. 检查 Node.js 版本（需 >= 22.19）',
        cmd: 'node -v',
        note: '需 Node.js >= 22.19 才可运行 Pi 1.5+ 原生 Codemode。'
      },
      {
        title: '2. 全局安装 Pi Coding Agent',
        cmd: 'npm install -g @earendil-works/pi-coding-agent',
        note: '也可使用 pnpm add -g @earendil-works/pi-coding-agent 进行全局安装。'
      },
      {
        title: '3. 验证路径并在 Aura 中加载',
        cmd: verifyCmd,
        note: '安装完成后，上方「Pi 程序路径」留空即可自动检测（展开下方 Pi 工具列表并点击「重新加载」），或将命令输出路径粘贴到上方输入框。'
      }
    ] : [
      {
        title: '1. Check Node.js version (requires >= 22.19)',
        cmd: 'node -v',
        note: 'Node.js >= 22.19 is required to run Pi 1.5+ native Codemode.'
      },
      {
        title: '2. Install Pi Coding Agent globally',
        cmd: 'npm install -g @earendil-works/pi-coding-agent',
        note: 'You can also install globally with pnpm add -g @earendil-works/pi-coding-agent.'
      },
      {
        title: '3. Verify binary path and reload in Aura',
        cmd: verifyCmd,
        note: 'After installation, leave "Pi Binary Path" blank above for auto-detection (expand the Pi tools list below and click "Reload"), or paste the printed path into the input above.'
      }
    ];
    renderGuideSteps(body, steps);
  }

  /**
   * Render step-by-step Cloudflare Named Tunnel guide into #cf-named-guide-body.
   */
  function renderCloudflareNamedGuide() {
    const cfGuideBody = document.getElementById('cf-named-guide-body');
    if (!cfGuideBody) return;
    const zh = isZh();
    const isWin = state.platform === 'windows';
    const cfDir = isWin ? '%USERPROFILE%\\.cloudflared\\' : '~/.cloudflared/';
    const credExample = isWin
      ? 'C:\\Users\\<YOUR-USER>\\.cloudflared\\<TUNNEL-ID>.json'
      : (state.platform === 'linux'
        ? '/home/<YOUR-USER>/.cloudflared/<TUNNEL-ID>.json'
        : '/Users/<YOUR-USER>/.cloudflared/<TUNNEL-ID>.json');
    const rawUrl = (document.getElementById('mcp-url')?.value || savedSnapshot?.mcpUrl || '').trim();
    let host = 'mcp.yourdomain.com';
    try {
      if (rawUrl) host = new URL(rawUrl.includes('://') ? rawUrl : `https://${rawUrl}`).hostname || host;
    } catch {}
    const port = (document.getElementById('listen-port')?.value || savedSnapshot?.listenPort || '3000').trim() || '3000';
    const configYaml = [
      'tunnel: <TUNNEL-ID>',
      `credentials-file: ${credExample}`,
      'protocol: http2',
      '',
      'ingress:',
      `  - hostname: ${host}`,
      `    service: http://127.0.0.1:${port}`,
      '  - service: http_status:404'
    ].join('\n');

    const steps = zh ? [
      {
        title: '1. 登录 Cloudflare 账号（会打开浏览器授权域名）',
        cmd: 'cloudflared tunnel login',
        note: `授权后会在 ${cfDir} 生成 cert.pem。`
      },
      {
        title: '2. 创建 Named Tunnel（获取 Tunnel ID 与 JSON 凭据）',
        cmd: 'cloudflared tunnel create aura',
        note: `终端会输出 Tunnel ID（UUID）并自动生成 ${cfDir}<TUNNEL-ID>.json 凭据文件。`
      },
      {
        title: `3. 手动创建或编辑 ${cfDir}config.yml`,
        cmd: configYaml,
        note: 'config.yml 不会自动生成。请将 <TUNNEL-ID> 与 credentials-file 路径替换为第 2 步输出的实际绝对路径与 UUID，保存后必须在上方「Cloudflare 配置文件」中填写或选择该文件（必填）。建议保留 protocol: http2（Aura 启动时也会默认附加 --protocol http2），避免代理/TUN 或防火墙拦截 UDP QUIC 导致连接超时。'
      },
      {
        title: '4. 绑定域名 DNS（CNAME 指向 Tunnel）',
        cmd: `cloudflared tunnel route dns aura ${host}`,
        note: `也可在 Cloudflare 后台 DNS 手动添加 CNAME 记录（名称填子域名，目标填 <TUNNEL-ID>.cfargotunnel.com，并开启橙云 Proxied）。`
      }
    ] : [
      {
        title: '1. Authenticate cloudflared with your Cloudflare account',
        cmd: 'cloudflared tunnel login',
        note: `Authorizes your domain in the browser and writes ${cfDir}cert.pem.`
      },
      {
        title: '2. Create a Named Tunnel (generates Tunnel ID + credentials JSON)',
        cmd: 'cloudflared tunnel create aura',
        note: `Prints the Tunnel ID (UUID) and writes ${cfDir}<TUNNEL-ID>.json.`
      },
      {
        title: `3. Manually create or edit ${cfDir}config.yml`,
        cmd: configYaml,
        note: 'config.yml is not created automatically. Replace <TUNNEL-ID> and credentials-file with the absolute path & UUID from Step 2, then enter or select it above (required). Keep protocol: http2 (Aura also passes --protocol http2 by default) to avoid QUIC/UDP timeouts behind proxies, TUN adapters, or firewalls.'
      },
      {
        title: '4. Bind your domain DNS (CNAME to Tunnel)',
        cmd: `cloudflared tunnel route dns aura ${host}`,
        note: 'Or add a Proxied CNAME record in Cloudflare DNS pointing to <TUNNEL-ID>.cfargotunnel.com.'
      }
    ];
    renderGuideSteps(cfGuideBody, steps);
  }

  /**
   * Render step-by-step Tailscale Funnel setup guide into #ts-funnel-guide-body.
   */
  function renderTailscaleFunnelGuide() {
    const tsGuideBody = document.getElementById('ts-funnel-guide-body');
    if (!tsGuideBody) return;
    const zh = isZh();
    const funnelPort = String(document.getElementById('funnel-port-select')?.value || savedSnapshot?.funnelPort || '443').trim() || '443';
    const listenPort = String(document.getElementById('listen-port')?.value || savedSnapshot?.listenPort || '3000').trim() || '3000';
    const installCmd = state.platform === 'windows'
      ? 'winget install Tailscale.Tailscale\ntailscale up'
      : (state.platform === 'linux'
        ? 'curl -fsSL https://tailscale.com/install.sh | sh\nsudo tailscale up'
        : 'brew install --cask tailscale\ntailscale up');
    const adminAclSnippet = [
      '"nodeAttrs": [',
      '  {',
      '    "target": ["autogroup:member"],',
      '    "attr": ["funnel"]',
      '  }',
      ']'
    ].join('\n');
    const funnelCmd = `tailscale funnel --https=${funnelPort} http://127.0.0.1:${listenPort}`;

    const steps = zh ? [
      {
        title: '1. 安装并登录 Tailscale',
        cmd: installCmd,
        note: state.platform === 'macos'
          ? '也可通过 Mac App Store 安装 Tailscale（Aura 会自动识别 /Applications/Tailscale.app/Contents/MacOS/Tailscale），安装后打开应用登录或运行 tailscale up。'
          : '安装完成后运行 tailscale up 在浏览器中登录你的 Tailscale 账号。'
      },
      {
        title: '2. 在 Tailscale Admin Console 开启 MagicDNS、HTTPS Certificates 与 Funnel 权限',
        cmd: adminAclSnippet,
        note: '前往 https://login.tailscale.com/admin/dns 开启 MagicDNS 与 HTTPS Certificates；并确认 Access Controls (ACL) 包含上方 funnel 属性。'
      },
      {
        title: '3. 检查本机 *.ts.net 域名',
        cmd: 'tailscale status',
        note: '确认本机已在线并获得永久 <machine>.<tailnet>.ts.net 域名；Aura 切换至 Tailscale Funnel 模式时也会自动探测并回填该公网地址。'
      },
      {
        title: '4. 回到 Aura 点击连接（Connect）',
        cmd: funnelCmd,
        note: '无需手动在终端运行该命令：Aura 会前台托管上述 tailscale funnel 进程，断开或退出时自动撤回公网暴露。首次连接若日志或弹窗提示 https://login.tailscale.com/... 授权链接，在浏览器中打开批准一次即可重新点击 Connect。'
      }
    ] : [
      {
        title: '1. Install and sign in to Tailscale',
        cmd: installCmd,
        note: state.platform === 'macos'
          ? 'You can also install Tailscale from the Mac App Store (Aura automatically detects /Applications/Tailscale.app/Contents/MacOS/Tailscale), then sign in via the app or tailscale up.'
          : 'After installing, run tailscale up and sign in to your Tailscale account in the browser.'
      },
      {
        title: '2. Enable MagicDNS, HTTPS Certificates, and Funnel ACL in Tailscale Admin Console',
        cmd: adminAclSnippet,
        note: 'Open https://login.tailscale.com/admin/dns to enable MagicDNS and HTTPS Certificates, and verify your Access Controls (ACL) include the funnel attribute above.'
      },
      {
        title: '3. Verify your local *.ts.net domain',
        cmd: 'tailscale status',
        note: 'Confirm this device is online with a permanent <machine>.<tailnet>.ts.net hostname; Aura automatically detects and fills this public URL when Tailscale Funnel mode is selected.'
      },
      {
        title: '4. Return to Aura and click Connect',
        cmd: funnelCmd,
        note: 'You do not need to run this manually: Aura manages tailscale funnel in the foreground and automatically closes public exposure when you disconnect or quit. On first run, if a https://login.tailscale.com/... approval link appears, open and approve it once, then click Connect again.'
      }
    ];
    renderGuideSteps(tsGuideBody, steps);
  }

  /* =====================================================================
     TUNNEL & SANDBOX: DISCOVERY COMBOBOXES, SSL, SHELL POLICY
     ===================================================================== */
  function setMenuVisibility(menu, input, arrow, isVisible) {
    if (!menu || !input || !arrow) return;
    menu.style.display = isVisible ? 'block' : 'none';
    input.setAttribute('aria-expanded', String(isVisible));
    arrow.setAttribute('aria-expanded', String(isVisible));
    menu.setAttribute('aria-hidden', String(!isVisible));
    const row = menu.closest('.pref-row');
    if (row) row.classList.toggle('has-open-dropdown', isVisible);
    if (!isVisible) {
      menu.querySelectorAll('[role="option"]').forEach(option => {
        option.classList.remove('is-active');
        option.setAttribute('aria-selected', 'false');
      });
      delete menu.dataset.activeIndex;
    }
  }

  function getComboboxRefs() {
    return [
      {
        menu: document.getElementById('cf-dropdown-menu'),
        input: document.getElementById('mcp-url'),
        arrow: document.getElementById('cf-hostname-arrow')
      },
      {
        menu: document.getElementById('cf-config-dropdown-menu'),
        input: document.getElementById('cf-config-path'),
        arrow: document.getElementById('cf-config-arrow')
      },
      {
        menu: document.getElementById('openai-binary-dropdown-menu'),
        input: document.getElementById('openai-binary-path'),
        arrow: document.getElementById('openai-binary-arrow')
      },
      {
        menu: document.getElementById('custom-ssl-cert-dropdown-menu'),
        input: document.getElementById('custom-ssl-cert-path'),
        arrow: document.getElementById('custom-ssl-cert-arrow')
      }
    ].filter(ref => ref.menu && ref.input && ref.arrow);
  }

  function closeDropdowns(exceptMenu = null) {
    for (const ref of getComboboxRefs()) {
      if (ref.menu !== exceptMenu) {
        setMenuVisibility(ref.menu, ref.input, ref.arrow, false);
      }
    }
  }

  function setActiveOption(menu, index) {
    const options = Array.from(menu.querySelectorAll('[role="option"]'));
    if (!options.length) return;
    const nextIndex = (index + options.length) % options.length;
    options.forEach((opt, i) => {
      const active = i === nextIndex;
      opt.classList.toggle('is-active', active);
      opt.setAttribute('aria-selected', String(active));
    });
    menu.dataset.activeIndex = String(nextIndex);
  }

  function handleComboboxKeydown(event, menu, input, arrow) {
    const options = Array.from(menu.querySelectorAll('[role="option"]'));
    const isArrowTrigger = event.currentTarget === arrow;
    const isEditableInput = !input.readOnly;
    if (isArrowTrigger && (event.key === 'Enter' || event.key === ' ')) return;
    if (isEditableInput && !isArrowTrigger && (event.key === 'Enter' || event.key === ' ')) return;
    if (event.key === 'Escape') {
      if (menu.style.display === 'block') {
        event.preventDefault();
        setMenuVisibility(menu, input, arrow, false);
        input.focus();
      }
      return;
    }
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End', 'Enter', ' '].includes(event.key)) return;

    if (event.key === 'Enter' || event.key === ' ') {
      if (menu.style.display !== 'block') {
        event.preventDefault();
        if (options.length) {
          closeDropdowns(menu);
          setMenuVisibility(menu, input, arrow, true);
          setActiveOption(menu, 0);
        }
        return;
      }
      const activeIndex = Number(menu.dataset.activeIndex);
      if (Number.isInteger(activeIndex) && options[activeIndex]) {
        event.preventDefault();
        options[activeIndex].click();
      }
      return;
    }

    if (!options.length) return;
    event.preventDefault();
    if (menu.style.display !== 'block') {
      closeDropdowns(menu);
      setMenuVisibility(menu, input, arrow, true);
    }
    const cur = Number(menu.dataset.activeIndex);
    const idx = Number.isInteger(cur) ? cur : 0;
    if (event.key === 'ArrowDown') setActiveOption(menu, idx + 1);
    if (event.key === 'ArrowUp') setActiveOption(menu, idx - 1);
    if (event.key === 'Home') setActiveOption(menu, 0);
    if (event.key === 'End') setActiveOption(menu, options.length - 1);
  }

  function wireCombobox(inputId, arrowId, menuId) {
    const input = document.getElementById(inputId);
    const arrow = document.getElementById(arrowId);
    const menu = document.getElementById(menuId);
    if (!input || !arrow || !menu) return;
    const toggle = () => {
      const visible = menu.style.display === 'block';
      closeDropdowns(visible ? null : menu);
      setMenuVisibility(menu, input, arrow, !visible);
      if (!visible) setActiveOption(menu, 0);
    };
    arrow.addEventListener('click', e => {
      e.stopPropagation();
      toggle();
    });
    input.addEventListener('keydown', e => handleComboboxKeydown(e, menu, input, arrow));
    arrow.addEventListener('keydown', e => handleComboboxKeydown(e, menu, input, arrow));
    setMenuVisibility(menu, input, arrow, false);
  }

  async function populateListenAddresses(selectedAddress = '127.0.0.1') {
    const select = document.getElementById('listen-host');
    if (!select) return;
    const targetAddr = selectedAddress || '127.0.0.1';
    try {
      const addresses = await window.api.getListenAddresses();
      select.replaceChildren();
      let found = false;
      for (const entry of (Array.isArray(addresses) ? addresses : [])) {
        let displayName = entry.name || entry.address;
        const match = displayName.match(/^(.+?)\s*\((.+?)\)$/);
        if (match) {
          displayName = t(match[1]) ? `${t(match[1])} (${match[2]})` : displayName;
        } else {
          displayName = t(displayName) || displayName;
        }
        const opt = document.createElement('option');
        opt.value = entry.address;
        opt.textContent = `${entry.address} · ${displayName}`;
        select.appendChild(opt);
        if (entry.address === targetAddr) found = true;
      }
      if (!found) {
        const fallback = document.createElement('option');
        fallback.value = targetAddr;
        fallback.textContent = `${targetAddr} · ${t('Saved address')}`;
        select.appendChild(fallback);
      }
      select.value = targetAddr;
    } catch (err) {
      console.error('Failed to load listen addresses:', err);
    }
  }

  async function reloadCfHostnames() {
    const urlInput = document.getElementById('mcp-url');
    const cfArrow = document.getElementById('cf-hostname-arrow');
    const menu = document.getElementById('cf-dropdown-menu');
    const configPath = document.getElementById('cf-config-path')?.value || '';
    if (!urlInput || !cfArrow || !menu) return;

    try {
      const cfInfo = await window.api.getCfHostnames(configPath);
      const hostnames = Array.isArray(cfInfo?.hostnames) ? cfInfo.hostnames : [];
      if (hostnames.length > 0) {
        menu.replaceChildren();
        for (const h of hostnames) {
          const item = document.createElement('div');
          item.className = 'combobox-option';
          item.setAttribute('role', 'option');
          item.setAttribute('tabindex', '-1');
          item.setAttribute('aria-selected', 'false');

          const hostSpan = document.createElement('span');
          hostSpan.textContent = `https://${h}`;
          const hintSpan = document.createElement('span');
          hintSpan.style.color = 'var(--text-tertiary)';
          hintSpan.style.fontSize = '11.5px';
          hintSpan.textContent = t('ingress rule');
          item.append(hostSpan, hintSpan);

          item.addEventListener('click', e => {
            e.stopPropagation();
            urlInput.value = `https://${h}`;
            setMenuVisibility(menu, urlInput, cfArrow, false);
            renderConnectWorkspace();
            updateDirtyState();
          });
          menu.appendChild(item);
        }
        cfArrow.style.display = 'flex';
        cfArrow.disabled = false;
      } else {
        cfArrow.style.display = 'none';
      }
    } catch (err) {
      console.error('Failed to load Cloudflare hostnames:', err);
      cfArrow.style.display = 'none';
    }
  }

  async function reloadCfConfigFiles() {
    const configInput = document.getElementById('cf-config-path');
    const configArrow = document.getElementById('cf-config-arrow');
    const menu = document.getElementById('cf-config-dropdown-menu');
    if (!configInput || !configArrow || !menu) return false;

    try {
      const configs = await window.api.discoverCfConfigs();
      if (Array.isArray(configs) && configs.length > 0) {
        let autoFilled = false;
        if (!configInput.value.trim()) {
          configInput.value = configs[0];
          autoFilled = true;
        }
        menu.replaceChildren();
        for (const path of configs) {
          const item = document.createElement('div');
          item.className = 'combobox-option';
          item.setAttribute('role', 'option');
          item.setAttribute('tabindex', '-1');
          item.setAttribute('aria-selected', 'false');

          const pathSpan = document.createElement('span');
          pathSpan.textContent = path;
          const tagSpan = document.createElement('span');
          tagSpan.style.color = 'var(--text-tertiary)';
          tagSpan.style.fontSize = '11.5px';
          tagSpan.textContent = t('Detected');
          item.append(pathSpan, tagSpan);

          item.addEventListener('click', async e => {
            e.stopPropagation();
            configInput.value = path;
            setMenuVisibility(menu, configInput, configArrow, false);
            await reloadCfHostnames();
            updateDirtyState();
          });
          menu.appendChild(item);
        }
        configArrow.style.display = 'flex';
        if (autoFilled) {
          await reloadCfHostnames();
          updateDirtyState();
        }
        return autoFilled;
      } else {
        configArrow.style.display = 'none';
        return false;
      }
    } catch (err) {
      console.error('Failed to discover Cloudflare configs:', err);
      configArrow.style.display = 'none';
      return false;
    }
  }

  async function reloadTunnelBinaries(mode = state.tunnelMode) {
    const binaryInput = document.getElementById('openai-binary-path');
    const binaryArrow = document.getElementById('openai-binary-arrow');
    const menu = document.getElementById('openai-binary-dropdown-menu');
    if (!binaryInput || !binaryArrow || !menu) return;

    try {
      const options = await window.api.discoverTunnelBinaries(mode);
      const entries = Array.isArray(options) ? options : [];
      const detected = entries.find(entry => entry?.detected === true);
      state.detectedTunnelBinary = detected?.path || '';
      menu.replaceChildren();

      const autoOpt = document.createElement('div');
      autoOpt.className = 'combobox-option';
      autoOpt.setAttribute('role', 'option');
      autoOpt.setAttribute('tabindex', '-1');
      autoOpt.setAttribute('aria-selected', 'false');
      const autoText = document.createElement('span');
      autoText.textContent = t('Auto detect (recommended)');
      const autoHint = document.createElement('span');
      autoHint.style.color = 'var(--text-tertiary)';
      autoHint.style.fontSize = '11.5px';
      const fallbackBin = typeof PathUtils.tunnelBinaryFallback === 'function'
        ? PathUtils.tunnelBinaryFallback(mode, state.platform)
        : (mode === 'openai' ? 'tunnel-client' : (mode === 'tailscale-funnel' ? 'tailscale' : 'cloudflared'));
      autoHint.textContent = detected?.path || fallbackBin;
      autoOpt.append(autoText, autoHint);
      autoOpt.addEventListener('click', e => {
        e.stopPropagation();
        binaryInput.value = '';
        setMenuVisibility(menu, binaryInput, binaryArrow, false);
        updateDirtyState();
        if (state.tunnelMode === 'tailscale-funnel') {
          void refreshTailscaleStatus();
        }
      });
      menu.appendChild(autoOpt);

      for (const entry of entries) {
        if (!entry?.path) continue;
        const item = document.createElement('div');
        item.className = 'combobox-option';
        item.setAttribute('role', 'option');
        item.setAttribute('tabindex', '-1');
        item.setAttribute('aria-selected', 'false');

        const pathSpan = document.createElement('span');
        pathSpan.textContent = entry.path;
        const tagSpan = document.createElement('span');
        tagSpan.style.color = entry.detected ? 'var(--success-ink)' : 'var(--text-tertiary)';
        tagSpan.style.fontSize = '11.5px';
        tagSpan.textContent = t(entry.detected ? 'Detected' : 'Common path');
        item.append(pathSpan, tagSpan);

        item.addEventListener('click', e => {
          e.stopPropagation();
          binaryInput.value = entry.path;
          setMenuVisibility(menu, binaryInput, binaryArrow, false);
          updateDirtyState();
          if (state.tunnelMode === 'tailscale-funnel') {
            void refreshTailscaleStatus();
          }
        });
        menu.appendChild(item);
      }
      binaryArrow.style.display = 'flex';
      binaryArrow.disabled = false;
      updateDynamicPlaceholders();
    } catch (err) {
      console.error('Failed to discover tunnel binaries:', err);
      binaryArrow.style.display = 'none';
    }
  }

  async function reloadAcmeCerts() {
    const certInput = document.getElementById('custom-ssl-cert-path');
    const certArrow = document.getElementById('custom-ssl-cert-arrow');
    const menu = document.getElementById('custom-ssl-cert-dropdown-menu');
    const keyInput = document.getElementById('custom-ssl-key-path');
    const mcpUrlInput = document.getElementById('mcp-url');
    if (!certInput || !certArrow || !menu) return;

    try {
      const certs = await window.api.discoverAcmeCerts();
      if (Array.isArray(certs) && certs.length > 0) {
        menu.replaceChildren();
        for (const cert of certs) {
          const item = document.createElement('div');
          item.className = 'combobox-option';
          item.setAttribute('role', 'option');
          item.setAttribute('tabindex', '-1');
          item.setAttribute('aria-selected', 'false');

          const domainSpan = document.createElement('span');
          domainSpan.textContent = `${cert.domain} ${cert.isEcc ? '(ECC)' : ''}`.trim();
          const tagSpan = document.createElement('span');
          tagSpan.style.color = 'var(--text-tertiary)';
          tagSpan.style.fontSize = '11.5px';
          tagSpan.textContent = t('Detected');
          item.append(domainSpan, tagSpan);

          item.addEventListener('click', e => {
            e.stopPropagation();
            certInput.value = cert.certPath || '';
            if (keyInput && cert.keyPath) keyInput.value = cert.keyPath;
            if (mcpUrlInput && (!mcpUrlInput.value || mcpUrlInput.value.includes('mcp.yourdomain.com'))) {
              mcpUrlInput.value = `https://${cert.domain}`;
            }
            setMenuVisibility(menu, certInput, certArrow, false);
            validateCustomSslInputs();
            renderConnectWorkspace();
            updateDirtyState();
          });
          menu.appendChild(item);
        }
        certArrow.style.display = 'flex';
      } else {
        certArrow.style.display = 'none';
      }
    } catch (err) {
      console.error('Failed to discover acme certs:', err);
      certArrow.style.display = 'none';
    }
  }

  async function validateCustomSslInputs() {
    const statusEl = document.getElementById('ssl-validation-status');
    if (!statusEl) return { valid: true };
    if (state.tunnelMode !== 'custom') {
      statusEl.textContent = '';
      return { valid: true };
    }
    const certPath = document.getElementById('custom-ssl-cert-path')?.value?.trim() || '';
    const keyPath = document.getElementById('custom-ssl-key-path')?.value?.trim() || '';
    if (!certPath && !keyPath) {
      statusEl.textContent = '';
      return { valid: true };
    }
    if (!certPath || !keyPath) {
      statusEl.className = 'pref-hint is-warning';
      statusEl.textContent = isZh() ? '请同时填写证书和私钥路径，或两者同时留空。' : 'Provide both SSL certificate and private key paths, or leave both empty.';
      return { valid: false, error: statusEl.textContent };
    }
    try {
      const res = await window.api.validateSslFiles(certPath, keyPath);
      if (res?.valid) {
        statusEl.className = 'pref-hint is-success';
        statusEl.textContent = isZh() ? 'SSL 证书与私钥验证通过 ✓' : 'SSL certificate & private key verified ✓';
        return { valid: true };
      }
      statusEl.className = 'pref-hint is-error';
      statusEl.textContent = res?.error || (isZh() ? 'SSL 文件校验失败' : 'Invalid SSL certificate or key');
      return { valid: false, error: statusEl.textContent };
    } catch (err) {
      statusEl.className = 'pref-hint';
      statusEl.textContent = '';
      return { valid: true };
    }
  }

  function formatTailscaleUrl(dnsName, funnelPort) {
    const clean = String(dnsName || '').trim().replace(/\.+$/, '').toLowerCase();
    if (!clean || !clean.endsWith('.ts.net')) return '';
    const port = Number(funnelPort) || 443;
    return port === 443 ? `https://${clean}` : `https://${clean}:${port}`;
  }

  function updateTailscaleUrlForPort(funnelPort) {
    const urlInput = document.getElementById('mcp-url');
    if (!urlInput) return;
    if (state.tailscaleStatus?.dnsName) {
      const nextUrl = formatTailscaleUrl(state.tailscaleStatus.dnsName, funnelPort);
      if (nextUrl) {
        urlInput.value = nextUrl;
        state.tailscaleStatus.url = nextUrl;
        updateTailscaleStatusHint();
        return;
      }
    }
    const existing = urlInput.value.trim();
    if (existing && existing.includes('.ts.net')) {
      try {
        const parsed = new URL(existing.includes('://') ? existing : `https://${existing}`);
        const nextUrl = formatTailscaleUrl(parsed.hostname, funnelPort);
        if (nextUrl) urlInput.value = nextUrl;
      } catch (_) {}
    }
  }

  function updateTailscaleStatusHint() {
    const hintEl = document.getElementById('ts-funnel-status-hint');
    if (!hintEl) return;
    if (state.tunnelMode !== 'tailscale-funnel') {
      hintEl.style.display = 'none';
      hintEl.textContent = '';
      hintEl.className = 'pref-hint';
      return;
    }
    const status = state.tailscaleStatus;
    hintEl.style.display = 'block';
    hintEl.className = 'pref-hint';
    if (!status) {
      hintEl.textContent = t('Checking...');
      return;
    }
    if (status.error) {
      hintEl.classList.add(status.installed ? 'is-warning' : 'is-error');
      hintEl.textContent = status.error;
      return;
    }
    if (status.url) {
      hintEl.classList.add('is-success');
      hintEl.textContent = isZh()
        ? `已探测到 Tailscale 永久域名（${status.backendState || 'Running'}）✓`
        : `Detected Tailscale permanent domain (${status.backendState || 'Running'}) ✓`;
      return;
    }
    hintEl.textContent = '';
  }

  async function refreshTailscaleStatus() {
    if (typeof window.api?.inspectTailscaleStatus !== 'function') return null;
    const hintEl = document.getElementById('ts-funnel-status-hint');
    if (hintEl && state.tunnelMode === 'tailscale-funnel') {
      hintEl.style.display = 'block';
      hintEl.className = 'pref-hint';
      hintEl.textContent = t('Checking...');
    }
    const binaryPath = document.getElementById('openai-binary-path')?.value?.trim() || '';
    const funnelPort = Number(document.getElementById('funnel-port-select')?.value || 443) || 443;
    try {
      const res = await window.api.inspectTailscaleStatus(binaryPath, funnelPort);
      state.tailscaleStatus = res || null;
      if (state.tunnelMode !== 'tailscale-funnel') return res;
      const urlInput = document.getElementById('mcp-url');
      if (urlInput && res?.url) {
        urlInput.value = res.url;
      }
      updateTailscaleStatusHint();
      renderBridgeState();
      renderConnectWorkspace();
      return res;
    } catch (err) {
      state.tailscaleStatus = {
        installed: false,
        binaryPath: null,
        backendState: null,
        dnsName: null,
        url: null,
        error: err?.message || String(err)
      };
      updateTailscaleStatusHint();
      renderConnectWorkspace();
      return state.tailscaleStatus;
    }
  }

  function updateDynamicPlaceholders() {
    const urlInput = document.getElementById('mcp-url');
    if (urlInput) {
      urlInput.placeholder = state.tunnelMode === 'cloudflare-quick'
        ? t('Generated automatically when bridge starts')
        : (state.tunnelMode === 'tailscale-funnel'
          ? t('Auto-detected from tailscale status (*.ts.net)')
          : 'https://mcp.yourdomain.com');
    }
    const binaryInput = document.getElementById('openai-binary-path');
    if (binaryInput) {
      const fallbackBin = typeof PathUtils.tunnelBinaryFallback === 'function'
        ? PathUtils.tunnelBinaryFallback(state.tunnelMode, state.platform)
        : (state.tunnelMode === 'openai' ? 'tunnel-client' : (state.tunnelMode === 'tailscale-funnel' ? 'tailscale' : 'cloudflared'));
      const binName = state.detectedTunnelBinary || fallbackBin;
      binaryInput.placeholder = `${t('Auto detect')}: ${binName}`;
    }
    if (typeof PathUtils.getPlatformPlaceholders === 'function') {
      const placeholders = PathUtils.getPlatformPlaceholders(state.platform, state.lang);
      const fieldMap = {
        'fs-root': placeholders.fsRoot,
        'pi-binary-path': placeholders.piBinaryPath,
        'cf-config-path': placeholders.cfConfigPath,
        'custom-ssl-cert-path': placeholders.customSslCertPath,
        'custom-ssl-key-path': placeholders.customSslKeyPath,
        'shell-allow': placeholders.shellAllow,
        'shell-deny': placeholders.shellDeny
      };
      for (const [id, text] of Object.entries(fieldMap)) {
        const el = document.getElementById(id);
        if (el && typeof text === 'string') {
          el.placeholder = text;
        }
      }
    }
  }

  function updateTunnelHint() {
    const hintEl = document.getElementById('tunnel-install-hint');
    if (!hintEl) return;
    hintEl.replaceChildren();
    if (state.tunnelMode === 'openai') {
      hintEl.appendChild(document.createTextNode(`${t('Requires OpenAI tunnel-client setup.')} `));
      const link = document.createElement('a');
      link.href = '#';
      link.style.color = 'var(--accent-ink)';
      link.style.textDecoration = 'none';
      link.textContent = 'openai/tunnel-client';
      link.addEventListener('click', e => {
        e.preventDefault();
        window.api.openExternal('https://github.com/openai/tunnel-client/releases/latest');
      });
      hintEl.appendChild(link);
    } else if (state.tunnelMode === 'tailscale-funnel') {
      hintEl.appendChild(document.createTextNode(`${t('Requires Tailscale CLI with MagicDNS, HTTPS Certificates, and Funnel enabled.')} `));
      const link = document.createElement('a');
      link.href = '#';
      link.style.color = 'var(--accent-ink)';
      link.style.textDecoration = 'none';
      link.textContent = 'tailscale.com/download';
      link.addEventListener('click', e => {
        e.preventDefault();
        window.api.openExternal('https://tailscale.com/download');
      });
      hintEl.appendChild(link);
    } else if (state.tunnelMode === 'custom') {
      hintEl.appendChild(document.createTextNode(t('Optional SSL: Auto-scans ~/.acme.sh for certificates or select local cert/key for HTTPS proxy.')));
    } else {
      hintEl.appendChild(document.createTextNode(`${t('Requires Cloudflare config in Named/Quick tunnel mode.')} `));
      const link = document.createElement('a');
      link.href = '#';
      link.style.color = 'var(--accent-ink)';
      link.style.textDecoration = 'none';
      link.textContent = 'cloudflared';
      link.addEventListener('click', e => {
        e.preventDefault();
        window.api.openExternal('https://github.com/cloudflare/cloudflared/releases/latest');
      });
      hintEl.appendChild(link);
    }
  }

  async function updateTunnelModeFields(mode) {
    state.tunnelMode = mode;
    closeDropdowns();
    const urlInput = document.getElementById('mcp-url');
    const cfArrow = document.getElementById('cf-hostname-arrow');

    const rowMap = {
      'row-tunnel-binary': mode !== 'custom',
      'row-funnel-port': mode === 'tailscale-funnel',
      'row-cf-config': mode === 'cloudflare-named',
      'cf-named-guide-card': mode === 'cloudflare-named',
      'ts-funnel-guide-card': mode === 'tailscale-funnel',
      'row-openai-id': mode === 'openai',
      'row-openai-key': mode === 'openai',
      'row-ssl-cert': mode === 'custom',
      'row-ssl-key': mode === 'custom',
      'row-mcp-url': mode !== 'openai'
    };
    for (const [id, show] of Object.entries(rowMap)) {
      const el = document.getElementById(id);
      if (el) el.style.display = show ? (id.endsWith('-guide-card') ? 'block' : 'grid') : 'none';
    }

    if (urlInput) {
      urlInput.readOnly = mode === 'cloudflare-quick' || mode === 'tailscale-funnel';
    }
    const cfConfigInput = document.getElementById('cf-config-path');
    if (cfConfigInput) {
      cfConfigInput.setAttribute('aria-required', String(mode === 'cloudflare-named'));
    }
    updateDynamicPlaceholders();
    if (cfArrow && mode !== 'cloudflare-named') {
      cfArrow.style.display = 'none';
    }

    updateTunnelHint();
    updateTailscaleStatusHint();

    if (mode === 'openai' || mode === 'cloudflare-quick') {
      await reloadTunnelBinaries(mode);
    } else if (mode === 'tailscale-funnel') {
      await Promise.all([reloadTunnelBinaries(mode), refreshTailscaleStatus()]);
    } else if (mode === 'cloudflare-named') {
      await Promise.all([
        (async () => {
          const autoFilled = await reloadCfConfigFiles();
          if (!autoFilled) await reloadCfHostnames();
        })(),
        reloadTunnelBinaries(mode)
      ]);
    } else {
      await Promise.all([reloadAcmeCerts(), validateCustomSslInputs()]);
    }

    renderBridgeState();
    renderConnectWorkspace();
    renderTokens();
  }

  async function loadProviderFields(mode, config = null) {
    const providerConfig = config || await window.api.getConfig(mode);
    window.currentMcpPath = providerConfig.mcpPath || '/mcp';

    const setVal = (id, val) => {
      const el = document.getElementById(id);
      if (el) el.value = val ?? '';
    };
    const isQuickPlaceholder = mode === 'cloudflare-quick'
      && !state.running
      && String(providerConfig.mcpUrl || '').includes('mcp.yourdomain.com');
    const isTailscalePlaceholder = mode === 'tailscale-funnel'
      && String(providerConfig.mcpUrl || '').includes('mcp.yourdomain.com');

    setVal('tunnel-mode-select', mode);
    setVal('cf-config-path', providerConfig.cfConfigPath || '');
    setVal('mcp-url', (isQuickPlaceholder || isTailscalePlaceholder) ? '' : (providerConfig.mcpUrl || ''));
    setVal('listen-port', providerConfig.listenPort || 3000);
    setVal('funnel-port-select', String(providerConfig.funnelPort || 443));
    setVal('openai-binary-path', providerConfig.binaryPath || providerConfig.openaiBinaryPath || providerConfig.cfBinaryPath || '');
    setVal('openai-tunnel-id', providerConfig.tunnelId || providerConfig.openaiTunnelId || '');
    setVal('openai-api-key', providerConfig.tunnelApiKey || providerConfig.openaiApiKey || '');
    setVal('custom-ssl-cert-path', providerConfig.sslCertPath || '');
    setVal('custom-ssl-key-path', providerConfig.sslKeyPath || '');

    await populateListenAddresses(providerConfig.listenHost || '127.0.0.1');
    await updateTunnelModeFields(mode);
    return providerConfig;
  }

  function updateSecretToggleButtons() {
    const pairs = [
      ['admin-pass', 'toggle-pass-btn'],
      ['openai-api-key', 'toggle-api-key-btn'],
      ['oauth-client-secret', 'toggle-oauth-secret-btn']
    ];
    for (const [inputId, btnId] of pairs) {
      const inp = document.getElementById(inputId);
      const btn = document.getElementById(btnId);
      if (inp && btn) btn.textContent = t(inp.type === 'text' ? 'Hide' : 'Show');
    }
  }

  function updateAdminPassHint() {
    const input = document.getElementById('admin-pass');
    const hint = document.getElementById('admin-pass-hint');
    if (!input || !hint) return;
    hint.className = 'pref-hint';
    if (savedSnapshot?.adminSecretNeedsReset) {
      input.placeholder = t('Reset required — enter a new password');
      hint.textContent = t('Legacy Electron password must be reset');
      hint.classList.add('is-warning');
    } else if (savedSnapshot?.adminSecretConfigured) {
      input.placeholder = t('•••••••• (configured)');
      hint.textContent = t('Used for Gemini / ChatGPT OAuth 2.1 web approvals.');
    } else {
      input.placeholder = t('Set a secure password for OAuth approvals');
      hint.textContent = t('Used for Gemini / ChatGPT OAuth 2.1 web approvals.');
    }
  }

  function updateShellStatus(policy) {
    state.shellPolicy = ['unrestricted', 'allowlist', 'denylist'].includes(policy) ? policy : 'unrestricted';
    document.querySelectorAll('#shell-segmented .segmented-tab').forEach(btn => {
      const active = btn.dataset.policy === state.shellPolicy;
      btn.classList.toggle('is-active', active);
      btn.setAttribute('aria-checked', String(active));
    });
    updateSlider(document.getElementById('shell-segmented'));

    const allowRow = document.getElementById('row-shell-allow');
    const denyRow = document.getElementById('row-shell-deny');
    if (allowRow) allowRow.style.display = state.shellPolicy === 'allowlist' ? 'grid' : 'none';
    if (denyRow) denyRow.style.display = state.shellPolicy === 'denylist' ? 'grid' : 'none';

    const pill = document.getElementById('shell-status');
    if (pill) {
      if (state.shellPolicy === 'unrestricted') {
        pill.className = 'pill-tag is-warning';
        pill.textContent = t('Unrestricted');
      } else if (state.shellPolicy === 'allowlist') {
        pill.className = 'pill-tag is-success';
        pill.textContent = t('Allowlist');
      } else {
        pill.className = 'pill-tag is-success';
        pill.textContent = t('Denylist');
      }
    }
  }

  function normalizeMountedFoldersList(items) {
    if (!Array.isArray(items)) return [];
    return items
      .map(item => ({
        path: String(item?.path || '').trim(),
        alias: String(item?.alias || '').trim().replace(/^@+/, ''),
        readOnly: Boolean(item?.readOnly)
      }))
      .filter(item => item.path.length > 0);
  }

  function renderMountedFolders() {
    const list = document.getElementById('mounted-folders-list');
    if (!list) return;
    list.replaceChildren();

    if (!state.mountedFolders.length) {
      const hint = document.createElement('div');
      hint.className = 'pref-hint';
      hint.style.padding = '4px 0';
      hint.textContent = t('Optional — leave empty to only use Filesystem Root or Lazy Mode.');
      list.appendChild(hint);
      return;
    }

    state.mountedFolders.forEach((folder, index) => {
      const row = document.createElement('div');
      row.style.display = 'grid';
      row.style.gridTemplateColumns = '1fr 120px auto auto';
      row.style.gap = '6px';
      row.style.alignItems = 'center';

      const pathInput = document.createElement('input');
      pathInput.type = 'text';
      pathInput.className = 'field-input is-mono';
      pathInput.value = folder.path;
      pathInput.placeholder = '/path/to/folder';
      pathInput.spellcheck = false;
      pathInput.addEventListener('input', () => {
        state.mountedFolders[index].path = pathInput.value.trim();
        scheduleUpdateDirtyState();
      });

      const aliasInput = document.createElement('input');
      aliasInput.type = 'text';
      aliasInput.className = 'field-input is-mono';
      aliasInput.value = folder.alias ? `@${folder.alias}` : '';
      aliasInput.placeholder = '@alias';
      aliasInput.spellcheck = false;
      aliasInput.addEventListener('input', () => {
        state.mountedFolders[index].alias = aliasInput.value.trim().replace(/^@+/, '');
        scheduleUpdateDirtyState();
      });

      const roBtn = document.createElement('button');
      roBtn.type = 'button';
      roBtn.className = `btn btn-sm${folder.readOnly ? ' btn-primary' : ''}`;
      roBtn.textContent = folder.readOnly ? 'RO' : 'RW';
      roBtn.title = folder.readOnly ? 'Read-Only' : 'Read & Write';
      roBtn.addEventListener('click', () => {
        state.mountedFolders[index].readOnly = !state.mountedFolders[index].readOnly;
        renderMountedFolders();
        updateDirtyState();
      });

      const delBtn = document.createElement('button');
      delBtn.type = 'button';
      delBtn.className = 'btn btn-sm';
      delBtn.textContent = '×';
      delBtn.title = 'Remove folder';
      delBtn.addEventListener('click', () => {
        state.mountedFolders.splice(index, 1);
        renderMountedFolders();
        updateDirtyState();
      });

      row.append(pathInput, aliasInput, roBtn, delBtn);
      list.appendChild(row);
    });
  }

  async function renderCheckpointsPanel() {
    const box = document.getElementById('checkpoints-container');
    if (!box) return;
    box.replaceChildren();

    const header = document.createElement('div');
    header.style.display = 'flex';
    header.style.justifyContent = 'space-between';
    header.style.alignItems = 'center';
    header.style.marginBottom = '10px';
    header.style.gap = '8px';

    const title = document.createElement('span');
    title.className = 'section-meta';
    title.textContent = isZh()
      ? 'Aura 在每次修改文件前自动静默保存快照（保留最近 50 份，恢复本身也可撤销）。'
      : 'Aura silently snapshots files before AI edits (last 50 kept; restoring itself is undoable).';

    const actions = document.createElement('div');
    actions.style.display = 'flex';
    actions.style.gap = '6px';

    const refreshBtn = document.createElement('button');
    refreshBtn.type = 'button';
    refreshBtn.className = 'btn btn-sm';
    refreshBtn.textContent = t('Refresh');
    refreshBtn.addEventListener('click', () => { void renderCheckpointsPanel(); });

    const clearBtn = document.createElement('button');
    clearBtn.type = 'button';
    clearBtn.className = 'btn btn-sm';
    clearBtn.textContent = t('Clear');
    clearBtn.addEventListener('click', async () => {
      if (typeof window.api?.clearCheckpoints === 'function') {
        await window.api.clearCheckpoints();
        await renderCheckpointsPanel();
      }
    });

    actions.append(refreshBtn, clearBtn);
    header.append(title, actions);
    box.appendChild(header);

    const items = typeof window.api?.listCheckpoints === 'function'
      ? await window.api.listCheckpoints().catch(() => [])
      : [];

    if (!items.length) {
      const empty = document.createElement('div');
      empty.className = 'pi-tools-empty';
      empty.style.textAlign = 'center';
      empty.style.padding = '32px 16px';
      empty.textContent = t('No automatic edit checkpoints yet.');
      box.appendChild(empty);
      return;
    }

    const list = document.createElement('div');
    list.style.display = 'flex';
    list.style.flexDirection = 'column';
    list.style.gap = '8px';

    items.forEach(item => {
      const card = document.createElement('div');
      card.className = 'surface-group';
      card.style.padding = '10px 12px';
      card.style.display = 'flex';
      card.style.justifyContent = 'space-between';
      card.style.alignItems = 'center';
      card.style.gap = '10px';

      const info = document.createElement('div');
      info.style.minWidth = '0';

      const topLine = document.createElement('div');
      topLine.style.display = 'flex';
      topLine.style.alignItems = 'center';
      topLine.style.gap = '8px';
      topLine.style.flexWrap = 'wrap';

      const toolTag = document.createElement('span');
      toolTag.className = 'pill-tag';
      toolTag.textContent = item.tool || 'edit';

      const pathEl = document.createElement('code');
      pathEl.className = 'is-mono';
      pathEl.style.fontSize = '12px';
      pathEl.style.wordBreak = 'break-all';
      pathEl.textContent = item.path || '';

      topLine.append(toolTag, pathEl);

      const meta = document.createElement('div');
      meta.className = 'pref-hint';
      meta.style.marginTop = '4px';
      const when = item.timestamp ? new Date(item.timestamp).toLocaleString() : '';
      const kb = item.size >= 1024 ? `${(item.size / 1024).toFixed(1)} KB` : `${item.size || 0} B`;
      meta.textContent = `${when} · ${kb} · #${item.id}`;

      info.append(topLine, meta);

      const restoreBtn = document.createElement('button');
      restoreBtn.type = 'button';
      restoreBtn.className = 'btn btn-sm';
      restoreBtn.textContent = t('Restore');
      restoreBtn.addEventListener('click', async () => {
        try {
          await window.api.restoreCheckpoint(item.id);
          showToast(t('Restored file from checkpoint'), 'success');
          await renderCheckpointsPanel();
        } catch (err) {
          showToast(String(err), 'error');
        }
      });

      card.append(info, restoreBtn);
      list.appendChild(card);
    });

    box.appendChild(list);
  }

  async function renderDoctorPanel() {
    const box = document.getElementById('doctor-container');
    if (!box) return;
    box.replaceChildren();

    const header = document.createElement('div');
    header.style.display = 'flex';
    header.style.justifyContent = 'space-between';
    header.style.alignItems = 'center';
    header.style.marginBottom = '10px';

    const statusLabel = document.createElement('span');
    statusLabel.className = 'section-meta';
    statusLabel.textContent = t('Running health checks...');

    const runBtn = document.createElement('button');
    runBtn.type = 'button';
    runBtn.className = 'btn btn-sm btn-primary';
    runBtn.textContent = t('Run Doctor');
    runBtn.addEventListener('click', () => { void renderDoctorPanel(); });

    header.append(statusLabel, runBtn);
    box.appendChild(header);

    try {
      const report = typeof window.api?.runDoctor === 'function'
        ? await window.api.runDoctor()
        : null;
      if (!report || !Array.isArray(report.checks)) {
        statusLabel.textContent = 'Doctor unavailable.';
        return;
      }
      const okCount = report.checks.filter(c => c.status === 'ok').length;
      statusLabel.textContent = isZh()
        ? `体检完成：${okCount}/${report.checks.length} 项正常`
        : `Health check complete: ${okCount}/${report.checks.length} OK`;

      const list = document.createElement('div');
      list.style.display = 'flex';
      list.style.flexDirection = 'column';
      list.style.gap = '8px';

      report.checks.forEach(check => {
        const card = document.createElement('div');
        card.className = 'surface-group';
        card.style.padding = '10px 12px';

        const row = document.createElement('div');
        row.style.display = 'flex';
        row.style.justifyContent = 'space-between';
        row.style.alignItems = 'center';
        row.style.gap = '8px';

        const title = document.createElement('strong');
        title.style.fontSize = '13px';
        title.textContent = check.title;

        const badge = document.createElement('span');
        badge.className = 'pill-tag ' + (check.status === 'ok' ? 'is-success' : (check.status === 'error' ? 'is-danger' : 'is-warning'));
        badge.textContent = String(check.status || 'ok').toUpperCase();

        row.append(title, badge);
        card.appendChild(row);

        const detail = document.createElement('div');
        detail.className = 'pref-hint';
        detail.style.marginTop = '4px';
        detail.textContent = check.detail || '';
        card.appendChild(detail);

        if (check.hint) {
          const hint = document.createElement('div');
          hint.className = 'pref-hint';
          hint.style.marginTop = '3px';
          hint.style.color = 'var(--text-primary)';
          hint.textContent = `→ ${check.hint}`;
          card.appendChild(hint);
        }

        list.appendChild(card);
      });
      box.appendChild(list);
    } catch (err) {
      statusLabel.textContent = String(err);
    }
  }

  /* =====================================================================
     DIAGNOSTICS: STREAM, FILTERING, DEFERRED INSPECTOR, SAFE EXPORT
     ===================================================================== */
  function getActiveStreamBuffer(stream = state.diagStream) {
    if (stream === 'tunnel') return tunnelLogs;
    if (stream === 'runtime') return runtimeLogs;
    return mcpLogs;
  }

  function getActiveStreamContainer(stream = state.diagStream) {
    if (stream === 'tunnel') return document.getElementById('tunnel-table-container');
    if (stream === 'runtime') return document.getElementById('runtime-table-container');
    return document.getElementById('activity-table-container');
  }

  function entryMatchesActiveFilters(stream, entry) {
    if (stream === 'mcp') {
      const cls = classifyMcpEntry(entry);
      if (state.diagFilter === 'ok' && cls.isError) return false;
      if (state.diagFilter === 'error' && !cls.isError) return false;
      if (state.diagFilter === 'codemode' && !cls.isCodemode) return false;
      if (state.diagFilter === 'health' && !cls.isHealth) return false;
      if (state.diagFilter === 'oauth' && !cls.isOauth) return false;
    }

    if (currentLogSearchQuery) {
      return getLogSearchIndex(stream, entry).includes(currentLogSearchQuery);
    }
    return true;
  }

  function formatMethodBadgeClass(method) {
    if (method === 'GET') return 'badge-mono badge-method badge-get';
    if (method === 'POST') return 'badge-mono badge-method badge-post';
    return 'badge-mono badge-method badge-head';
  }

  function formatStatusBadgeClass(cls) {
    if (cls.isBenignProbe) return 'badge-mono badge-status badge-muted';
    if (cls.status >= 500) return 'badge-mono badge-status badge-5xx';
    if (cls.status >= 400) return 'badge-mono badge-status badge-4xx';
    if (cls.status >= 300) return 'badge-mono badge-status badge-3xx';
    return 'badge-mono badge-status badge-2xx';
  }

  function formatMcpSummary(entry, cls) {
    if (cls.isCodemode) {
      return extractCodemodeFirstPath(entry);
    }
    if (cls.tool) {
      const params = entry.params || {};
      if (cls.tool === 'aura_config') {
        const action = String(params.action || '').trim();
        if (action === 'reload') {
          return `reload (${params.target || 'pi'})`;
        }
        if (action === 'restart') {
          return `restart (${params.target || 'all'})`;
        }
        if (action === 'tree') {
          return `tree ${params.path || '/'}`;
        }
        if (action === 'get') {
          return `get ${params.path || '/'}`;
        }
        if (action === 'set') {
          return `set${params.path ? ` ${params.path}` : ''}${params.dry_run ? ' (dry-run)' : ''}`;
        }
        if (action) return action;
      }
      if (params.command) return String(params.command);
      const compactFile = params.path ? formatCompactPath(params.path) : "";
      if (params.remove_from && params.remove_to) {
        const range = params.remove_from === params.remove_to
          ? `anchor ${params.remove_from}`
          : `anchors ${params.remove_from} → ${params.remove_to}`;
        return compactFile ? `${compactFile} · ${range}` : range;
      }
      if (params.replace_from && params.replace_to) {
        const range = params.replace_from === params.replace_to
          ? `anchor ${params.replace_from} · "${String(params.match || "").slice(0, 32)}"`
          : `anchors ${params.replace_from} → ${params.replace_to}`;
        return compactFile ? `${compactFile} · ${range}` : range;
      }
      if (params.anchor) {
        const ins = `anchor ${params.anchor} (${params.direction || "after"})`;
        return compactFile ? `${compactFile} · ${ins}` : ins;
      }
      if (params.skill) return `${params.skill} (${compactFile || 'SKILL.md'})`;
      if (compactFile) {
        const off = params.offset !== undefined && params.offset !== 1 ? `:${params.offset}` : "";
        return `${compactFile}${off}`;
      }
      const raw = JSON.stringify(params);
      return raw === '{}' ? (entry.mcpMethod || 'tools/call') : raw;
    }
    const zh = isZh();
    const p = cls.pathOnly || "/mcp";
    if (cls.isOauth) {
      if (p.includes('oauth-protected-resource')) return zh ? '受保护资源元数据 (RFC 9728 PRM)' : 'Protected resource metadata (RFC 9728 PRM)';
      if (p.includes('oauth-authorization-server') || p.includes('openid-configuration')) {
        return zh ? '授权服务器元数据 (RFC 8414)' : 'Authorization server metadata (RFC 8414)';
      }
      if (p.endsWith('/register')) return zh ? '动态客户端注册 (DCR)' : 'Dynamic client registration (DCR)';
      if (p.endsWith('/authorize')) {
        return cls.method === 'POST'
          ? (zh ? '提交授权密码审批' : 'Passcode approval submit')
          : (zh ? '打开网页授权页' : 'Authorization prompt');
      }
      if (p.endsWith('/token')) return zh ? '签发 / 刷新访问令牌' : 'Token exchange / refresh';
      return zh ? 'OAuth 2.1 授权请求' : 'OAuth 2.1 request';
    }
    if (cls.isHealth) {
      if (cls.method === 'GET' && cls.status === 405) {
        return zh ? '无状态 Streamable HTTP 流探针' : 'Stateless SSE stream probe';
      }
      if (cls.status === 401) {
        return zh ? 'OAuth 鉴权入口探测 (WWW-Authenticate)' : 'OAuth PRM challenge probe';
      }
      if (cls.method === 'HEAD') {
        return zh ? '端点健康连通检查' : 'Endpoint reachability check';
      }
      if (cls.status === 202) {
        return zh ? '会话就绪确认 (notifications/initialized)' : 'Session initialized (notifications/initialized)';
      }
      if (cls.mcpMethod === 'tools/list') {
        return entry.output || (zh ? '同步工具目录 (tools/list)' : 'Tool catalog sync (tools/list)');
      }
      return zh ? 'MCP 会话握手 / 健康检查' : 'MCP session handshake / ping';
    }
    return cls.url || '/';
  }

  function createConsoleLineElement(entry) {
    const cls = classifySystemEntry(entry);
    const row = document.createElement('div');
    row.className = `console-line ${cls.level === 'error' ? 'is-error' : ''}`.trim();

    const timeSpan = document.createElement('span');
    timeSpan.className = 'console-line-time';
    timeSpan.textContent = entry.timestamp ? new Date(entry.timestamp).toLocaleTimeString() : '—';

    const lvlSpan = document.createElement('span');
    const lvlKind = cls.level === 'error' ? 'is-error' : (cls.level === 'warn' ? 'is-warn' : 'is-info');
    lvlSpan.className = `console-line-lvl ${lvlKind}`;
    lvlSpan.textContent = cls.level.toUpperCase();

    const msgSpan = document.createElement('span');
    msgSpan.className = 'console-line-msg';
    const cleanMsg = cleanMcpUrl(entry.message || "");
    msgSpan.textContent = entry.detail ? `${cleanMsg} ${JSON.stringify(entry.detail)}` : cleanMsg;

    row.append(timeSpan, lvlSpan, msgSpan);
    return row;
  }

  function appendConsoleLine(stream, entry) {
    const container = getActiveStreamContainer(stream);
    if (!container) return;
    const emptyEl = container.querySelector('.pi-tools-empty');
    if (emptyEl) emptyEl.remove();
    const nearBottom = container.scrollHeight - container.scrollTop - container.clientHeight < 48;
    container.appendChild(createConsoleLineElement(entry));
    while (container.children.length > MAX_DOM_LOG_ITEMS) {
      container.firstElementChild?.remove();
    }
    if (nearBottom) {
      container.scrollTop = container.scrollHeight;
    }
  }

  function createStreamRowElement(stream, entry) {
    if (stream !== 'mcp') {
      return createConsoleLineElement(entry);
    }
    const id = getLogId(entry);
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = `stream-row ${state.selectedLogId === id ? 'is-selected' : ''}`.trim();
    btn.dataset.logId = id;
    btn.setAttribute('role', 'listitem');

    const dot = document.createElement('span');
    dot.className = 'status-dot';
    const timeStr = entry.timestamp ? new Date(entry.timestamp).toLocaleTimeString() : '—';

    const cls = classifyMcpEntry(entry);
    dot.style.background = cls.isError ? 'var(--danger)' : 'var(--success)';

    const methodBadge = document.createElement('span');
    methodBadge.className = formatMethodBadgeClass(cls.method);
    methodBadge.textContent = cls.method;

    const statusBadge = document.createElement('span');
    statusBadge.className = formatStatusBadgeClass(cls);
    statusBadge.textContent = String(cls.status);

    const mid = document.createElement('div');
    mid.style.display = 'flex';
    mid.style.alignItems = 'center';
    mid.style.gap = '6px';
    mid.style.minWidth = '0';
    mid.style.overflow = 'hidden';

    if (cls.isCodemode) {
      const mainPill = document.createElement('span');
      mainPill.className = 'badge-mono badge-code';
      mainPill.textContent = 'codemode';
      mid.appendChild(mainPill);

      const extracted = cls.codemodeTools;
      if (extracted.length > 0) {
        const visibleTools = extracted.slice(0, 4);
        for (const tName of visibleTools) {
          const pill = document.createElement('span');
          pill.className = 'badge-mono badge-subtool';
          pill.textContent = tName;
          pill.title = `Codemode tools: ${extracted.join(", ")}`;
          mid.appendChild(pill);
        }
        if (extracted.length > visibleTools.length) {
          const more = document.createElement('span');
          more.className = 'badge-mono badge-subtool';
          more.textContent = `+${extracted.length - visibleTools.length}`;
          more.title = extracted.join(", ");
          mid.appendChild(more);
        }
      }

      const summaryText = formatMcpSummary(entry, cls);
      if (summaryText) {
        const summarySpan = document.createElement('span');
        summarySpan.className = 'stream-summary';
        summarySpan.textContent = summaryText;
        summarySpan.title = summaryText;
        mid.appendChild(summarySpan);
      }
    } else {
      const tagBadge = document.createElement('span');
      if (cls.tool) {
        tagBadge.className = 'badge-mono badge-tool';
        tagBadge.textContent = cls.tool;
      } else if (cls.isHealth) {
        tagBadge.className = 'badge-mono badge-health';
        tagBadge.textContent = cls.badgeLabel;
      } else if (cls.isOauth) {
        tagBadge.className = 'badge-mono badge-oauth';
        tagBadge.textContent = cls.badgeLabel;
      } else {
        tagBadge.className = 'badge-mono badge-muted';
        tagBadge.textContent = cls.badgeLabel;
      }
      mid.appendChild(tagBadge);

      const summaryText = formatMcpSummary(entry, cls);
      if (summaryText) {
        const summarySpan = document.createElement('span');
        summarySpan.className = 'stream-summary';
        summarySpan.textContent = summaryText;
        mid.appendChild(summarySpan);
      }
    }

    const msSpan = document.createElement('span');
    msSpan.className = 'stream-ms';
    msSpan.textContent = entry.duration !== undefined ? `${entry.duration}ms` : '';

    const timeSpan = document.createElement('span');
    timeSpan.className = 'stream-time';
    timeSpan.textContent = timeStr;

    btn.append(dot, methodBadge, statusBadge, mid, msSpan, timeSpan);

    btn.addEventListener('click', () => {
      state.selectedLogId = id;
      state.inspectorOpen = true;
      const container = getActiveStreamContainer(stream);
      container?.querySelectorAll('.stream-row').forEach(row => {
        row.classList.toggle('is-selected', row.dataset.logId === id);
      });
      renderInspector();
    });

    return btn;
  }

  function updateTelemetryStrip() {
    const stripEl = document.getElementById("diag-telemetry-strip");
    const isMcp = state.diagStream === 'mcp';
    if (stripEl) {
      stripEl.style.display = isMcp ? 'flex' : 'none';
    }
    if (!isMcp) return;

    const buffer = mcpLogs;
    let okCount = 0;
    let errCount = 0;
    let codemodeCount = 0;
    let healthCount = 0;
    let oauthCount = 0;
    let durationSum = 0;
    let durationCount = 0;

    for (const entry of buffer) {
      const cls = classifyMcpEntry(entry);
      if (cls.isError) errCount += 1;
      else okCount += 1;
      if (cls.isCodemode) codemodeCount += 1;
      if (cls.isHealth) healthCount += 1;
      if (cls.isOauth) oauthCount += 1;
      if (cls.tool && typeof entry.duration === 'number' && Number.isFinite(entry.duration)) {
        durationSum += entry.duration;
        durationCount += 1;
      }
    }

    const zh = isZh();
    const setFilterText = (id, enLabel, zhLabel, count) => {
      const btn = document.getElementById(id);
      if (btn) btn.textContent = `${zh ? zhLabel : enLabel} ${count}`;
    };
    setFilterText('diag-filter-all', 'All', '全部', buffer.length);
    setFilterText('diag-filter-ok', 'Success', '正常', okCount);
    setFilterText('diag-filter-errors', 'Errors', '异常', errCount);
    setFilterText('diag-filter-codemode', 'Codemode', 'Codemode', codemodeCount);
    setFilterText('diag-filter-health', 'Health', '健康探针', healthCount);
    setFilterText('diag-filter-oauth', 'OAuth', 'OAuth', oauthCount);

    document.querySelectorAll('[data-diag-filter]').forEach(btn => {
      btn.classList.toggle('is-active', btn.dataset.diagFilter === state.diagFilter);
    });

    const healthOkEl = document.getElementById('health-bar-ok');
    const summaryEl = document.getElementById('health-bar-summary');
    const okPct = buffer.length > 0 ? Math.round((okCount / buffer.length) * 1000) / 10 : 100;
    if (healthOkEl) healthOkEl.style.width = `${okPct}%`;
    if (summaryEl) {
      if (buffer.length === 0) {
        summaryEl.textContent = zh ? '0 条记录' : '0 events';
      } else if (isMcp && durationCount > 0) {
        const avgMs = Math.round(durationSum / durationCount);
        summaryEl.textContent = `${okPct}% OK · ${avgMs}ms avg`;
      } else {
        summaryEl.textContent = `${okPct}% OK · ${buffer.length} ${zh ? '条' : 'events'}`;
      }
    }
  }

  function createTokSpan(clsName, text) {
    const s = document.createElement('span');
    if (clsName) s.className = clsName;
    s.textContent = text;
    return s;
  }

  function appendJsonDomValue(target, val, depth) {
    const pad = "  ".repeat(depth);
    const childPad = "  ".repeat(depth + 1);
    if (val === null || val === undefined) {
      target.appendChild(createTokSpan("tok-null", "null"));
      return;
    }
    if (typeof val === "boolean") {
      target.appendChild(createTokSpan("tok-bool", String(val)));
      return;
    }
    if (typeof val === "number") {
      target.appendChild(createTokSpan("tok-num", String(val)));
      return;
    }
    if (typeof val === "string") {
      if (val.includes("\n")) {
        const contPad = "  ".repeat(depth + 2);
        const readable = val
          .split("\n")
          .map((line, i) => (i === 0 ? line : contPad + line))
          .join("\n");
        target.appendChild(createTokSpan("tok-str", `"${readable}"`));
      } else {
        target.appendChild(createTokSpan("tok-str", JSON.stringify(val)));
      }
      return;
    }
    if (Array.isArray(val)) {
      if (val.length === 0) {
        target.appendChild(createTokSpan("tok-punc", "[]"));
        return;
      }
      target.appendChild(createTokSpan("tok-punc", "[\n"));
      val.forEach((item, idx) => {
        target.appendChild(document.createTextNode(childPad));
        appendJsonDomValue(target, item, depth + 1);
        if (idx < val.length - 1) target.appendChild(createTokSpan("tok-punc", ","));
        target.appendChild(document.createTextNode("\n"));
      });
      target.appendChild(document.createTextNode(pad));
      target.appendChild(createTokSpan("tok-punc", "]"));
      return;
    }
    if (typeof val === "object") {
      const entries = Object.entries(val).filter(([, v]) => v !== undefined);
      if (entries.length === 0) {
        target.appendChild(createTokSpan("tok-punc", "{}"));
        return;
      }
      target.appendChild(createTokSpan("tok-punc", "{\n"));
      entries.forEach(([k, v], idx) => {
        target.appendChild(document.createTextNode(childPad));
        target.appendChild(createTokSpan("tok-key", JSON.stringify(k)));
        target.appendChild(createTokSpan("tok-punc", ": "));
        appendJsonDomValue(target, v, depth + 1);
        if (idx < entries.length - 1) target.appendChild(createTokSpan("tok-punc", ","));
        target.appendChild(document.createTextNode("\n"));
      });
      target.appendChild(document.createTextNode(pad));
      target.appendChild(createTokSpan("tok-punc", "}"));
      return;
    }
    target.appendChild(document.createTextNode(String(val)));
  }

  function createHighlightedJsonNode(value) {
    const pre = document.createElement('pre');
    pre.className = 'inspector-code-block';
    let parsedValue = value;
    if (typeof value === "string") {
      try { parsedValue = JSON.parse(value); } catch {}
    }
    const jsonText = typeof parsedValue === "string" ? parsedValue : JSON.stringify(parsedValue, null, 2);
    const frag = document.createDocumentFragment();
    appendJsonDomValue(frag, parsedValue, 0);
    pre.appendChild(frag);
    return { node: pre, rawText: jsonText };
  }

  function createHighlightedJsNode(codeText) {
    const wrap = document.createDocumentFragment();
    let body = String(codeText || "");
    const optMatch = /^\/\/\s*@options:\s*(\{[^\n]+\})\s*\n?/.exec(body);
    if (optMatch) {
      const banner = document.createElement('div');
      banner.className = 'inspector-banner';
      const tag = createTokSpan('badge-mono badge-muted', isZh() ? '沙箱配置' : 'Sandbox');
      banner.appendChild(tag);
      let parsedOpts = null;
      try { parsedOpts = JSON.parse(optMatch[1]); } catch {}
      if (parsedOpts && typeof parsedOpts === 'object' && !Array.isArray(parsedOpts)) {
        const zh = isZh();
        const items = [];
        if (typeof parsedOpts.timeout_ms === 'number') {
          const ms = parsedOpts.timeout_ms;
          const fmtTime = ms >= 1000
            ? `${Number.isInteger(ms / 1000) ? ms / 1000 : (ms / 1000).toFixed(1)}s`
            : `${ms}ms`;
          items.push([zh ? '超时' : 'Timeout', fmtTime]);
        }
        if (typeof parsedOpts.max_output_tokens === 'number') {
          const tok = parsedOpts.max_output_tokens;
          const fmtTok = tok >= 1000
            ? `${Number.isInteger(tok / 1000) ? tok / 1000 : (tok / 1000).toFixed(1)}k tokens`
            : `${tok} tokens`;
          items.push([zh ? '输出上限' : 'Max Output', fmtTok]);
        }
        for (const [k, v] of Object.entries(parsedOpts)) {
          if (k === 'timeout_ms' || k === 'max_output_tokens') continue;
          items.push([k, typeof v === 'string' ? v : JSON.stringify(v)]);
        }
        items.forEach(([label, val], idx) => {
          if (idx > 0) banner.appendChild(createTokSpan('tok-punc', '·'));
          const pair = document.createElement('span');
          pair.append(
            createTokSpan('tok-punc', `${label} `),
            createTokSpan('tok-num', val)
          );
          banner.appendChild(pair);
        });
      } else {
        banner.appendChild(document.createTextNode(optMatch[1]));
      }
      wrap.appendChild(banner);
      body = body.slice(optMatch[0].length).replace(/^\n+/, '');
    }
    const codeBox = document.createElement('div');
    codeBox.className = 'inspector-code-block';
    const lines = body.split("\n");
    const jsRe = /(\/\/[^\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\btools\.[A-Za-z0-9_]+|\b(?:const|let|var|await|async|return|if|else|for|while|try|catch|finally|function|new|Promise|of|in|true|false|null|undefined)\b|\b\d+(?:\.\d+)?\b)/g;
    lines.forEach((line, idx) => {
      const row = document.createElement('div');
      row.className = 'code-line';
      const ln = document.createElement('span');
      ln.className = 'code-ln';
      ln.textContent = String(idx + 1);
      const cell = document.createElement('span');
      let last = 0;
      let m;
      jsRe.lastIndex = 0;
      while ((m = jsRe.exec(line)) !== null) {
        if (m.index > last) cell.appendChild(document.createTextNode(line.slice(last, m.index)));
        const t = m[0];
        if (t.startsWith("//")) cell.appendChild(createTokSpan("tok-cmt", t));
        else if (t.startsWith("tools.")) cell.appendChild(createTokSpan("tok-tool", t));
        else if (t.startsWith('"') || t.startsWith("'") || t.startsWith("`")) cell.appendChild(createTokSpan("tok-str", t));
        else if (/^\d/.test(t)) cell.appendChild(createTokSpan("tok-num", t));
        else if (t === "true" || t === "false") cell.appendChild(createTokSpan("tok-bool", t));
        else if (t === "null" || t === "undefined") cell.appendChild(createTokSpan("tok-null", t));
        else cell.appendChild(createTokSpan("tok-kw", t));
        last = jsRe.lastIndex;
      }
      if (last < line.length) cell.appendChild(document.createTextNode(line.slice(last)));
      if (line.length === 0) cell.appendChild(document.createTextNode(" "));
      row.append(ln, cell);
      codeBox.appendChild(row);
    });
    wrap.appendChild(codeBox);
    return { node: wrap, rawText: String(codeText || "") };
  }

  function createFormattedTextOrDiffNode(rawText) {
    const text = String(rawText || "");
    const trimmed = text.trim();
    if ((trimmed.startsWith("{") && trimmed.endsWith("}")) || (trimmed.startsWith("[") && trimmed.endsWith("]"))) {
      try {
        const parsed = JSON.parse(trimmed);
        return createHighlightedJsonNode(parsed);
      } catch {}
    }
    return { node: createPlainOrDiffLinesNode(text), rawText: text };
  }

  function createPlainOrDiffLinesNode(text) {
    const pre = document.createElement('div');
    pre.className = 'inspector-code-block';
    const lines = String(text || "").split("\n");
    const hasDiffOrAnchor = lines.some(l => /^[+\-\s]?[a-z]{5}│/.test(l));
    if (!hasDiffOrAnchor) {
      pre.textContent = text;
      return pre;
    }
    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i];
      if (/^\+[a-z]{5}│/.test(line)) {
        pre.appendChild(createTokSpan("diff-line-add", line));
      } else if (/^-[a-z]{5}│/.test(line)) {
        pre.appendChild(createTokSpan("diff-line-del", line));
      } else {
        const anchorMatch = /^(\s*[a-z]{5}│)(.*)$/.exec(line);
        if (anchorMatch) {
          pre.appendChild(createTokSpan("anchor-gutter", anchorMatch[1]));
          pre.appendChild(document.createTextNode(anchorMatch[2] + (i < lines.length - 1 ? "\n" : "")));
        } else {
          pre.appendChild(document.createTextNode(line + (i < lines.length - 1 ? "\n" : "")));
        }
      }
    }
    return pre;
  }

  function parseQueryObject(rawQuery) {
    if (!rawQuery) return null;
    const cleaned = cleanMcpUrl(rawQuery).replace(/^\?/, "");
    if (!cleaned) return null;
    try {
      const sp = new URLSearchParams(cleaned);
      const out = {};
      for (const [k, v] of sp.entries()) {
        out[k] = k === "state" && v.length > 48 ? `${v.slice(0, 24)}… (${v.length} chars)` : cleanMcpUrl(v);
      }
      return Object.keys(out).length ? out : null;
    } catch {
      return { raw: cleaned };
    }
  }

  function buildInspectorContent(entry, cls, tab) {
    const zh = isZh();
    if (tab === 'args') {
      if (!cls.tool) {
        const queryObj = parseQueryObject(entry.http?.query || (cls.url.includes("?") ? cls.url.split("?")[1] : ""));
        const reqPayload = {
          method: cls.method,
          endpoint: cls.pathOnly || "/mcp",
          category: cls.badgeLabel,
          ...(entry.mcpMethod ? { mcpMethod: entry.mcpMethod } : {}),
          summary: formatMcpSummary(entry, cls),
          ...(queryObj ? { query: queryObj } : {})
        };
        return createHighlightedJsonNode(reqPayload);
      }
      const params = entry.params || {};
      if (cls.isCodemode && (typeof params.code === 'string' || typeof params.script === 'string')) {
        return createHighlightedJsNode(params.code || params.script);
      }
      const displayParams = { ...params };
      if (typeof displayParams.path === "string") {
        displayParams.path = formatCompactPath(displayParams.path);
      }
      const rendered = createHighlightedJsonNode(displayParams);
      return { node: rendered.node, rawText: JSON.stringify(params, null, 2) };
    }

    if (tab === 'output') {
      if (entry.error) {
        const errText = String(entry.error);
        return { node: createPlainOrDiffLinesNode(errText), rawText: errText };
      }
      if (entry.output === undefined || entry.output === null || entry.output === "") {
        const emptyMsg = zh ? "（无响应载荷 — 纯状态码响应）" : "(No response body — status-only response)";
        return { node: createTokSpan("tok-null", emptyMsg), rawText: "" };
      }
      const outStr = String(entry.output);
      const cmMatch = /^(Script (?:completed|failed))\nWall time ([^\n]+)\nOutput:\n\n([\s\S]*)$/.exec(outStr);
      if (cmMatch) {
        const frag = document.createDocumentFragment();
        const banner = document.createElement('div');
        const ok = cmMatch[1].includes("completed");
        banner.className = `inspector-banner ${ok ? "is-ok" : "is-err"}`;
        banner.textContent = `${ok ? "✓" : "✕"} ${cmMatch[1]} · Wall time ${cmMatch[2]}`;
        frag.appendChild(banner);
        const formatted = createFormattedTextOrDiffNode(cmMatch[3]);
        frag.appendChild(formatted.node);
        return { node: frag, rawText: formatted.rawText || outStr };
      }
      const lensMatch = /^(\[pi-lens:[^\]]+\])\n\n([\s\S]*)$/.exec(outStr);
      if (lensMatch) {
        const frag = document.createDocumentFragment();
        const banner = document.createElement('div');
        banner.className = 'inspector-banner';
        banner.textContent = lensMatch[1].slice(1, -1);
        frag.appendChild(banner);
        frag.appendChild(createPlainOrDiffLinesNode(lensMatch[2]));
        return { node: frag, rawText: outStr };
      }
      return createFormattedTextOrDiffNode(outStr);
    }

    // HTTP Context tab
    const http = entry.http;
    if (!http) {
      const msg = zh ? "（无入站 HTTP 上下文）" : "(No inbound HTTP context)";
      return { node: createTokSpan("tok-null", msg), rawText: "" };
    }
    const cleanPath = cls.pathOnly || "/mcp";
    const queryObj = parseQueryObject(http.query || (cls.url.includes("?") ? cls.url.split("?")[1] : ""));
    const rawObj = {
      method: http.method || cls.method,
      endpoint: cleanPath,
      status: http.status || cls.status,
      clientIp: http.ip || "127.0.0.1",
      auth: http.auth || "None",
      ...(http.userAgent ? { userAgent: http.userAgent } : {}),
      ...(http.requestId ? { requestId: http.requestId } : {}),
      ...(queryObj ? { query: queryObj } : {}),
      ...(http.headers ? { requestHeaders: http.headers } : {}),
      ...(http.responseHeaders ? { responseHeaders: http.responseHeaders } : {})
    };
    return createHighlightedJsonNode(rawObj);
  }

  function renderInspector() {
    const inspector = document.getElementById('diag-inspector');
    const metaEl = document.getElementById('inspector-meta');
    const preEl = document.getElementById('inspector-pre');
    if (!inspector || !metaEl || !preEl) return;

    const stream = state.diagStream;
    const buffer = getActiveStreamBuffer(stream);
    const selected = state.selectedLogId
      ? buffer.find(item => getLogId(item) === state.selectedLogId)
      : null;

    const resizer = document.getElementById('diag-resizer');
    if (stream !== 'mcp' || !state.inspectorOpen || !selected) {
      inspector.classList.add('is-hidden');
      resizer?.classList.add('is-hidden');
      return;
    }

    inspector.classList.remove('is-hidden');
    resizer?.classList.remove('is-hidden');
    metaEl.replaceChildren();

    const timeStr = selected.timestamp ? new Date(selected.timestamp).toLocaleTimeString() : '—';
    const cls = classifyMcpEntry(selected);
    const methodBadge = document.createElement('span');
    methodBadge.className = formatMethodBadgeClass(cls.method);
    methodBadge.textContent = cls.method;

    const statusBadge = document.createElement('span');
    statusBadge.className = formatStatusBadgeClass(cls);
    statusBadge.textContent = String(cls.status);

    metaEl.append(methodBadge, statusBadge);
    if (cls.isCodemode) {
      const mainBadge = document.createElement('span');
      mainBadge.className = 'badge-mono badge-code';
      mainBadge.textContent = 'codemode';
      metaEl.appendChild(mainBadge);
      for (const tName of cls.codemodeTools.slice(0, 4)) {
        const b = document.createElement('span');
        b.className = 'badge-mono badge-subtool';
        b.textContent = tName;
        metaEl.appendChild(b);
      }
    } else {
      const toolBadge = document.createElement('span');
      toolBadge.className = cls.tool ? 'badge-mono badge-tool' : (cls.isHealth ? 'badge-mono badge-health' : (cls.isOauth ? 'badge-mono badge-oauth' : 'badge-mono badge-muted'));
      toolBadge.textContent = cls.badgeLabel;
      metaEl.appendChild(toolBadge);
    }

    const compactSummary = cls.tool ? formatMcpSummary(selected, cls) : "";
    if (compactSummary) {
      const pathSpan = document.createElement('span');
      pathSpan.className = 'inspector-meta-path';
      pathSpan.textContent = compactSummary;
      pathSpan.title = compactSummary;
      metaEl.appendChild(pathSpan);
    }

    const timing = document.createElement('span');
    timing.className = 'inspector-meta-time';
    timing.textContent = `${selected.duration !== undefined ? `${selected.duration}ms · ` : ''}${timeStr}`;
    metaEl.appendChild(timing);

    // Context-aware dynamic tab labels
    document.querySelectorAll('#inspector-tabs .segmented-tab').forEach(tabBtn => {
      const key = tabBtn.dataset.inspectorTab;
      if (key === "args") {
        tabBtn.textContent = t(cls.isCodemode ? "Script" : (cls.tool ? "Arguments" : "Request"));
      } else if (key === "output") {
        tabBtn.textContent = t(cls.isError ? "Error" : "Response");
      } else {
        tabBtn.textContent = t("HTTP Context");
      }
      const active = key === state.inspectorTab;
      tabBtn.classList.toggle('is-active', active);
      tabBtn.setAttribute('aria-selected', String(active));
    });
    requestAnimationFrame(() => updateSlider(document.getElementById('inspector-tabs')));

    const isErrTab = state.inspectorTab === 'output' && cls.isError;
    preEl.classList.toggle('is-error', isErrTab);
    preEl.replaceChildren();
    const built = buildInspectorContent(selected, cls, state.inspectorTab);
    preEl.appendChild(built.node);
    preEl.dataset.copyText = built.rawText ?? preEl.textContent ?? "";
  }

  function prependStreamRow(stream, entry) {
    const container = getActiveStreamContainer(stream);
    if (!container) return;
    const emptyEl = container.querySelector('.pi-tools-empty');
    if (emptyEl) emptyEl.remove();

    const row = createStreamRowElement(stream, entry);
    if (container.firstChild) {
      container.insertBefore(row, container.firstChild);
    } else {
      container.appendChild(row);
    }
    while (container.children.length > MAX_DOM_LOG_ITEMS) {
      container.lastElementChild?.remove();
    }
  }

  function renderActiveLogStream() {
    const stream = state.diagStream;
    const mcpBox = document.getElementById('activity-table-container');
    const tunBox = document.getElementById('tunnel-table-container');
    const runBox = document.getElementById('runtime-table-container');
    const cpBox = document.getElementById('checkpoints-container');
    const docBox = document.getElementById('doctor-container');
    const telemetryStrip = document.getElementById('diag-telemetry-strip');
    if (mcpBox) mcpBox.style.display = stream === 'mcp' ? 'block' : 'none';
    if (tunBox) tunBox.style.display = stream === 'tunnel' ? 'block' : 'none';
    if (runBox) runBox.style.display = stream === 'runtime' ? 'block' : 'none';
    if (cpBox) cpBox.style.display = stream === 'checkpoints' ? 'block' : 'none';
    if (docBox) docBox.style.display = stream === 'doctor' ? 'block' : 'none';
    if (telemetryStrip) {
      telemetryStrip.style.display = (stream === 'checkpoints' || stream === 'doctor') ? 'none' : '';
    }

    if (stream === 'checkpoints') {
      void renderCheckpointsPanel();
      return;
    }
    if (stream === 'doctor') {
      void renderDoctorPanel();
      return;
    }

    updateTelemetryStrip();

    const container = getActiveStreamContainer(stream);
    if (!container) return;
    container.replaceChildren();

    const buffer = getActiveStreamBuffer(stream);
    const matched = [];
    for (let i = buffer.length - 1; i >= 0; i -= 1) {
      const entry = buffer[i];
      if (entryMatchesActiveFilters(stream, entry)) {
        matched.push(entry);
        if (matched.length >= MAX_DOM_LOG_ITEMS) break;
      }
    }

    if (matched.length === 0) {
      const empty = document.createElement('div');
      empty.className = 'pi-tools-empty';
      empty.style.textAlign = 'center';
      empty.style.padding = '36px 16px';
      if (buffer.length > 0) {
        empty.textContent = isZh() ? '当前筛选条件下暂无匹配日志。' : 'No matching log entries for active filters.';
      } else {
        const emptyMsg = stream === 'tunnel'
          ? 'Waiting for tunnel events...'
          : (stream === 'runtime' ? 'Waiting for runtime events...' : 'Waiting for AI assistant MCP requests...');
        empty.textContent = t(emptyMsg);
      }
      container.appendChild(empty);
    } else if (stream === 'mcp') {
      const fragment = document.createDocumentFragment();
      for (const entry of matched) {
        fragment.appendChild(createStreamRowElement(stream, entry));
      }
      container.appendChild(fragment);
    } else {
      const chronological = matched.reverse();
      const fragment = document.createDocumentFragment();
      for (const entry of chronological) {
        fragment.appendChild(createConsoleLineElement(entry));
      }
      container.appendChild(fragment);
      container.scrollTop = container.scrollHeight;
    }

    renderInspector();
  }

  async function loadInitialLogs() {
    try {
      const data = await window.api.getRecentLogs();
      mcpLogs.length = 0;
      tunnelLogs.length = 0;
      runtimeLogs.length = 0;

      if (Array.isArray(data?.tunnelLogs)) {
        for (const item of data.tunnelLogs) pushBufferedLog(tunnelLogs, 1000, item);
      }
      if (Array.isArray(data?.appRuntimeLogs)) {
        for (const item of data.appRuntimeLogs) pushBufferedLog(runtimeLogs, 1000, item);
      }
      if (Array.isArray(data?.mcpLogs)) {
        for (const item of data.mcpLogs) pushBufferedLog(mcpLogs, 500, item);
      }

      updateSidebarErrorBadge();
      if (state.workspace === 'diagnostics') {
        renderActiveLogStream();
      } else {
        pendingLogsRender.mcp = true;
        pendingLogsRender.tunnel = true;
        pendingLogsRender.runtime = true;
      }
    } catch (err) {
      console.error('Failed to load initial logs:', err);
    }
  }

  function redactSafeText(text) {
    const cleaned = cleanMcpUrl(String(text ?? ''))
      .replace(/mcp_[ar]t_[A-Za-z0-9_-]{20,}/g, '[mcp-token-redacted]')
      .replace(/\bBearer\s+[A-Za-z0-9._~-]{20,}\b/gi, 'Bearer [redacted]');
    if (typeof PathUtils.redactSensitivePaths === 'function') {
      return PathUtils.redactSensitivePaths(cleaned);
    }
    return cleaned
      .replace(/\/Users\/[^/\s"']+/g, '/Users/[username]')
      .replace(/\/home\/[^/\s"']+/g, '/home/[username]')
      .replace(/([A-Za-z]:)(\\\\|\\|\/)Users\2[^/\s"'\\]+/g, '$1$2Users$2[username]');
  }

  async function exportSafeLog() {
    const exportBtn = document.getElementById('export-safe-log-btn');
    const safeJsonParse = (str, fallback = null) => {
      try { return JSON.parse(str); } catch { return fallback; }
    };
    const payload = {
      exportedAt: new Date().toISOString(),
      mcpRequests: mcpLogs.map(l => ({
        ...l,
        params: safeJsonParse(redactSafeText(JSON.stringify(l.params || {})), l.params),
        output: redactSafeText(l.output || ''),
        error: redactSafeText(l.error || ''),
        http: l.http ? { ...l.http, url: redactSafeText(l.http.url), ip: redactSafeText(l.http.ip) } : null
      })),
      tunnelLogs: tunnelLogs.map(l => ({
        ...l,
        message: redactSafeText(l.message),
        detail: l.detail ? safeJsonParse(redactSafeText(JSON.stringify(l.detail)), l.detail) : null
      })),
      appRuntimeLogs: runtimeLogs.map(l => ({
        ...l,
        message: redactSafeText(l.message),
        detail: l.detail ? safeJsonParse(redactSafeText(JSON.stringify(l.detail)), l.detail) : null
      }))
    };

    try {
      await navigator.clipboard.writeText(JSON.stringify(payload, null, 2));
      if (exportBtn) {
        exportBtn.textContent = t('Copied ✓');
        exportBtn.classList.add('is-success');
        setTimeout(() => {
          exportBtn.textContent = t('Safe Copy');
          exportBtn.classList.remove('is-success');
        }, 1400);
      }
    } catch (err) {
      console.error('Failed to export log:', err);
      showToast(t('Copy Failed'), 'error');
    }
  }

  async function clearAllLogs() {
    const clearBtn = document.getElementById('clear-all-logs-btn');
    mcpLogs.length = 0;
    tunnelLogs.length = 0;
    runtimeLogs.length = 0;
    pendingLogsRender.mcp = false;
    pendingLogsRender.tunnel = false;
    pendingLogsRender.runtime = false;
    state.selectedLogId = '';
    state.inspectorOpen = false;
    updateSidebarErrorBadge();

    try {
      await window.api.clearLogs();
    } catch (err) {
      console.error('Failed to clear persisted logs:', err);
      showToast(isZh() ? '清除后台日志失败' : 'Failed to clear persisted logs', 'error');
    }

    renderActiveLogStream();
    if (clearBtn) {
      clearBtn.textContent = t('Cleared ✓');
      clearBtn.classList.add('is-success');
      setTimeout(() => {
        clearBtn.textContent = t('Clear');
        clearBtn.classList.remove('is-success');
      }, 1400);
    }
  }

  /* =====================================================================
     DIRTY STATE TRACKING, UNIFIED SAVE & APPLY, DISCARD
     ===================================================================== */
  function readCurrentFormValues() {
    return {
      tunnelMode: document.getElementById('tunnel-mode-select')?.value || state.tunnelMode,
      cfConfigPath: document.getElementById('cf-config-path')?.value?.trim() || '',
      mcpUrl: document.getElementById('mcp-url')?.value?.trim() || '',
      listenHost: document.getElementById('listen-host')?.value || '127.0.0.1',
      listenPort: String(document.getElementById('listen-port')?.value || '').trim(),
      funnelPort: String(document.getElementById('funnel-port-select')?.value || '443').trim(),
      binaryPath: document.getElementById('openai-binary-path')?.value?.trim() || '',
      tunnelId: document.getElementById('openai-tunnel-id')?.value?.trim() || '',
      tunnelApiKey: document.getElementById('openai-api-key')?.value?.trim() || '',
      sslCertPath: document.getElementById('custom-ssl-cert-path')?.value?.trim() || '',
      sslKeyPath: document.getElementById('custom-ssl-key-path')?.value?.trim() || '',
      adminPass: document.getElementById('admin-pass')?.value || '',
      tokenValidity: document.getElementById('token-validity-select')?.value || '24h',
      oauthClientId: document.getElementById('oauth-client-id')?.value?.trim() || '',
      oauthClientSecret: document.getElementById('oauth-client-secret')?.value || '',
      codemode: state.codemode,
      piEnabled: isSwitchChecked('pi-enabled-toggle'),
      clientAutoApprove: isSwitchChecked('client-auto-approve-toggle'),
      piBinaryPath: document.getElementById('pi-binary-path')?.value?.trim() || '',
      defaultCapabilitiesEnabled: isSwitchChecked('default-capabilities-toggle'),
      defaultTools: getSelectedDefaultToolNames(),
      piTools: getSelectedPiToolNames(),
      piDisabledMcpServers: Array.from(disabledMcpServerSet).sort(),
      mcpInstructions: document.getElementById('mcp-instructions')?.value || '',
      fsRoot: document.getElementById('fs-root')?.value?.trim() || '~/',
      mountedFolders: normalizeMountedFoldersList(state.mountedFolders),
      protectSensitivePaths: isSwitchChecked('protect-sensitive-toggle'),
      environmentPath: document.getElementById('environment-path')?.value || '',
      shellPolicy: state.shellPolicy,
      shellAllowlistRaw: document.getElementById('shell-allow')?.value || '',
      shellDenylistRaw: document.getElementById('shell-deny')?.value || ''
    };
  }

  function getDirtyDomains() {
    if (!savedSnapshot) return [];
    const cur = readCurrentFormValues();
    const dirty = [];

    const networkDirty = cur.tunnelMode !== savedSnapshot.tunnelMode
      || cur.listenHost !== savedSnapshot.listenHost
      || cur.listenPort !== savedSnapshot.listenPort
      || (cur.tunnelMode === 'cloudflare-named' && (
        cur.cfConfigPath !== savedSnapshot.cfConfigPath
        || cur.mcpUrl !== savedSnapshot.mcpUrl
        || cur.binaryPath !== savedSnapshot.binaryPath
      ))
      || (cur.tunnelMode === 'cloudflare-quick' && (
        cur.binaryPath !== savedSnapshot.binaryPath
      ))
      || (cur.tunnelMode === 'tailscale-funnel' && (
        cur.binaryPath !== savedSnapshot.binaryPath
        || cur.funnelPort !== savedSnapshot.funnelPort
      ))
      || (cur.tunnelMode === 'openai' && (
        cur.binaryPath !== savedSnapshot.binaryPath
        || cur.tunnelId !== savedSnapshot.tunnelId
        || cur.tunnelApiKey !== savedSnapshot.tunnelApiKey
      ))
      || (cur.tunnelMode === 'custom' && (
        cur.mcpUrl !== savedSnapshot.mcpUrl
        || cur.sslCertPath !== savedSnapshot.sslCertPath
        || cur.sslKeyPath !== savedSnapshot.sslKeyPath
      ));
    if (networkDirty) dirty.push('network');

    if (cur.adminPass !== (savedSnapshot.adminPass || '') || cur.tokenValidity !== savedSnapshot.tokenValidity) {
      dirty.push('access');
    }

    if (cur.oauthClientId !== savedSnapshot.oauthClientId
      || cur.oauthClientSecret !== (savedSnapshot.oauthClientSecret || '')
      || state.pendingClearOauthSecret) {
      dirty.push('oauth');
    }

    const capsDirty = cur.codemode !== savedSnapshot.codemode
      || cur.piEnabled !== savedSnapshot.piEnabled
      || cur.clientAutoApprove !== savedSnapshot.clientAutoApprove
      || cur.piBinaryPath !== savedSnapshot.piBinaryPath
      || cur.defaultCapabilitiesEnabled !== savedSnapshot.defaultCapabilitiesEnabled
      || JSON.stringify(cur.defaultTools) !== JSON.stringify(savedSnapshot.defaultTools)
      || JSON.stringify(cur.piTools) !== JSON.stringify(getComparableSavedPiTools())
      || JSON.stringify(cur.piDisabledMcpServers) !== JSON.stringify(savedSnapshot.piDisabledMcpServers || [])
      || cur.mcpInstructions !== savedSnapshot.mcpInstructions;
    if (capsDirty) dirty.push('capabilities');

    const sandboxDirty = cur.fsRoot !== savedSnapshot.fsRoot
      || JSON.stringify(cur.mountedFolders) !== JSON.stringify(savedSnapshot.mountedFolders || [])
      || cur.protectSensitivePaths !== Boolean(savedSnapshot.protectSensitivePaths)
      || cur.environmentPath !== savedSnapshot.environmentPath
      || cur.shellPolicy !== savedSnapshot.shellPolicy
      || cur.shellAllowlistRaw.trim() !== savedSnapshot.shellAllowlistRaw.trim()
      || cur.shellDenylistRaw.trim() !== savedSnapshot.shellDenylistRaw.trim();
    if (sandboxDirty) dirty.push('sandbox');

    return dirty;
  }

  function updateDirtyState() {
    const bar = document.getElementById('save-bar');
    const text = document.getElementById('save-bar-text');
    if (!bar) return;
    const dirtyDomains = getDirtyDomains();
    const isDirty = dirtyDomains.length > 0;
    bar.classList.toggle('is-visible', isDirty);
    if (text && isDirty) {
      const domainLabels = {
        network: isZh() ? '隧道网络' : 'Tunnel',
        access: isZh() ? '访问与令牌' : 'Access',
        oauth: 'OAuth',
        capabilities: isZh() ? '能力与 Codemode' : 'Capabilities',
        sandbox: isZh() ? '本地沙箱' : 'Sandbox'
      };
      const names = dirtyDomains.map(d => domainLabels[d] || d).join(', ');
      text.textContent = isZh() ? `未保存的更改：${names}` : `Unsaved changes: ${names}`;
    }
  }

  const scheduleUpdateDirtyState = rafThrottle(updateDirtyState);

  function captureSnapshot(config, providerConfig) {
    const mode = config.tunnelMode || 'cloudflare-named';
    const codemode = config.piCodemodeMode === 'only' ? 'only' : 'hybrid';
    const shellAllowlistRaw = (config.shellAllowlist || []).join(', ');
    const shellDenylistRaw = (config.shellDenylist || []).join(', ');
    const isQuickPlaceholder = mode === 'cloudflare-quick'
      && !state.running
      && String(providerConfig.mcpUrl || '').includes('mcp.yourdomain.com');

    if (!state.tunnelMode || state.tunnelMode === mode) {
      window.currentMcpPath = providerConfig.mcpPath || '/mcp';
    }
    savedSnapshot = {
      tunnelMode: mode,
      cfConfigPath: providerConfig.cfConfigPath || '',
      mcpUrl: isQuickPlaceholder ? '' : (providerConfig.mcpUrl || ''),
      mcpPath: providerConfig.mcpPath || '/mcp',
      listenHost: providerConfig.listenHost || '127.0.0.1',
      listenPort: String(providerConfig.listenPort || 3000),
      funnelPort: String(providerConfig.funnelPort || 443),
      binaryPath: providerConfig.binaryPath || providerConfig.openaiBinaryPath || providerConfig.cfBinaryPath || '',
      tunnelId: providerConfig.tunnelId || providerConfig.openaiTunnelId || '',
      tunnelApiKey: providerConfig.tunnelApiKey || providerConfig.openaiApiKey || '',
      sslCertPath: providerConfig.sslCertPath || '',
      sslKeyPath: providerConfig.sslKeyPath || '',
      adminPass: config.adminSecret || '',
      adminSecretConfigured: !!config.adminSecretConfigured,
      adminSecretNeedsReset: !!config.adminSecretNeedsReset,
      tokenValidity: config.tokenValidity || '24h',
      oauthClientId: config.oauthClientId || '',
      oauthClientSecret: config.oauthClientSecret || '',
      oauthClientSecretConfigured: config.oauthClientSecretConfigured !== undefined
        ? !!config.oauthClientSecretConfigured
        : !!savedSnapshot?.oauthClientSecretConfigured,
      codemode,
      piEnabled: config.piEnabled === true,
      clientAutoApprove: config.clientAutoApprove !== false,
      piBinaryPath: config.piBinaryPath || '',
      defaultCapabilitiesEnabled: config.defaultCapabilitiesEnabled !== false,
      defaultTools: Array.isArray(config.defaultTools) ? [...config.defaultTools].sort() : [],
      piTools: Array.isArray(config.piTools) ? [...config.piTools].sort() : [],
      piDisabledMcpServers: Array.isArray(config.piDisabledMcpServers) ? [...config.piDisabledMcpServers].sort() : [],
      mcpInstructions: typeof config.mcpInstructions === 'string'
        ? config.mcpInstructions
        : currentMcpInstructionDefault(config.piEnabled === true, codemode),
      fsRoot: config.fsRoot || '~/',
      mountedFolders: normalizeMountedFoldersList(config.mountedFolders),
      protectSensitivePaths: Boolean(config.protectSensitivePaths),
      environmentPath: typeof config.environmentPath === 'string' ? config.environmentPath : '',
      shellPolicy: config.shellPolicy || 'unrestricted',
      shellAllowlistRaw,
      shellDenylistRaw
    };
  }

  async function applySavedSnapshotToUI() {
    if (!savedSnapshot) return;
    state.pendingClearOauthSecret = false;
    state.codemode = savedSnapshot.codemode;
    state.tunnelMode = savedSnapshot.tunnelMode;
    state.shellPolicy = savedSnapshot.shellPolicy;
    state.mountedFolders = normalizeMountedFoldersList(savedSnapshot.mountedFolders);
    state.protectSensitivePaths = Boolean(savedSnapshot.protectSensitivePaths);

    document.querySelectorAll('#codemode-segmented .segmented-tab').forEach(btn => {
      const active = btn.dataset.codemode === state.codemode;
      btn.classList.toggle('is-active', active);
      btn.setAttribute('aria-checked', String(active));
    });
    setSwitchChecked('pi-enabled-toggle', savedSnapshot.piEnabled);
    setSwitchChecked('client-auto-approve-toggle', savedSnapshot.clientAutoApprove);
    setSwitchChecked('default-capabilities-toggle', savedSnapshot.defaultCapabilitiesEnabled);

    const setVal = (id, v) => {
      const el = document.getElementById(id);
      if (el) el.value = v ?? '';
    };
    setVal('pi-binary-path', savedSnapshot.piBinaryPath);
    setVal('mcp-instructions', savedSnapshot.mcpInstructions);
    setVal('oauth-client-id', savedSnapshot.oauthClientId);
    setVal('oauth-client-secret', savedSnapshot.oauthClientSecret || '');
    setVal('admin-pass', savedSnapshot.adminPass || '');
    setVal('token-validity-select', savedSnapshot.tokenValidity);
    setVal('fs-root', savedSnapshot.fsRoot);
    setSwitchChecked('protect-sensitive-toggle', savedSnapshot.protectSensitivePaths);
    renderMountedFolders();
    setVal('environment-path', savedSnapshot.environmentPath);
    setVal('shell-allow', savedSnapshot.shellAllowlistRaw);
    setVal('shell-deny', savedSnapshot.shellDenylistRaw);

    disabledMcpServerSet = new Set(savedSnapshot.piDisabledMcpServers || []);
    renderDefaultCapabilityTools(defaultCapabilityTools, savedSnapshot.defaultTools);
    syncCoreSupersededState();
    renderSubMcpPills();

    if (piCapabilitiesLoaded) {
      const savedSet = new Set(savedSnapshot.piTools);
      document.querySelectorAll('#pi-tools-list .pi-tool-checkbox').forEach(cb => {
        cb.checked = savedSet.has(cb.value);
      });
      updatePiToolsSummary();
    }

    await loadProviderFields(savedSnapshot.tunnelMode);
    updateShellStatus(savedSnapshot.shellPolicy);
    updateAdminPassHint();
    renderOAuthClientUI();
    renderCodemodeMeter();
    renderConnectWorkspace();
    updateDirtyState();
    requestAnimationFrame(updateAllSliders);
  }

  async function saveDirtyChanges({ domains = getDirtyDomains() } = {}) {
    if (!domains.length) return;
    const applyBtn = document.getElementById('apply-changes-btn');
    const cur = readCurrentFormValues();

    if (domains.includes('network')) {
      const port = Number(cur.listenPort);
      if (!Number.isInteger(port) || port < 1 || port > 65535) {
        setWorkspace('tunnel');
        showToast(t('Enter a valid port between 1 and 65535'), 'warning');
        document.getElementById('listen-port')?.focus();
        return;
      }
      if (cur.tunnelMode === 'cloudflare-named' && !String(cur.cfConfigPath || '').trim()) {
        setWorkspace('tunnel');
        showToast(t('Please select or enter a Cloudflare config file path (config.yml).'), 'warning');
        document.getElementById('cf-config-path')?.focus();
        return;
      }
      if (cur.tunnelMode === 'tailscale-funnel') {
        const funnelPort = Number(cur.funnelPort);
        if (![443, 8443, 10000].includes(funnelPort)) {
          setWorkspace('tunnel');
          showToast(t('Invalid Funnel HTTPS port. Choose 443, 8443, or 10000.'), 'warning');
          document.getElementById('funnel-port-select')?.focus();
          return;
        }
      }
      if (cur.tunnelMode === 'custom') {
        const sslCheck = await validateCustomSslInputs();
        if (!sslCheck.valid) {
          setWorkspace('tunnel');
          showToast(sslCheck.error, 'warning');
          return;
        }
      }
    }

    if (applyBtn) {
      applyBtn.disabled = true;
      applyBtn.classList.add('is-loading');
    }

    try {
      const wasRunning = await window.api.getServiceState();
      const piBinaryChanged = domains.includes('capabilities')
        && cur.piBinaryPath !== (savedSnapshot?.piBinaryPath || '');
      const coreCapsChanged = domains.includes('capabilities') && (
        cur.defaultCapabilitiesEnabled !== savedSnapshot?.defaultCapabilitiesEnabled
        || JSON.stringify(cur.defaultTools) !== JSON.stringify(savedSnapshot?.defaultTools)
        || cur.clientAutoApprove !== savedSnapshot?.clientAutoApprove
      );

      if (domains.includes('access') && cur.adminPass.length > 0 && cur.adminPass !== (savedSnapshot?.adminPass || '')) {
        const ok = await window.api.saveSecret(cur.adminPass);
        if (!ok) throw new Error(isZh() ? '保存管理员密码失败' : 'Failed to save admin password');
        savedSnapshot.adminPass = cur.adminPass;
        savedSnapshot.adminSecretConfigured = true;
        savedSnapshot.adminSecretNeedsReset = false;
        updateAdminPassHint();
      }

      const payload = {};
      if (domains.includes('network')) {
        Object.assign(payload, {
          tunnelMode: cur.tunnelMode,
          listenHost: cur.listenHost,
          listenPort: Number(cur.listenPort),
          funnelPort: Number(cur.funnelPort) || 443,
          cfConfigPath: cur.cfConfigPath,
          mcpUrl: cur.mcpUrl,
          binaryPath: cur.binaryPath,
          tunnelId: cur.tunnelId,
          tunnelApiKey: cur.tunnelApiKey,
          sslCertPath: cur.sslCertPath,
          sslKeyPath: cur.sslKeyPath
        });
      }
      if (domains.includes('access')) {
        payload.tokenValidity = cur.tokenValidity;
      }
      if (domains.includes('oauth')) {
        payload.oauthClientId = cur.oauthClientId;
        if (cur.oauthClientSecret.length > 0) {
          payload.oauthClientSecret = cur.oauthClientSecret;
        } else if (state.pendingClearOauthSecret) {
          payload.clearOauthClientSecret = true;
        }
      }
      if (domains.includes('capabilities')) {
        if (cur.piEnabled && !piCapabilitiesLoaded) {
          await ensurePiCapabilitiesLoaded();
        }
        const finalPiTools = buildPersistedPiTools();
        Object.assign(payload, {
          piCodemodeMode: cur.codemode,
          piEnabled: cur.piEnabled,
          clientAutoApprove: cur.clientAutoApprove,
          piBinaryPath: cur.piBinaryPath,
          defaultCapabilitiesEnabled: cur.defaultCapabilitiesEnabled,
          defaultTools: cur.defaultTools,
          piTools: finalPiTools,
          piMergeSubMcps: true,
          piDisabledMcpServers: cur.piDisabledMcpServers,
          mcpInstructions: cur.mcpInstructions
        });
      }
      if (domains.includes('sandbox')) {
        Object.assign(payload, {
          fsRoot: cur.fsRoot || '~/',
          mountedFolders: cur.mountedFolders,
          protectSensitivePaths: cur.protectSensitivePaths,
          environmentPath: cur.environmentPath,
          shellPolicy: cur.shellPolicy,
          shellAllowlist: cur.shellAllowlistRaw.split(',').map(s => s.trim()).filter(Boolean),
          shellDenylist: cur.shellDenylistRaw.split(',').map(s => s.trim()).filter(Boolean)
        });
      }

      if (Object.keys(payload).length > 0) {
        const updatedConfig = await window.api.saveConfig(payload);
        if (domains.includes('oauth')) {
          if (state.pendingClearOauthSecret) {
            document.getElementById('oauth-client-secret').value = '';
            savedSnapshot.oauthClientSecret = '';
            savedSnapshot.oauthClientSecretConfigured = false;
          } else if (cur.oauthClientSecret.length > 0) {
            savedSnapshot.oauthClientSecret = cur.oauthClientSecret;
            savedSnapshot.oauthClientSecretConfigured = true;
          }
          state.pendingClearOauthSecret = false;
        }
        const refreshed = updatedConfig || await window.api.getConfig(cur.tunnelMode);
        captureSnapshot(refreshed, refreshed);
      }

      renderOAuthClientUI();
      updateShellStatus(cur.shellPolicy);
      updateDirtyState();

      if (piBinaryChanged && cur.piEnabled) {
        await ensurePiCapabilitiesLoaded({ forceReload: true });
      }

      const needsFullServiceRestart = wasRunning && (
        domains.includes('network')
        || domains.includes('oauth')
        || (domains.includes('access') && cur.tunnelMode !== 'openai')
        || coreCapsChanged
      );
      const needsPiHotReload = wasRunning && !needsFullServiceRestart && (
        domains.includes('capabilities')
        || domains.includes('sandbox')
      );
      let restartOk = true;
      if (needsFullServiceRestart) {
        restartOk = await restartCurrentServices(cur.tunnelMode);
      } else if (needsPiHotReload && typeof window.api.reloadPiWorker === 'function') {
        const reloaded = await window.api.reloadPiWorker();
        if (cur.piEnabled && reloaded?.available) {
          renderPiCapabilityTools(reloaded);
        }
      }

      renderBridgeState();
      renderConnectWorkspace();
      if (restartOk) showToast(t('Saved ✓'), 'success');
    } catch (err) {
      const msg = err?.message || String(err);
      console.error('Failed to save settings:', err);
      showToast(`${t('Failed to save settings')}: ${msg}`, 'error', 4200);
    } finally {
      if (applyBtn) {
        applyBtn.disabled = false;
        applyBtn.classList.remove('is-loading');
      }
    }
  }

  // Expose legacy save wrappers safely in case any helper calls them directly
  window.saveNetworkSettings = () => saveDirtyChanges({ domains: ['network'] });
  window.saveAccessSettings = () => saveDirtyChanges({ domains: ['access'] });
  window.saveSandboxSettings = () => saveDirtyChanges({ domains: ['sandbox'] });
  window.saveMcpCapabilitySettings = () => saveDirtyChanges({ domains: ['capabilities'] });
  window.exportSafeLog = exportSafeLog;
  window.clearAllLogs = clearAllLogs;

  /* =====================================================================
     DOM INITIALIZATION & EVENT WIRING
     ===================================================================== */
  function bindStaticEvents() {
    // Workspace navigation + arrow key support
    const navButtons = Array.from(document.querySelectorAll('.nav-item[data-workspace]'));
    navButtons.forEach((btn, idx) => {
      btn.addEventListener('click', () => setWorkspace(btn.dataset.workspace));
      btn.addEventListener('keydown', e => {
        if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
          e.preventDefault();
          const next = (idx + (e.key === 'ArrowDown' ? 1 : -1) + navButtons.length) % navButtons.length;
          navButtons[next].focus();
          setWorkspace(navButtons[next].dataset.workspace);
        }
      });
    });

    // Bridge connect/disconnect
    document.getElementById('power-btn')?.addEventListener('click', toggleBridgeService);

    // Update notice dismiss & manual check
    document.getElementById('update-dismiss-btn')?.addEventListener('click', () => {
      document.getElementById('update-notice')?.classList.remove('is-visible');
    });
    document.getElementById('check-update-btn')?.addEventListener('click', () => {
      void checkForAppUpdate({ manual: true });
    });

    // Connect workspace actions
    document.getElementById('copy-endpoint-btn')?.addEventListener('click', async () => {
      const btn = document.getElementById('copy-endpoint-btn');
      const label = btn?.querySelector('span');
      const val = btn?.dataset.copyValue || '';
      if (!val || btn?.disabled) return;
      try {
        await navigator.clipboard.writeText(val);
        btn.classList.add('is-copied');
        if (label) label.textContent = t('Copied ✓');
        setTimeout(() => {
          btn.classList.remove('is-copied');
          renderConnectWorkspace();
        }, 1400);
      } catch (err) {
        console.error('Copy failed:', err);
        showToast(t('Copy Failed'), 'error');
      }
    });

    document.getElementById('open-gemini-devmode-btn')?.addEventListener('click', () => {
      const targetUrl = state.client === 'gemini'
        ? 'https://gemini.google.com/customize/connectors'
        : 'https://chatgpt.com/#settings/Connectors';
      window.api.openExternal(targetUrl);
    });

    document.getElementById('rotate-endpoint-btn')?.addEventListener('click', async () => {
      const btn = document.getElementById('rotate-endpoint-btn');
      const label = btn?.querySelector('span');
      if (!btn || btn.disabled) return;
      btn.disabled = true;
      btn.classList.add('is-loading');
      if (label) label.textContent = t('Rotating...');
      try {
        const refreshed = await window.api.regenerateMcpPath(state.tunnelMode);
        if (refreshed && typeof refreshed === 'object') {
          window.currentMcpPath = refreshed.mcpPath || '/mcp';
          if (!savedSnapshot || state.tunnelMode === savedSnapshot.tunnelMode) {
            captureSnapshot(refreshed, refreshed);
          }
          renderConnectWorkspace();
        }
        showToast(t('Endpoint URL rotated'), 'success');
      } catch (err) {
        console.error('Failed to rotate endpoint URL:', err);
        showToast(`${t('Failed to rotate endpoint URL')}: ${err?.message || err}`, 'error');
      } finally {
        btn.disabled = false;
        btn.classList.remove('is-loading');
        if (label) label.textContent = t('Rotate URL');
      }
    });

    document.querySelectorAll('#client-segmented .segmented-tab').forEach(btn => {
      btn.addEventListener('click', () => {
        state.client = btn.dataset.client === 'chatgpt' ? 'chatgpt' : 'gemini';
        document.querySelectorAll('#client-segmented .segmented-tab').forEach(b => {
          const active = b === btn;
          b.classList.toggle('is-active', active);
          b.setAttribute('aria-selected', String(active));
        });
        updateSlider(document.getElementById('client-segmented'));
        renderConnectWorkspace();
      });
    });

    // Static OAuth client disclosure & controls
    const oauthDiscBtn = document.getElementById('oauth-client-disclosure-btn');
    const oauthDiscBody = document.getElementById('oauth-client-disclosure-body');
    oauthDiscBtn?.addEventListener('click', () => {
      const open = oauthDiscBody?.classList.toggle('is-open');
      oauthDiscBtn.setAttribute('aria-expanded', String(!!open));
    });

    function bindDisclosureToggle(btnId, bodyId, labelId, { onToggle, ignoreSelector } = {}) {
      const btn = document.getElementById(btnId);
      const body = document.getElementById(bodyId);
      const label = labelId ? document.getElementById(labelId) : null;
      if (!btn || !body) return;

      const toggle = e => {
        if (ignoreSelector && e?.target?.closest?.(ignoreSelector)) return;
        const next = body.classList.toggle('is-open');
        btn.setAttribute('aria-expanded', String(!!next));
        if (label) updateDisclosureToggleLabel(btn, label);
        if (typeof onToggle === 'function') onToggle(!!next);
      };

      btn.addEventListener('click', toggle);
      if (btn.tagName !== 'BUTTON') {
        btn.addEventListener('keydown', e => {
          if (e.key === 'Enter' || e.key === ' ') {
            if (ignoreSelector && e.target?.closest?.(ignoreSelector)) return;
            e.preventDefault();
            toggle(e);
          }
        });
      }
    }

    // Cloudflare Named Tunnel & Tailscale Funnel setup guide disclosures
    const cfGuideBody = document.getElementById('cf-named-guide-body');
    const tsGuideBody = document.getElementById('ts-funnel-guide-body');
    bindDisclosureToggle('cf-named-guide-btn', 'cf-named-guide-body', 'cf-named-guide-toggle-label', {
      onToggle: open => {
        if (open) renderCloudflareNamedGuide();
      }
    });
    bindDisclosureToggle('ts-funnel-guide-btn', 'ts-funnel-guide-body', 'ts-funnel-guide-toggle-label', {
      onToggle: open => {
        if (open) renderTailscaleFunnelGuide();
      }
    });
    document.getElementById('mcp-url')?.addEventListener('input', () => {
      if (cfGuideBody?.classList.contains('is-open')) renderCloudflareNamedGuide();
    });
    document.getElementById('listen-port')?.addEventListener('input', () => {
      if (cfGuideBody?.classList.contains('is-open')) renderCloudflareNamedGuide();
      if (tsGuideBody?.classList.contains('is-open')) renderTailscaleFunnelGuide();
    });
    document.getElementById('funnel-port-select')?.addEventListener('change', e => {
      updateTailscaleUrlForPort(e.target.value);
      if (tsGuideBody?.classList.contains('is-open')) renderTailscaleFunnelGuide();
      renderConnectWorkspace();
      updateDirtyState();
    });

    document.getElementById('oauth-client-id')?.addEventListener('input', () => {
      renderOAuthClientUI();
      renderConnectWorkspace();
      scheduleUpdateDirtyState();
    });

    document.getElementById('oauth-client-secret')?.addEventListener('input', e => {
      if (e.target.value.length > 0) state.pendingClearOauthSecret = false;
      renderOAuthClientUI();
      renderConnectWorkspace();
      scheduleUpdateDirtyState();
    });

    document.getElementById('copy-oauth-client-id-btn')?.addEventListener('click', async () => {
      const val = document.getElementById('oauth-client-id')?.value?.trim() || '';
      if (!val) return;
      const btn = document.getElementById('copy-oauth-client-id-btn');
      try {
        await navigator.clipboard.writeText(val);
        btn.textContent = t('Copied ✓');
        setTimeout(() => { btn.textContent = t('Copy'); }, 1200);
      } catch {
        showToast(t('Copy Failed'), 'error');
      }
    });

    document.getElementById('toggle-oauth-secret-btn')?.addEventListener('click', () => {
      const inp = document.getElementById('oauth-client-secret');
      const btn = document.getElementById('toggle-oauth-secret-btn');
      if (!inp || !btn) return;
      const isPass = inp.type === 'password';
      inp.type = isPass ? 'text' : 'password';
      btn.textContent = t(isPass ? 'Hide' : 'Show');
    });

    document.getElementById('clear-oauth-secret-btn')?.addEventListener('click', () => {
      const inp = document.getElementById('oauth-client-secret');
      if (inp) inp.value = '';
      state.pendingClearOauthSecret = !!savedSnapshot?.oauthClientSecretConfigured;
      renderOAuthClientUI();
      renderConnectWorkspace();
      updateDirtyState();
    });

    document.getElementById('refresh-tokens-btn')?.addEventListener('click', async () => {
      const btn = document.getElementById('refresh-tokens-btn');
      if (btn) btn.classList.add('is-loading');
      try {
        await refreshTokens();
      } finally {
        if (btn) btn.classList.remove('is-loading');
      }
    });

    // Capabilities & Codemode
    document.querySelectorAll('#codemode-segmented .segmented-tab').forEach(btn => {
      btn.addEventListener('click', () => {
        const previousDefault = currentMcpInstructionDefault(isSwitchChecked('pi-enabled-toggle'), state.codemode);
        const nextMode = btn.dataset.codemode === 'only' ? 'only' : 'hybrid';
        state.codemode = nextMode;
        document.querySelectorAll('#codemode-segmented .segmented-tab').forEach(b => {
          const active = b === btn;
          b.classList.toggle('is-active', active);
          b.setAttribute('aria-checked', String(active));
        });
        updateSlider(document.getElementById('codemode-segmented'));

        const instr = document.getElementById('mcp-instructions');
        const nextDefault = currentMcpInstructionDefault(isSwitchChecked('pi-enabled-toggle'), nextMode);
        if (instr && nextDefault && (instr.value === previousDefault || isBuiltInInstructionPreset(instr.value))) {
          instr.value = nextDefault;
        }

        renderSubMcpPills();
        renderCodemodeMeter();
        renderConnectWorkspace();
        updateDirtyState();
      });
    });

    document.getElementById('pi-enabled-toggle')?.addEventListener('click', async () => {
      const next = !isSwitchChecked('pi-enabled-toggle');
      const prevDefault = currentMcpInstructionDefault(!next, state.codemode);
      setSwitchChecked('pi-enabled-toggle', next);

      const instr = document.getElementById('mcp-instructions');
      const nextDefault = currentMcpInstructionDefault(next, state.codemode);
      if (instr && nextDefault && (instr.value === prevDefault || isBuiltInInstructionPreset(instr.value))) {
        instr.value = nextDefault;
      }

      syncCoreSupersededState();
      renderSubMcpPills();
      renderCodemodeMeter();
      renderConnectWorkspace();
      updateDirtyState();
      if (next && !piCapabilitiesLoaded) {
        await ensurePiCapabilitiesLoaded();
      }
    });


    document.getElementById('client-auto-approve-toggle')?.addEventListener('click', () => {
      const next = !isSwitchChecked('client-auto-approve-toggle');
      setSwitchChecked('client-auto-approve-toggle', next);
      updateDirtyState();
    });

    document.getElementById('default-capabilities-toggle')?.addEventListener('click', e => {
      e.stopPropagation();
      const next = !isSwitchChecked('default-capabilities-toggle');
      setSwitchChecked('default-capabilities-toggle', next);
      const panel = document.getElementById('default-tools-panel');
      if (panel) panel.style.display = next ? 'grid' : 'none';
      updateDefaultToolsSummary();
      renderCodemodeMeter();
      renderConnectWorkspace();
      updateDirtyState();
    });

    bindDisclosureToggle('pi-install-guide-btn', 'pi-install-guide-body', 'pi-install-guide-toggle-label', {
      onToggle: open => {
        if (open) renderPiInstallGuide();
      }
    });
    bindDisclosureToggle('core-tools-disclosure-btn', 'core-tools-disclosure-body', 'core-tools-toggle-label', {
      ignoreSelector: '#default-capabilities-toggle'
    });
    bindDisclosureToggle('pi-tools-disclosure-btn', 'pi-tools-disclosure-body', 'pi-tools-toggle-label');
    bindDisclosureToggle('local-sandbox-disclosure-btn', 'local-sandbox-disclosure-body', 'local-sandbox-toggle-label', {
      onToggle: open => {
        if (open) requestAnimationFrame(updateAllSliders);
      }
    });

    document.getElementById('pi-binary-path')?.addEventListener('input', scheduleUpdateDirtyState);

    const debouncedFilterPi = debounce(q => filterPiTools(q), 80);
    document.getElementById('pi-tools-search')?.addEventListener('input', e => debouncedFilterPi(e.target.value));
    document.getElementById('pi-tools-plugin-select')?.addEventListener('change', () => {
      filterPiTools(document.getElementById('pi-tools-search')?.value || '');
    });
    document.getElementById('pi-tools-reload-btn')?.addEventListener('click', () => {
      void ensurePiCapabilitiesLoaded({ forceReload: true });
    });
    document.getElementById('pi-tools-select-visible-btn')?.addEventListener('click', () => {
      const boxes = getVisiblePiToolCheckboxes();
      boxes.forEach(cb => { cb.checked = true; });
      updatePiToolsSummary();
      renderCodemodeMeter();
      renderConnectWorkspace();
      updateDirtyState();
    });
    document.getElementById('pi-tools-clear-visible-btn')?.addEventListener('click', () => {
      const boxes = getVisiblePiToolCheckboxes();
      boxes.forEach(cb => { cb.checked = false; });
      updatePiToolsSummary();
      renderCodemodeMeter();
      renderConnectWorkspace();
      updateDirtyState();
    });

    bindDisclosureToggle('instructions-disclosure-btn', 'instructions-disclosure-body', 'instructions-toggle-label');
    document.getElementById('mcp-instructions')?.addEventListener('input', scheduleUpdateDirtyState);
    document.getElementById('reset-mcp-instructions-btn')?.addEventListener('click', () => {
      const instr = document.getElementById('mcp-instructions');
      if (!instr) return;
      instr.value = currentMcpInstructionDefault();
      updateDirtyState();
      instr.focus();
    });

    // Tunnel & Sandbox
    wireCombobox('mcp-url', 'cf-hostname-arrow', 'cf-dropdown-menu');
    wireCombobox('cf-config-path', 'cf-config-arrow', 'cf-config-dropdown-menu');
    wireCombobox('openai-binary-path', 'openai-binary-arrow', 'openai-binary-dropdown-menu');
    wireCombobox('custom-ssl-cert-path', 'custom-ssl-cert-arrow', 'custom-ssl-cert-dropdown-menu');

    document.getElementById('tunnel-mode-select')?.addEventListener('change', async e => {
      const nextMode = e.target.value;
      await loadProviderFields(nextMode);
      updateDirtyState();
    });

    document.getElementById('listen-host')?.addEventListener('change', scheduleUpdateDirtyState);
    document.getElementById('listen-port')?.addEventListener('input', () => {
      renderBridgeState();
      scheduleUpdateDirtyState();
    });
    document.getElementById('cf-config-path')?.addEventListener('input', debounce(async () => {
      await reloadCfHostnames();
      updateDirtyState();
    }, 180));
    document.getElementById('cf-config-browse-btn')?.addEventListener('click', async () => {
      try {
        const res = await window.api.pickCfConfig();
        if (res?.path) {
          document.getElementById('cf-config-path').value = res.path;
          await reloadCfHostnames();
          updateDirtyState();
        }
      } catch (err) {
        console.error('Failed to pick Cloudflare config:', err);
      }
    });

    document.getElementById('mcp-url')?.addEventListener('input', () => {
      renderBridgeState();
      renderConnectWorkspace();
      scheduleUpdateDirtyState();
    });
    const debouncedRefreshTailscale = debounce(() => {
      if (state.tunnelMode === 'tailscale-funnel') {
        void refreshTailscaleStatus();
      }
    }, 300);
    document.getElementById('openai-binary-path')?.addEventListener('input', () => {
      scheduleUpdateDirtyState();
      debouncedRefreshTailscale();
    });
    document.getElementById('openai-tunnel-id')?.addEventListener('input', () => {
      renderConnectWorkspace();
      scheduleUpdateDirtyState();
    });
    document.getElementById('openai-api-key')?.addEventListener('input', scheduleUpdateDirtyState);
    document.getElementById('toggle-api-key-btn')?.addEventListener('click', () => {
      const inp = document.getElementById('openai-api-key');
      const btn = document.getElementById('toggle-api-key-btn');
      if (!inp || !btn) return;
      const isPass = inp.type === 'password';
      inp.type = isPass ? 'text' : 'password';
      btn.textContent = t(isPass ? 'Hide' : 'Show');
    });

    document.getElementById('custom-ssl-cert-browse-btn')?.addEventListener('click', async () => {
      try {
        const chosen = await window.api.pickCertFile();
        if (chosen) {
          document.getElementById('custom-ssl-cert-path').value = chosen;
          await validateCustomSslInputs();
          updateDirtyState();
        }
      } catch (err) {
        console.error('Failed to pick cert file:', err);
      }
    });
    document.getElementById('custom-ssl-key-browse-btn')?.addEventListener('click', async () => {
      try {
        const chosen = await window.api.pickKeyFile();
        if (chosen) {
          document.getElementById('custom-ssl-key-path').value = chosen;
          await validateCustomSslInputs();
          updateDirtyState();
        }
      } catch (err) {
        console.error('Failed to pick key file:', err);
      }
    });
    const debouncedSslValidate = debounce(() => { void validateCustomSslInputs(); }, 250);
    document.getElementById('custom-ssl-cert-path')?.addEventListener('input', () => {
      debouncedSslValidate();
      scheduleUpdateDirtyState();
    });
    document.getElementById('custom-ssl-key-path')?.addEventListener('input', () => {
      debouncedSslValidate();
      scheduleUpdateDirtyState();
    });

    document.getElementById('admin-pass')?.addEventListener('input', scheduleUpdateDirtyState);
    document.getElementById('toggle-pass-btn')?.addEventListener('click', () => {
      const inp = document.getElementById('admin-pass');
      const btn = document.getElementById('toggle-pass-btn');
      if (!inp || !btn) return;
      const isPass = inp.type === 'password';
      inp.type = isPass ? 'text' : 'password';
      btn.textContent = t(isPass ? 'Hide' : 'Show');
    });
    document.getElementById('token-validity-select')?.addEventListener('change', scheduleUpdateDirtyState);

    document.querySelectorAll('#shell-segmented .segmented-tab').forEach(btn => {
      btn.addEventListener('click', () => {
        updateShellStatus(btn.dataset.policy);
        updateDirtyState();
      });
    });
    ['fs-root', 'environment-path', 'shell-allow', 'shell-deny'].forEach(id => {
      document.getElementById(id)?.addEventListener('input', scheduleUpdateDirtyState);
    });

    document.getElementById('pick-fs-root-btn')?.addEventListener('click', async () => {
      try {
        const picked = await window.api?.pickFolder?.();
        if (picked) {
          const inp = document.getElementById('fs-root');
          if (inp) inp.value = picked;
          updateDirtyState();
        }
      } catch (err) {
        console.error('Failed to pick folder:', err);
      }
    });

    document.getElementById('add-mounted-folder-btn')?.addEventListener('click', async () => {
      try {
        const picked = await window.api?.pickFolder?.();
        if (!picked) return;
        const base = picked.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || 'folder';
        const alias = base.toLowerCase().replace(/[^a-z0-9_-]+/g, '');
        state.mountedFolders.push({ path: picked, alias, readOnly: false });
        renderMountedFolders();
        updateDirtyState();
      } catch (err) {
        console.error('Failed to add mounted folder:', err);
      }
    });

    document.getElementById('protect-sensitive-toggle')?.addEventListener('click', () => {
      const next = !isSwitchChecked('protect-sensitive-toggle');
      setSwitchChecked('protect-sensitive-toggle', next);
      state.protectSensitivePaths = next;
      updateDirtyState();
    });

    document.getElementById('lazy-mode-preset-btn')?.addEventListener('click', async () => {
      try {
        const next = await window.api?.setSecurityProfile?.('power');
        if (next) renderSafetyState(next);
        updateShellStatus('unrestricted');
        setSwitchChecked('protect-sensitive-toggle', false);
        state.protectSensitivePaths = false;
        showToast(t('Lazy Mode Active'), 'success');
      } catch (err) {
        showToast(String(err), 'error');
      }
    });

    // Diagnostics
    document.querySelectorAll('#log-stream-segmented .segmented-tab').forEach(btn => {
      btn.addEventListener('click', () => {
        state.diagStream = btn.dataset.stream;
        state.selectedLogId = '';
        state.inspectorOpen = false;
        document.querySelectorAll('#log-stream-segmented .segmented-tab').forEach(b => {
          const active = b === btn;
          b.classList.toggle('is-active', active);
          b.setAttribute('aria-selected', String(active));
        });
        updateSlider(document.getElementById('log-stream-segmented'));
        renderActiveLogStream();
      });
    });

    document.querySelectorAll('[data-diag-filter]').forEach(btn => {
      btn.addEventListener('click', () => {
        state.diagFilter = btn.dataset.diagFilter;
        renderActiveLogStream();
      });
    });

    const debouncedLogSearch = debounce(val => {
      currentLogSearchQuery = String(val || '').trim().toLowerCase();
      renderActiveLogStream();
    }, 150);
    document.getElementById('log-search-input')?.addEventListener('input', e => debouncedLogSearch(e.target.value));

    document.querySelectorAll('#inspector-tabs .segmented-tab').forEach(btn => {
      btn.addEventListener('click', () => {
        state.inspectorTab = btn.dataset.inspectorTab;
        renderInspector();
      });
    });

    document.getElementById('diag-inspector-close')?.addEventListener('click', () => {
      state.inspectorOpen = false;
      state.selectedLogId = '';
      getActiveStreamContainer()?.querySelectorAll('.stream-row.is-selected').forEach(r => r.classList.remove('is-selected'));
      renderInspector();
    });

    // Resizable Diagnostics inspector handle
    (() => {
      const split = document.getElementById('diag-split');
      const resizer = document.getElementById('diag-resizer');
      const inspector = document.getElementById('diag-inspector');
      if (!split || !resizer || !inspector) return;

      const STORAGE_KEY = 'aura_diag_inspector_pct';
      const savedPct = Number(localStorage.getItem(STORAGE_KEY));
      if (Number.isFinite(savedPct) && savedPct >= 20 && savedPct <= 78) {
        inspector.style.flex = `0 0 ${savedPct}%`;
      }

      let dragging = false;
      let lastPct = savedPct || 44;

      const onPointerMove = e => {
        if (!dragging) return;
        const rect = split.getBoundingClientRect();
        if (rect.height <= 0) return;
        const rawHeight = rect.bottom - e.clientY;
        const minPx = 120;
        const maxPx = Math.max(minPx, rect.height * 0.78);
        const clamped = Math.min(maxPx, Math.max(minPx, rawHeight));
        lastPct = Math.round((clamped / rect.height) * 1000) / 10;
        inspector.style.flex = `0 0 ${lastPct}%`;
      };

      const stopDragging = () => {
        if (!dragging) return;
        dragging = false;
        resizer.classList.remove('is-dragging');
        document.body.style.cursor = '';
        try { localStorage.setItem(STORAGE_KEY, String(lastPct)); } catch {}
        window.removeEventListener('pointermove', onPointerMove);
        window.removeEventListener('pointerup', stopDragging);
        window.removeEventListener('pointercancel', stopDragging);
      };

      resizer.addEventListener('pointerdown', e => {
        e.preventDefault();
        dragging = true;
        resizer.classList.add('is-dragging');
        document.body.style.cursor = 'row-resize';
        window.addEventListener('pointermove', onPointerMove);
        window.addEventListener('pointerup', stopDragging);
        window.addEventListener('pointercancel', stopDragging);
      });

      resizer.addEventListener('dblclick', () => {
        lastPct = 44;
        inspector.style.flex = '0 0 44%';
        try { localStorage.removeItem(STORAGE_KEY); } catch {}
      });
    })();

    document.getElementById('inspector-copy-btn')?.addEventListener('click', async () => {
      const btn = document.getElementById('inspector-copy-btn');
      const pre = document.getElementById('inspector-pre');
      const text = pre?.dataset?.copyText || pre?.textContent || '';
      try {
        await navigator.clipboard.writeText(text);
        btn.textContent = t('Copied ✓');
        setTimeout(() => { btn.textContent = t('Copy'); }, 1200);
      } catch {
        showToast(t('Copy Failed'), 'error');
      }
    });

    document.getElementById('export-safe-log-btn')?.addEventListener('click', exportSafeLog);
    document.getElementById('clear-all-logs-btn')?.addEventListener('click', clearAllLogs);

    // Preferences (instant save with try/catch)
    document.getElementById('auto-connect-toggle')?.addEventListener('click', async () => {
      const next = !isSwitchChecked('auto-connect-toggle');
      setSwitchChecked('auto-connect-toggle', next);
      try {
        await window.api.saveConfig({ autoConnect: next });
      } catch (err) {
        setSwitchChecked('auto-connect-toggle', !next);
        showToast(`${t('Failed to save settings')}: ${err?.message || err}`, 'error');
      }
    });

    document.getElementById('debug-mode-toggle')?.addEventListener('click', async () => {
      const next = !isSwitchChecked('debug-mode-toggle');
      setSwitchChecked('debug-mode-toggle', next);
      try {
        await window.api.saveConfig({ debugMode: next });
        showToast(t(next ? 'Debug mode enabled (verbose logging)' : 'Debug mode disabled'), 'info');
      } catch (err) {
        setSwitchChecked('debug-mode-toggle', !next);
        showToast(`${t('Failed to save settings')}: ${err?.message || err}`, 'error');
      }
    });

    const handleThemeChange = async theme => {
      const prev = state.theme;
      applyTheme(theme);
      try {
        await window.api.saveConfig({ appearance: state.theme });
      } catch (err) {
        applyTheme(prev);
        showToast(`${t('Failed to save settings')}: ${err?.message || err}`, 'error');
      }
    };
    document.querySelectorAll('[data-theme-btn]').forEach(btn => {
      btn.addEventListener('click', () => void handleThemeChange(btn.dataset.themeBtn));
    });
    document.getElementById('pref-appearance-select')?.addEventListener('change', e => {
      void handleThemeChange(e.target.value);
    });

    const handleLanguageChange = async lang => {
      const prev = state.lang;
      applyLanguage(lang);
      try {
        await window.api.saveConfig({ language: state.lang });
        updateDirtyState();
      } catch (err) {
        applyLanguage(prev);
        showToast(`${t('Failed to save settings')}: ${err?.message || err}`, 'error');
      }
    };
    document.querySelectorAll('[data-lang-btn]').forEach(btn => {
      btn.addEventListener('click', () => void handleLanguageChange(btn.dataset.langBtn));
    });
    document.getElementById('pref-language-select')?.addEventListener('change', e => {
      void handleLanguageChange(e.target.value);
    });

    // Floating Save & Discard Bar
    document.getElementById('kill-switch-toggle')?.addEventListener('click', async () => {
      const next = !state.killSwitch;
      try {
        const snapshot = await window.api.setKillSwitch(next);
        renderSafetyState(snapshot);
      } catch (err) {
        showToast(String(err?.message || err), 'error');
      }
    });

    document.querySelectorAll('#safety-profile-segmented .segmented-tab').forEach(btn => {
      btn.addEventListener('click', async () => {
        const profile = btn.dataset.safetyProfile || 'standard';
        try {
          const snapshot = await window.api.setSecurityProfile(profile);
          renderSafetyState(snapshot);
        } catch (err) {
          showToast(String(err?.message || err), 'error');
        }
      });
    });

    document.getElementById('generate-pairing-code-btn')?.addEventListener('click', async () => {
      try {
        const result = await window.api.generatePairingCode();
        if (result?.code) {
          activePairingCode = String(result.code);
          activePairingExpiresAt = Number(result.expiresAt) || (Date.now() + 120000);
          updatePairingCodeDisplay();
          if (pairingCodeTimer) clearInterval(pairingCodeTimer);
          pairingCodeTimer = setInterval(updatePairingCodeDisplay, 1000);
        }
      } catch (err) {
        showToast(String(err?.message || err), 'error');
      }
    });

    document.getElementById('copy-pairing-code-btn')?.addEventListener('click', async () => {
      if (!activePairingCode) return;
      try {
        await navigator.clipboard.writeText(activePairingCode);
        showToast(t('Pairing code copied'), 'success');
      } catch (err) {
        showToast(String(err?.message || err), 'error');
      }
    });

    document.getElementById('discard-changes-btn')?.addEventListener('click', () => {
      void applySavedSnapshotToUI();
    });
    document.getElementById('apply-changes-btn')?.addEventListener('click', () => {
      void saveDirtyChanges();
    });

    // Global click to close combobox menus
    document.addEventListener('click', event => {
      if (!event.target?.closest?.('.input-combobox')) {
        closeDropdowns();
      }
    });

    window.addEventListener('resize', updateAllSliders);
  }

  document.addEventListener('DOMContentLoaded', async () => {
    applyPlatformClass(state.platform);
    bindStaticEvents();

    try {
      const tauriInvoke = window.__TAURI__?.core?.invoke || window.__TAURI_INTERNALS__?.invoke;
      if (typeof tauriInvoke === 'function') {
        const osName = await tauriInvoke('get_platform');
        if (osName && osName !== state.platform) {
          applyPlatformClass(osName);
          updateDynamicPlaceholders();
          if (document.getElementById('pi-install-guide-body')?.classList.contains('is-open')) {
            renderPiInstallGuide();
          }
          if (document.getElementById('cf-named-guide-body')?.classList.contains('is-open')) {
            renderCloudflareNamedGuide();
          }
          if (document.getElementById('ts-funnel-guide-body')?.classList.contains('is-open')) {
            renderTailscaleFunnelGuide();
          }
        }
      }
    } catch (_) {}

    try {
      state.appVersion = (await window.api.getAppVersion()) || '1.2.0';
    } catch (_) {}
    renderVersionReadouts();

    try {
      state.running = !!(await window.api.getServiceState());
    } catch (err) {
      console.error('Failed to get initial service state:', err);
      state.running = false;
    }

    let config = {};
    try {
      config = await window.api.getConfig();
    } catch (err) {
      console.error('Failed to load initial config:', err);
      showToast(`${t('Failed to save settings')}: ${err?.message || err}`, 'error');
    }

    applyTheme(config.appearance || config.theme || 'light');
    state.lang = config.language === 'zh-CN' ? 'zh-CN' : 'en';

    mcpInstructionDefaults = {
      basic: typeof config.mcpInstructionDefaults?.basic === 'string' ? config.mcpInstructionDefaults.basic : '',
      pi: typeof config.mcpInstructionDefaults?.pi === 'string' ? config.mcpInstructionDefaults.pi : '',
      codemodeOnly: config.mcpInstructionDefaults?.codemodeOnly || config.mcpInstructionDefaults?.only || '',
      codemodeHybrid: config.mcpInstructionDefaults?.codemodeHybrid || config.mcpInstructionDefaults?.hybrid || ''
    };

    defaultCapabilityTools = Array.isArray(config.defaultCapabilitiesCatalog) && config.defaultCapabilitiesCatalog.length
      ? config.defaultCapabilitiesCatalog
      : DEFAULT_CAPABILITY_CATALOG_FALLBACK;

    const currentMode = config.tunnelMode || 'cloudflare-named';
    state.tunnelMode = currentMode;
    state.codemode = config.piCodemodeMode === 'only' ? 'only' : 'hybrid';
    state.shellPolicy = config.shellPolicy || 'unrestricted';

    setSwitchChecked('auto-connect-toggle', config.autoConnect !== false);
    setSwitchChecked('debug-mode-toggle', !!config.debugMode);

    // Ensure tokenValidity select can represent any saved backend value
    const tvSelect = document.getElementById('token-validity-select');
    const tvVal = config.tokenValidity || '24h';
    if (tvSelect && !Array.from(tvSelect.options).some(o => o.value === tvVal)) {
      const customOpt = document.createElement('option');
      customOpt.value = tvVal;
      customOpt.textContent = tvVal;
      tvSelect.appendChild(customOpt);
    }

    captureSnapshot(config, config);

    // Auto-expand static OAuth section if already configured
    if (savedSnapshot.oauthClientId || savedSnapshot.oauthClientSecretConfigured) {
      document.getElementById('oauth-client-disclosure-body')?.classList.add('is-open');
      document.getElementById('oauth-client-disclosure-btn')?.setAttribute('aria-expanded', 'true');
    }

    await applySavedSnapshotToUI();
    state.domReady = true;
    applyLanguage(state.lang);
    setWorkspace('connect');

    if (savedSnapshot.piEnabled) {
      void ensurePiCapabilitiesLoaded();
    } else {
      renderPiPlaceholder();
    }

    await Promise.all([refreshTokens(), loadInitialLogs()]);
    if (typeof window.api.getSafetyState === 'function') {
      try {
        renderSafetyState(await window.api.getSafetyState());
      } catch (_) {}
    }
    void checkForAppUpdate({ manual: false });

    setTimeout(() => document.body.classList.remove('animate-in'), 420);
  });
})();
