use serde_json::{json, Map, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const PROVIDERS: [&str; 4] = ["cloudflare-named", "cloudflare-quick", "openai", "custom"];
const DEFAULT_PROVIDER: &str = "cloudflare-named";

fn create_mcp_path() -> String {
    format!(
        "/{}/mcp",
        format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
    )
}

fn provider_defaults(mode: &str) -> Value {
    json!({
        "mcpUrl": if mode == "openai" { "OpenAI Secure Tunnel (Auth: None)" } else { "https://mcp.yourdomain.com" },
        "mcpPath": create_mcp_path(),
        "cfConfigPath": "",
        "listenHost": "127.0.0.1",
        "listenPort": 3000,
        "tunnelId": "",
        "tunnelApiKey": "",
        "binaryPath": "",
        "sslCertPath": "",
        "sslKeyPath": ""
    })
}

fn instruction_defaults() -> Value {
    let en_basic = [
        "You are connected to the Aura local MCP server. This provides you with capabilities to interact with the local filesystem, execute shell commands, and access local Skills.",
        "Please follow these principles:",
        "1. Prefer dedicated tools: Always use specific tools like read_file or write_file when available, rather than simulating them via execute_shell (e.g. using cat or echo).",
        "2. Respect security boundaries: Strictly follow the configured Filesystem Root and Shell Policy. If an operation is blocked or rejected, state the reason truthfully and never fabricate success.",
        "3. Leverage Skills: If a task matches a specific domain and list_skills/read_skill are enabled, use them to read the SKILL.md and understand the required workflow constraints.",
        "4. Transparent feedback: If a tool or command fails, carefully read the stderr or error message, and either attempt to fix the root cause or ask for clarification. Do not blindly retry failing commands."
    ].join("\n");
    let en_pi = [
        "You are connected to the Aura-Pi local MCP hybrid capability engine. Aura exposes only the Pi tools that are currently active; tools selected in Aura Settings form the allowed capability catalog.",
        "Please strictly adhere to the following execution rules:",
        "1. Dynamic capability activation: If a required Pi tool is missing from the current tool list, call request_capabilities with its exact name from the allowed-tool catalog in that tool's description. Do not guess names or request wildcards.",
        "2. ChatGPT compatibility: request_capabilities returns the original input schema for newly enabled and already-active Pi tools. If an activated tool does not appear as a direct Tool Schema, use that embedded schema with execute_pi_tool. describe_pi_tool remains an optional read-only helper for clients that support it. Never use this compatibility path for an inactive or unlisted tool.",
        "3. Monotonic session state: Successfully requested Pi tools are added to the current active set and remain active for the lifetime of the current Pi session. Do not re-request a tool that is already available.",
        "4. Skills on demand: request_capabilities can also load selected Skills into the current context. Use list_skills/read_skill when you need to inspect Skill documentation directly.",
        "5. Semantic search first: For code exploration, prioritize semantic and AST-level tools (e.g., symbol_search, ast_grep_search, module_report) over fragile plain-text searches.",
        "6. No inception / agent nesting: Aura only bridges local tool execution and will not invoke external Pi models or initiate secondary session.prompt() loops for you. You must drive the reasoning yourself.",
        "7. Precise editing: When modifying code, use the `edit` or AST refactoring tools for targeted replacements to avoid overwriting entire large files. Use lsp_diagnostics to catch errors before building."
    ].join("\n");
    let en_codemode = [
        "You are connected to the Aura local MCP engine (Codemode). Aura surfaces the `codemode` tool so you can compose and execute multiple local Pi tools and Skills in a single JavaScript/TypeScript call, plus any active direct tools.",
        "Please strictly adhere to the following execution rules:",
        "1. Prefer `codemode` for multi-step work: Chain searches, file inspections, diagnostics, and edits inside a single `codemode` snippet instead of making sequential round-trips, keeping intermediate outputs concise.",
        "2. Respect security boundaries: Every tool called directly or from `codemode` enforces Aura's Filesystem Root and Shell Policy. Never fabricate outputs or bypass blocked operations.",
        "3. Hybrid direct capabilities: In `hybrid` mode, you may also use direct tools or `request_capabilities` when a direct MCP tool schema is preferred, and `list_skills`/`read_skill` to inspect Skill documentation.",
        "4. Semantic search first: Prioritize semantic and AST-level tools (e.g., symbol_search, ast_grep_search, module_report) over fragile plain-text searches when available.",
        "5. No inception / agent nesting: Aura only bridges local tool execution and will not invoke external Pi models or secondary session loops for you. Drive all reasoning yourself.",
        "6. Precise editing: Prefer targeted `edit` or AST refactoring tools over overwriting entire files, and verify with `lsp_diagnostics` before building.",
        "7. Connected Pi MCP & GUI automation: Connected Pi MCP tools (`mcp__<server>__<tool>`) are directly callable inside `codemode` (inspect via `describeNamespace('<server>')` or `searchTools('', { namespace: '<server>' })`). For `cua-driver`, keep loops/branches in top-level `codemode` JS and batch UI actions via `mcp__cua_driver__run_steps` (avoid nested `run_script`), and pass screenshot blocks to `image(block)` instead of returning raw base64."
    ].join("\n");
    let en_codemode_only = [
        "You are connected to the Aura local MCP engine (Codemode-Only mode). Aura exposes a unified `codemode` tool entry point bridging all allowed Core and Pi tools via `tools.*()` inside a QuickJS sandbox.",
        "Please strictly adhere to the following execution rules:",
        "1. Compose multi-step workflows in `codemode`: Chain searches, reads, diagnostics, and edits inside a single `codemode` JavaScript/TypeScript snippet and return concise summaries.",
        "2. Respect security boundaries: Every `tools.*()` call enforces Aura's Filesystem Root and Shell Policy. Report blocked or failed operations truthfully and never fabricate outputs.",
        "3. Semantic search first: Prioritize semantic and AST-level tools (e.g., symbol_search, ast_grep_search, module_report) inside `codemode` when available.",
        "4. No inception / agent nesting: Aura only bridges local tool execution and will not invoke external Pi models or secondary session loops for you. Drive all reasoning yourself.",
        "5. Precise editing: Prefer targeted `edit` or AST refactoring tools over overwriting entire files, and verify with `lsp_diagnostics` before building.",
        "6. Connected Pi MCP & GUI automation: Connected Pi MCP tools (`mcp__<server>__<tool>`) are directly callable inside `codemode` (inspect via `describeNamespace('<server>')` or `searchTools('', { namespace: '<server>' })`). For `cua-driver`, keep loops/branches in top-level `codemode` JS and batch UI actions via `mcp__cua_driver__run_steps` (avoid nested `run_script`), and pass screenshot blocks to `image(block)` instead of returning raw base64."
    ].join("\n");
    let zh_basic = [
        "你已连接 Aura 本地 MCP 服务器。这为你提供了直接操作本地宿主机文件系统、执行 Shell 命令、以及访问本地技能字典（Skills）的能力。",
        "在与我交互时，请遵循以下原则：",
        "1. 优先使用专用工具：如果存在针对性的操作工具（如 read_file, write_file 等），请直接使用，不要尝试通过 execute_shell 使用诸如 cat/echo/sed 来绕过。",
        "2. 遵守安全边界：严格遵守已配置的 Filesystem Root 与 Shell Policy 限制。当操作越界被拒绝时，请如实告知我原因，绝不伪造执行结果。",
        "3. 善用技能系统：当我的诉求与某项业务或开发流强相关时，如果有 list_skills/read_skill 能力，你可以先调用它们以加载相关的上下文与执行规范 (SKILL.md)。",
        "4. 透明反馈：如果遇到命令执行失败或文件不存在，请仔细阅读返回的 stderr 或错误信息，并根据错误提示尝试修正或向我确认，不要盲目重试相同的错误操作。"
    ].join("\n");
    let zh_pi = [
        "你已接入 Aura-Pi 本地 MCP 混合能力引擎。Aura 只向当前上下文暴露已经激活的 Pi 工具；Aura 设置中勾选的 Pi Tools 构成允许申请的能力目录。",
        "请严格遵守以下执行规范：",
        "1. 动态申请能力：如果任务需要的 Pi 工具没有出现在当前工具列表中，请根据 request_capabilities 描述里的允许工具目录，使用准确工具名申请。不要猜测工具名，也不要使用通配符。",
        "2. ChatGPT 兼容路径：request_capabilities 会为新激活及已激活的 Pi 工具返回原始输入 Schema。若 direct Tool Schema 仍未出现，请使用该内嵌 Schema 构造 execute_pi_tool 参数；describe_pi_tool 仅作为支持它的客户端可选只读辅助。不得通过兼容路径执行未激活或未勾选的工具。",
        "3. 会话内只增不减：成功申请的 Pi 工具会加入当前 active 集，并在当前 Pi 会话生命周期内持续可用。已经可用的工具不要重复申请。",
        "4. Skill 按需加载：request_capabilities 也可以把指定 Skill 加载进当前上下文；如需直接查看 Skill 文档，可使用 list_skills / read_skill。",
        "5. 语义搜索优先：进行代码搜索时，优先使用语义和 AST 级工具（如 symbol_search, ast_grep_search, module_report 等）来替代脆弱的纯文本搜索。",
        "6. 禁止循环套娃：Aura 仅负责本地工具执行桥接，不会替你调用外部 Pi 模型或发起次级 session.prompt() 会话。你必须自己完成思考并决策。",
        "7. 精准编辑：修改代码时优先使用 edit 或 AST 重构工具进行局部精准替换，避免覆写整个大文件；构建前优先使用 lsp_diagnostics 检查错误。"
    ].join("\n");
    let zh_codemode = [
        "你已接入 Aura 本地 MCP 引擎（Codemode 模式）。Aura 暴露了 `codemode` 工具，支持在单次 JavaScript/TypeScript 调用中编排执行多个本地 Pi 工具与 Skills，并保留已激活的直连工具。",
        "请严格遵守以下执行规范：",
        "1. 多步任务优先使用 `codemode`：将搜索、读取、诊断与编辑等步骤组合在单次 `codemode` 脚本中执行，避免多次来回调用与上下文膨胀，并精简返回结果。",
        "2. 遵守安全边界：无论直接调用还是通过 `codemode` 调用底层工具，均严格受限于 Aura 的 Filesystem Root 与 Shell Policy；被拦截或失败时请如实反馈，绝不伪造结果。",
        "3. 混合直连能力：在 `hybrid` 模式下，如需要直连工具 Schema，仍可通过 `request_capabilities` 激活对应工具；如需查看 Skill 文档，可使用 `list_skills` / `read_skill`。",
        "4. 语义搜索优先：可用时优先使用语义与 AST 级工具（如 symbol_search, ast_grep_search, module_report），替代脆弱的纯文本搜索。",
        "5. 禁止循环套娃：Aura 仅负责本地工具执行桥接，不会替你调用外部 Pi 模型或发起次级会话循环。请由你独立完成推理与决策。",
        "6. 精准编辑：修改代码时优先使用局部精准编辑或 AST 重构工具，避免整文件覆写；构建前优先使用 `lsp_diagnostics` 检查错误。",
        "7. 已连接 Pi MCP 与桌面自动化：已接入的 Pi MCP 工具（`mcp__<server>__<tool>`）可在 `codemode` 内直接调用（按需通过 `describeNamespace('<server>')` 或 `searchTools('', { namespace: '<server>' })` 查看）。调用 `cua-driver` 时，请在顶层 `codemode` 脚本内编写分支与循环，优先用 `mcp__cua_driver__run_steps` 批量执行动作（避免套娃 `run_script`），截图请调用 `image(block)` 回传而非直接返回原始 Base64。"
    ].join("\n");
    let zh_codemode_only = [
        "你已接入 Aura 本地 MCP 引擎（仅 Codemode 极简模式）。Aura 仅暴露统一的 `codemode` 入口，并在 QuickJS 沙箱内通过 `tools.*()` 桥接全部已授权的核心与 Pi 工具。",
        "请严格遵守以下执行规范：",
        "1. 在 `codemode` 中编排多步任务：在单次 JavaScript/TypeScript 脚本内串联搜索、读取、诊断与编辑操作，并精简返回摘要。",
        "2. 遵守安全边界：沙箱内每一次 `tools.*()` 调用均严格受限于 Aura 的 Filesystem Root 与 Shell Policy；被拦截或失败时请如实反馈，绝不伪造结果。",
        "3. 语义搜索优先：可用时在 `codemode` 内优先调用语义与 AST 级工具（如 symbol_search, ast_grep_search, module_report）。",
        "4. 禁止循环套娃：Aura 仅负责本地工具执行桥接，不会替你调用外部 Pi 模型或发起次级会话循环。请由你独立完成推理与决策。",
        "5. 精准编辑：修改代码时优先使用局部精准编辑或 AST 重构工具，避免整文件覆写；构建前优先使用 `lsp_diagnostics` 检查错误。",
        "6. 已连接 Pi MCP 与桌面自动化：已接入的 Pi MCP 工具（`mcp__<server>__<tool>`）可在 `codemode` 内直接调用（按需通过 `describeNamespace('<server>')` 或 `searchTools('', { namespace: '<server>' })` 查看）。调用 `cua-driver` 时，请在顶层 `codemode` 脚本内编写分支与循环，优先用 `mcp__cua_driver__run_steps` 批量执行动作（避免套娃 `run_script`），截图请调用 `image(block)` 回传而非直接返回原始 Base64。"
    ].join("\n");
    json!({
        "en": {
            "basic": en_basic,
            "pi": en_pi,
            "codemode": en_codemode,
            "codemodeHybrid": en_codemode,
            "codemodeOnly": en_codemode_only
        },
        "zh-CN": {
            "basic": zh_basic,
            "pi": zh_pi,
            "codemode": zh_codemode,
            "codemodeHybrid": zh_codemode,
            "codemodeOnly": zh_codemode_only
        }
    })
}

fn preset_key_for_config(config: &Value) -> &'static str {
    let pi_enabled = config
        .get("piEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !pi_enabled {
        return "basic";
    }
    match normalize_codemode_mode(config.get("piCodemodeMode")).as_str() {
        "only" => "codemodeOnly",
        "hybrid" => "codemodeHybrid",
        _ => "pi",
    }
}

