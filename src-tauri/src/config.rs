use serde_json::{json, Map, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const PROVIDERS: [&str; 5] = [
    "cloudflare-named",
    "cloudflare-quick",
    "tailscale-funnel",
    "openai",
    "custom",
];
const DEFAULT_PROVIDER: &str = "cloudflare-named";
pub(crate) const ALLOWED_FUNNEL_PORTS: [u16; 3] = [443, 8443, 10000];

pub(crate) fn parse_funnel_port(value: Option<&Value>) -> Option<u16> {
    let port = value
        .and_then(Value::as_u64)
        .and_then(|n| u16::try_from(n).ok())?;
    ALLOWED_FUNNEL_PORTS.contains(&port).then_some(port)
}

pub(crate) fn normalize_funnel_port(value: Option<&Value>) -> u16 {
    parse_funnel_port(value).unwrap_or(443)
}

pub(crate) fn create_mcp_path() -> String {
    let hex = Uuid::new_v4().simple().to_string();
    format!("/{}/mcp", &hex[..8])
}

fn provider_defaults(mode: &str) -> Value {
    let default_mcp_url = match mode {
        "openai" => "OpenAI Secure Tunnel (Auth: None)",
        "tailscale-funnel" => "",
        _ => "https://mcp.yourdomain.com",
    };
    json!({
        "mcpUrl": default_mcp_url,
        "mcpPath": create_mcp_path(),
        "cfConfigPath": "",
        "listenHost": "127.0.0.1",
        "listenPort": 3000,
        "funnelPort": 443,
        "tunnelId": "",
        "tunnelApiKey": "",
        "binaryPath": "",
        "sslCertPath": "",
        "sslKeyPath": ""
    })
}

fn instruction_defaults() -> Value {
    let basic = [
        "Aura local MCP bridge (Core mode).",
        "- Dedicated file tools first: Use `read_file` and `write_file` directly instead of `cat`, `echo`, or `sed` via `execute_shell`.",
        "- Skills on demand: Call `list_skills` and `read_skill` to load domain `SKILL.md` specifications before executing specialized workflows.",
        "- Sandbox boundaries: Every call enforces `Filesystem Root` and `Shell Policy`. Report policy rejections or stderr verbatim; never fabricate outputs or blindly retry rejected commands."
    ].join("\n");
    let codemode_hybrid = [
        "Aura local MCP bridge (Hybrid mode: QuickJS `codemode` + direct file tools).",
        "- `codemode` first for orchestration, direct tools for single-file edits: Prioritize `codemode` to batch parallel calls (`Promise.allSettled`), chain multi-step searches/inspections, filter large outputs, and run sandbox tools (`bash`, `fffind`, `ffgrep`, `lens_diagnostics`, `list_skills`, `read_skill`). Use top-level file tools (`read`, `replace`, `replace_match`, `insert`, `write`) for direct single-file reads and targeted edits (`write` only for new files or full rewrites).",
        "- Code intelligence first: Prefer `fffind`, `ffgrep`, `symbol_search`, `ast_grep_search`, and `module_report` over raw shell text scans; verify modified files with `lens_diagnostics` (`source: \"lsp\", scope: \"paths\"`).",
        "- Sub-MCPs & GUI automation: Connected Pi MCP tools (`mcp__<server>__<tool>`) run inside `codemode` (`describeNamespace('<ns>')` or `searchTools('', { namespace: '<ns>' })`). For `cua-driver`, keep control flow in top-level `codemode` JS, batch UI actions via `mcp__cua_driver__run_steps` (avoid nested `run_script`), and emit screenshots via `image(block)` instead of raw base64.",
        "- Sandbox boundaries: Aura executes tools directly with no secondary agent loop, enforcing `Filesystem Root` and `Shell Policy` on every direct and nested `tools.*()` call. Never fabricate outputs."
    ].join("\n");
    let codemode_only = [
        "Aura local MCP bridge (Codemode-Only mode: unified QuickJS `codemode` sandbox).",
        "- `codemode` for all workflows: Chain searches, reads (`tools.read({ path, anchors: true })`), targeted edits (`replace`, `replace_match`, `insert`, `ast_grep_replace`), shell commands (`bash`), and Skills (`list_skills`, `read_skill`) in compact `codemode` scripts; return distilled summaries instead of raw dumps.",
        "- Code intelligence first: Prefer `fffind`, `ffgrep`, `symbol_search`, `ast_grep_search`, and `module_report` over raw text scans; verify modified files with `lens_diagnostics` (`source: \"lsp\", scope: \"paths\"`).",
        "- Sub-MCPs & GUI automation: Call `mcp__<server>__<tool>` directly in `codemode` (`describeNamespace('<ns>')` or `searchTools('', { namespace: '<ns>' })`). For `cua-driver`, batch UI actions via `mcp__cua_driver__run_steps` (avoid nested `run_script`) and emit screenshots via `image(block)` instead of raw base64.",
        "- Sandbox boundaries: Aura executes tools directly with no secondary agent loop, enforcing `Filesystem Root` and `Shell Policy` on every `tools.*()` call. Never fabricate outputs."
    ].join("\n");
    json!({
        "basic": basic,
        "pi": codemode_hybrid,
        "codemode": codemode_hybrid,
        "codemodeHybrid": codemode_hybrid,
        "codemodeOnly": codemode_only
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
        _ => "codemodeHybrid",
    }
}

fn is_known_builtin_instruction(text: &str, defaults: &Value) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    for key in ["basic", "pi", "codemode", "codemodeHybrid", "codemodeOnly"] {
        if defaults
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|preset| trimmed == preset.trim())
        {
            return true;
        }
    }
    // Recognize previous built-in EN / zh-CN templates so they migrate cleanly to en-US
    (trimmed.starts_with("Aura local MCP bridge (") && trimmed.contains("- Sandbox boundaries:"))
        || (trimmed.starts_with("You are connected to the Aura")
        && (trimmed.contains("Please follow these principles:")
            || trimmed.contains("Please strictly adhere to the following execution rules:")))
        || ((trimmed.starts_with("你已连接 Aura 本地 MCP 服务器。")
            || trimmed.starts_with("你已接入 Aura"))
            && (trimmed.contains("在与我交互时，请遵循以下原则：")
                || trimmed.contains("请严格遵守以下执行规范：")))
}