fn is_known_builtin_instruction(text: &str, defaults: &Value) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    for lang in ["en", "zh-CN"] {
        for key in ["basic", "pi", "codemode", "codemodeHybrid", "codemodeOnly"] {
            if let Some(preset) = defaults
                .get(lang)
                .and_then(|v| v.get(key))
                .and_then(Value::as_str)
            {
                if trimmed == preset.trim() {
                    return true;
                }
                if let Some((without_last, _)) = preset.trim().rsplit_once('\n') {
                    if (key == "codemode" || key == "codemodeHybrid" || key == "codemodeOnly")
                        && trimmed == without_last.trim()
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn migrate_legacy_pi_instructions(config: &mut Value) {
    let Some(current) = config
        .get("mcpInstructions")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
    else {
        return;
    };
    let legacy_en = current.contains(
        "All Pi Tools selected in Aura Settings have their schemas directly available in this context.",
    ) && current.contains(
        "request_capabilities is reserved only for activating special underlying skill sets on demand.",
    );
    let legacy_zh = current
        .contains("所有在 Aura 设置中勾选的 Pi Tools，其 Schema 已在当前上下文中直接可用。")
        && current.contains("request_capabilities 工具仅保留用于按需激活特殊的底层技能组合。");

    let defaults = instruction_defaults();
    let is_builtin = is_known_builtin_instruction(&current, &defaults);
    if !legacy_en && !legacy_zh && !is_builtin {
        return;
    }

    let language = config
        .get("language")
        .and_then(Value::as_str)
        .unwrap_or(if legacy_zh { "zh-CN" } else { "en" });
    let target_key = preset_key_for_config(config);
    let replacement = defaults
        .get(language)
        .and_then(|value| value.get(target_key))
        .and_then(Value::as_str)
        .or_else(|| {
            defaults
                .pointer(&format!("/en/{target_key}"))
                .and_then(Value::as_str)
        })
        .unwrap_or_default()
        .to_string();
    if !replacement.is_empty() && current != replacement {
        if let Some(root) = config.as_object_mut() {
            root.insert("mcpInstructions".into(), Value::String(replacement));
        }
    }
}

fn normalize_codemode_mode(value: Option<&Value>) -> String {
    match value.and_then(Value::as_str).map(str::trim) {
        Some("off") => "off".into(),
        Some("only") => "only".into(),
        _ => "hybrid".into(),
    }
}

pub fn default_config() -> Value {
    let defaults = instruction_defaults();
    let mut providers = Map::new();
    for mode in PROVIDERS {
        providers.insert(mode.to_string(), provider_defaults(mode));
    }
    json!({
        "tunnelMode": DEFAULT_PROVIDER,
        "autoConnect": true,
        "debugMode": false,
        "language": "en",
        "appearance": "light",
        "mcpInstructions": defaults["en"]["basic"],
        "defaultCapabilitiesEnabled": true,
        "defaultTools": ["read_file", "write_file", "execute_shell", "list_skills", "read_skill"],
        "piEnabled": false,
        "piBinaryPath": "",
        "piTools": [],
        "piAllowModelTools": false,
        "clientAutoApprove": true,
        "piCodemodeMode": "hybrid",
        "fsRoot": "~/",
        "environmentPath": "",
        "shellPolicy": "unrestricted",
        "shellAllowlist": [],
        "shellDenylist": [],
        "tokenValidity": "24h",
        "oauthClientId": "",
        "providerConfigs": Value::Object(providers)
    })
}

pub fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")))
        .join("Aura")
        .join("aura-config.json")
}

fn merge_missing(target: &mut Value, defaults: &Value) {
    let (Some(target), Some(defaults)) = (target.as_object_mut(), defaults.as_object()) else {
        return;
    };
    for (key, default_value) in defaults {
        match target.get_mut(key) {
            Some(current) if current.is_object() && default_value.is_object() => {
                merge_missing(current, default_value)
            }
            Some(_) => {}
            None => {
                target.insert(key.clone(), default_value.clone());
            }
        }
    }
}

fn load_from(path: &Path) -> Value {
    let defaults = default_config();
    let existed = path.exists();
    let parsed = if existed {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .filter(Value::is_object)
    } else {
        None
    };

    let mut reset_from_corrupt = false;
    let mut config = match parsed {
        Some(value) => value,
        None => {
            if existed {
                let backup_path = PathBuf::from(format!("{}.bak", path.display()));
                let _ = fs::copy(path, backup_path);
                reset_from_corrupt = true;
            }
            defaults.clone()
        }
    };
    let before = config.clone();
    merge_missing(&mut config, &defaults);
    if let Some(root) = config.as_object_mut() {
        let normalized_mode = normalize_codemode_mode(root.get("piCodemodeMode"));
        if root.get("piCodemodeMode").and_then(Value::as_str) != Some(normalized_mode.as_str()) {
            root.insert("piCodemodeMode".into(), Value::String(normalized_mode));
        }
    }
    migrate_legacy_pi_instructions(&mut config);
    if !existed || reset_from_corrupt || config != before {
        let _ = write_to(path, &config);
    }
    config
}

pub fn load() -> Value {
    load_from(&config_path())
}

fn write_to(path: &Path, config: &Value) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(config).map_err(io::Error::other)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("aura-config.json");
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp.{}", Uuid::new_v4().simple()));
    if let Err(error) = fs::write(&tmp_path, &bytes) {
        let _ = fs::remove_file(&tmp_path);
        return Err(error);
    }
    match fs::rename(&tmp_path, path) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            #[cfg(target_os = "windows")]
            {
                if path.exists() {
                    let _ = fs::remove_file(path);
                    if fs::rename(&tmp_path, path).is_ok() {
                        return Ok(());
                    }
                }
                let fallback = fs::write(path, &bytes);
                let _ = fs::remove_file(&tmp_path);
                fallback.map_err(|_| rename_err)
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = fs::remove_file(&tmp_path);
                Err(rename_err)
            }
        }
    }
}

pub fn write(config: &Value) -> io::Result<()> {
    write_to(&config_path(), config)
}

fn provider_mode(config: &Value, requested: Option<&str>) -> String {
    let candidate = requested
        .or_else(|| config.get("tunnelMode").and_then(Value::as_str))
        .unwrap_or(DEFAULT_PROVIDER);
    if PROVIDERS.contains(&candidate) {
        candidate.to_string()
    } else {
        DEFAULT_PROVIDER.to_string()
    }
}

pub fn effective(config: &Value, requested: Option<&str>) -> Value {
    let mode = provider_mode(config, requested);
    let mut result = config.clone();
    if let Some(object) = result.as_object_mut() {
        object.insert("tunnelMode".into(), Value::String(mode.clone()));
        if let Some(provider) = config
            .pointer(&format!("/providerConfigs/{mode}"))
            .and_then(Value::as_object)
        {
            for (key, value) in provider {
                object.insert(key.clone(), value.clone());
            }
        }
        object.insert("mcpInstructionDefaults".into(), {
            let language = config
                .get("language")
                .and_then(Value::as_str)
                .unwrap_or("en");
            instruction_defaults()
                .get(language)
                .cloned()
                .unwrap_or_else(|| instruction_defaults()["en"].clone())
        });
        object.insert("defaultCapabilitiesCatalog".into(), json!([
            {"name":"read_file","description":"Read a UTF-8 file inside Aura Filesystem Root."},
            {"name":"write_file","description":"Create or overwrite a UTF-8 file inside Aura Filesystem Root."},
            {"name":"execute_shell","description":"Execute a shell command under Aura Shell Policy."},
            {"name":"list_skills","description":"List reusable Skills available to Aura."},
            {"name":"read_skill","description":"Read SKILL.md or another file inside a selected Skill."}
        ]));
    }
    result
}