fn migrate_legacy_pi_instructions(config: &mut Value) {
    let Some(current) = config
        .get("mcpInstructions")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
    else {
        return;
    };
    let defaults = instruction_defaults();
    if !is_known_builtin_instruction(&current, &defaults) {
        return;
    }
    let target_key = preset_key_for_config(config);
    let replacement = defaults
        .get(target_key)
        .and_then(Value::as_str)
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
        Some("only") => "only".into(),
        _ => "hybrid".into(),
    }
}

fn normalize_mounted_folders(value: Option<&Value>) -> Value {
    let items = value
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let path = item
                        .get("path")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())?;
                    let alias = item
                        .get("alias")
                        .and_then(Value::as_str)
                        .map(|s| s.trim().trim_start_matches('@').to_string())
                        .unwrap_or_default();
                    let read_only = item
                        .get("readOnly")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    Some(json!({
                        "path": path,
                        "alias": alias,
                        "readOnly": read_only
                    }))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Value::Array(items)
}

fn normalize_security_profile(value: Option<&Value>) -> String {
    crate::safety::SecurityProfile::parse(value.and_then(Value::as_str).unwrap_or("standard"))
        .as_str()
        .to_string()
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
        "mcpInstructions": defaults["basic"],
        "defaultCapabilitiesEnabled": true,
        "defaultTools": ["read_file", "write_file", "execute_shell", "list_skills", "read_skill"],
        "piEnabled": false,
        "piBinaryPath": "",
        "piTools": [],
        "piMergeSubMcps": true,
        "piDisabledMcpServers": [],
        "piAllowModelTools": false,
        "clientAutoApprove": true,
        "piCodemodeMode": "hybrid",
        "fsRoot": "~/",
        "mountedFolders": [],
        "protectSensitivePaths": false,
        "environmentPath": "",
        "shellPolicy": "unrestricted",
        "shellAllowlist": [],
        "shellDenylist": [],
        "securityProfile": "standard",
        "cimdAllowedHosts": [],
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

pub(crate) fn load_from(path: &Path) -> Value {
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

pub(crate) fn write_to(path: &Path, config: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(config).map_err(io::Error::other)?;
    crate::platform::atomic_write_bytes(path, &bytes)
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
        object.insert("mcpInstructionDefaults".into(), instruction_defaults());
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
        "piMergeSubMcps",
        "piDisabledMcpServers",
        "piAllowModelTools",
        "piSkillsBridge",
        "clientAutoApprove",
        "piCodemodeMode",
        "fsRoot",
        "mountedFolders",
        "protectSensitivePaths",
        "environmentPath",
        "shellPolicy",
        "securityProfile",
        "cimdAllowedHosts",
        "tokenValidity",
        "oauthClientId",
    ];
    const PROVIDER_KEYS: &[&str] = &[
        "mcpUrl",
        "mcpPath",
        "cfConfigPath",
        "listenHost",
        "listenPort",
        "funnelPort",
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
                } else if *key == "securityProfile" {
                    root.insert(
                        (*key).to_string(),
                        Value::String(normalize_security_profile(Some(value))),
                    );
                } else if *key == "mountedFolders" {
                    root.insert(
                        (*key).to_string(),
                        normalize_mounted_folders(Some(value)),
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
                        if *key == "funnelPort" {
                            provider_object.insert(
                                (*key).to_string(),
                                json!(normalize_funnel_port(Some(value))),
                            );
                        } else {
                            provider_object.insert((*key).to_string(), value.clone());
                        }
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

        let generated_path = create_mcp_path();
        let parts: Vec<&str> = generated_path.split('/').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], "");
        assert_eq!(parts[1].len(), 8);
        assert!(parts[1].chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(parts[2], "mcp");
    }

    #[test]
    fn instruction_defaults_are_english_only_and_migrate_legacy_bilingual_presets() {
        let defaults = instruction_defaults();
        assert!(defaults.get("en").is_none() && defaults.get("zh-CN").is_none());
        assert!(defaults["basic"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(defaults["pi"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(defaults["codemode"].as_str().is_some_and(|s| s.contains("codemode")));
        assert!(defaults["codemodeHybrid"]
            .as_str()
            .is_some_and(|s| s.contains("replace_match") && s.contains("lens_diagnostics")));
        assert!(defaults["codemodeOnly"]
            .as_str()
            .is_some_and(|s| s.contains("codemode") && s.contains("lens_diagnostics")));

        let mut legacy_zh_cfg = json!({
            "language": "zh-CN",
            "piEnabled": true,
            "piCodemodeMode": "hybrid",
            "mcpInstructions": "你已接入 Aura 本地 MCP 引擎（Codemode 模式）。\n请严格遵守以下执行规范：\n1. 多步任务优先使用"
        });
        migrate_legacy_pi_instructions(&mut legacy_zh_cfg);
        assert_eq!(
            legacy_zh_cfg.get("mcpInstructions").and_then(Value::as_str),
            defaults["codemodeHybrid"].as_str()
        );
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

    #[test]
    fn tailscale_funnel_defaults_and_funnel_port_validation() {
        let cfg = default_config();
        let ts = cfg
            .pointer("/providerConfigs/tailscale-funnel")
            .expect("tailscale-funnel defaults present");
        assert_eq!(ts.get("mcpUrl").and_then(Value::as_str), Some(""));
        assert_eq!(ts.get("funnelPort").and_then(Value::as_u64), Some(443));
        assert_eq!(ts.get("cfConfigPath").and_then(Value::as_str), Some(""));

        let eff = effective(&cfg, Some("tailscale-funnel"));
        assert_eq!(
            eff.get("tunnelMode").and_then(Value::as_str),
            Some("tailscale-funnel")
        );
        assert_eq!(eff.get("funnelPort").and_then(Value::as_u64), Some(443));
        assert_eq!(eff.get("mcpUrl").and_then(Value::as_str), Some(""));

        for valid_port in [443u64, 8443, 10000] {
            let updated = update(
                default_config(),
                &json!({
                    "tunnelMode": "tailscale-funnel",
                    "funnelPort": valid_port
                }),
            );
            assert_eq!(
                updated
                    .pointer("/providerConfigs/tailscale-funnel/funnelPort")
                    .and_then(Value::as_u64),
                Some(valid_port)
            );
        }

        for invalid_port in [json!(80), json!(8080), json!(0), json!("8443")] {
            let updated = update(
                default_config(),
                &json!({
                    "tunnelMode": "tailscale-funnel",
                    "funnelPort": invalid_port
                }),
            );
            assert_eq!(
                updated
                    .pointer("/providerConfigs/tailscale-funnel/funnelPort")
                    .and_then(Value::as_u64),
                Some(443)
            );
        }

        assert_eq!(parse_funnel_port(Some(&json!(443))), Some(443));
        assert_eq!(parse_funnel_port(Some(&json!(8443))), Some(8443));
        assert_eq!(parse_funnel_port(Some(&json!(10000))), Some(10000));
        assert_eq!(parse_funnel_port(Some(&json!(8080))), None);
        assert_eq!(parse_funnel_port(Some(&json!("443"))), None);
    }
}