pub fn update(mut config: Value, payload: &Value) -> Value {
    let requested_mode = payload.get("tunnelMode").and_then(Value::as_str);
    let mode = provider_mode(&config, requested_mode);

    const GLOBAL_KEYS: &[&str] = &[
        "tunnelMode",
        "autoConnect",
        "debugMode",
        "language",
        "appearance",
        "mcpInstructions",
        "defaultCapabilitiesEnabled",
        "defaultTools",
        "piEnabled",
        "piBinaryPath",
        "piTools",
        "piAllowModelTools",
        "clientAutoApprove",
        "piCodemodeMode",
        "fsRoot",
        "environmentPath",
        "shellPolicy",
        "tokenValidity",
        "oauthClientId",
    ];
    const PROVIDER_KEYS: &[&str] = &[
        "mcpUrl",
        "mcpPath",
        "cfConfigPath",
        "listenHost",
        "listenPort",
        "tunnelId",
        "tunnelApiKey",
        "binaryPath",
        "sslCertPath",
    ];

    if let (Some(root), Some(changes)) = (config.as_object_mut(), payload.as_object()) {
        for key in GLOBAL_KEYS {
            if let Some(value) = changes.get(*key) {
                if *key == "piCodemodeMode" {
                    root.insert(
                        (*key).to_string(),
                        Value::String(normalize_codemode_mode(Some(value))),
                    );
                } else {
                    root.insert((*key).to_string(), value.clone());
                }
            }
        }
        for key in ["shellAllowlist", "shellDenylist"] {
            if let Some(value) = changes.get(key) {
                root.insert(key.to_string(), value.clone());
            }
        }
        if let Some(providers) = root
            .get_mut("providerConfigs")
            .and_then(Value::as_object_mut)
        {
            let provider = providers
                .entry(mode.clone())
                .or_insert_with(|| provider_defaults(&mode));
            if let Some(provider_object) = provider.as_object_mut() {
                for key in PROVIDER_KEYS {
                    if let Some(value) = changes.get(*key) {
                        provider_object.insert((*key).to_string(), value.clone());
                    }
                }
                if let Some(value) = changes.get("sslKeyPath") {
                    provider_object.insert("sslKeyPath".to_string(), value.clone());
                }
            }
        }
    }
    config
}

pub fn update_provider(mut config: Value, mode: &str, updates: &Value) -> Value {
    let mode = provider_mode(&config, Some(mode));
    if let (Some(root), Some(changes)) = (config.as_object_mut(), updates.as_object()) {
        if let Some(providers) = root
            .get_mut("providerConfigs")
            .and_then(Value::as_object_mut)
        {
            let provider = providers
                .entry(mode.clone())
                .or_insert_with(|| provider_defaults(&mode));
            if let Some(provider) = provider.as_object_mut() {
                for (key, value) in changes {
                    provider.insert(key.clone(), value.clone());
                }
            }
        }
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_persists_runtime_paths() {
        let updated = update(
            default_config(),
            &json!({
                "piBinaryPath": "/tmp/custom-pi/bin/pi",
                "environmentPath": "/usr/local/bin:/usr/bin:/bin",
                "piCodemodeMode": "only",
                "oauthClientId": "gemini-static-client"
            }),
        );
        assert_eq!(
            updated.get("piBinaryPath").and_then(Value::as_str),
            Some("/tmp/custom-pi/bin/pi")
        );
        assert_eq!(
            updated.get("environmentPath").and_then(Value::as_str),
            Some("/usr/local/bin:/usr/bin:/bin")
        );
        assert_eq!(
            updated.get("piCodemodeMode").and_then(Value::as_str),
            Some("only")
        );
        assert_eq!(
            updated.get("oauthClientId").and_then(Value::as_str),
            Some("gemini-static-client")
        );

        let normalized = update(default_config(), &json!({"piCodemodeMode": "unexpected"}));
        assert_eq!(
            normalized.get("piCodemodeMode").and_then(Value::as_str),
            Some("hybrid")
        );
    }

    #[test]
    fn instruction_defaults_include_bilingual_codemode_and_preserve_legacy_keys() {
        let defaults = instruction_defaults();
        for lang in ["en", "zh-CN"] {
            assert!(defaults[lang]["basic"].as_str().is_some_and(|s| !s.is_empty()));
            assert!(defaults[lang]["pi"].as_str().is_some_and(|s| !s.is_empty()));
            assert!(defaults[lang]["codemode"]
                .as_str()
                .is_some_and(|s| s.contains("codemode")));
            assert!(defaults[lang]["codemodeHybrid"]
                .as_str()
                .is_some_and(|s| s.contains("codemode")));
            assert!(defaults[lang]["codemodeOnly"]
                .as_str()
                .is_some_and(|s| s.contains("codemode")));
        }
    }

    #[test]
    fn load_from_backs_up_corrupt_json_and_resets_atomically() {
        let dir = std::env::temp_dir().join(format!("aura-config-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp config dir");
        let cfg_path = dir.join("aura-config.json");
        let bak_path = dir.join("aura-config.json.bak");
        fs::write(&cfg_path, "{not valid json!!!").expect("write corrupt config");

        let loaded = load_from(&cfg_path);
        assert_eq!(
            loaded.get("piCodemodeMode").and_then(Value::as_str),
            Some("hybrid")
        );
        assert_eq!(loaded.get("oauthClientId").and_then(Value::as_str), Some(""));
        assert_eq!(
            fs::read_to_string(&bak_path).expect("backup file exists"),
            "{not valid json!!!"
        );

        let reparsed: Value =
            serde_json::from_str(&fs::read_to_string(&cfg_path).expect("reset config written"))
                .expect("reset config is valid json");
        assert_eq!(reparsed["piCodemodeMode"], "hybrid");

        let entries = fs::read_dir(&dir)
            .expect("read temp dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect::<Vec<_>>();
        assert!(!entries.iter().any(|name| name.contains(".tmp.")));
        let _ = fs::remove_dir_all(&dir);
    }
}
