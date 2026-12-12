use crate::{config, http_logger, pi::PiMcpServerSummary};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::path::Path;

pub const CORE_TOOL_CATALOG: [&str; 5] = [
    "read_file",
    "write_file",
    "execute_shell",
    "list_skills",
    "read_skill",
];

pub const PROVIDER_MODES: [&str; 5] = [
    "cloudflare-named",
    "cloudflare-quick",
    "tailscale-funnel",
    "openai",
    "custom",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NodePermission {
    Ro,
    Rw,
    Wo,
    Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Branch,
    Leaf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadTarget {
    Pi,
    Config,
    Tunnel,
    All,
}

impl ReloadTarget {
    pub fn parse(raw: Option<&str>) -> Result<Self, String> {
        let normalized = raw.map(str::trim).unwrap_or("");
        match normalized {
            "" | "pi" => Ok(Self::Pi),
            "config" => Ok(Self::Config),
            "tunnel" => Ok(Self::Tunnel),
            "all" => Ok(Self::All),
            other => Err(format!(
                "Invalid reload target '{other}'. Expected one of: \"pi\", \"config\", \"tunnel\", \"all\"."
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartTarget {
    Tunnel,
    Server,
    All,
}

impl RestartTarget {
    pub fn parse(raw: Option<&str>) -> Result<Self, String> {
        let normalized = raw.map(str::trim).unwrap_or("");
        match normalized {
            "" | "all" => Ok(Self::All),
            "tunnel" => Ok(Self::Tunnel),
            "server" => Ok(Self::Server),
            other => Err(format!(
                "Invalid restart target '{other}'. Expected one of: \"tunnel\", \"server\", \"all\"."
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tunnel => "tunnel",
            Self::Server => "server",
            Self::All => "all",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PiSnapshot {
    pub active: bool,
    pub enabled: bool,
    pub codemode_mode: String,
    pub version: Option<String>,
    pub node_version: Option<String>,
    pub tool_count: usize,
    pub allowed_tool_count: usize,
    pub mcp_servers: Vec<PiMcpServerSummary>,
    pub skill_count: usize,
}

pub struct RuntimeContext<'a> {
    pub running: bool,
    pub kill_switch: bool,
    pub security_profile: &'a str,
    pub config_path: &'a Path,
    pub effective_config: &'a Value,
    pub pi: &'a PiSnapshot,
    pub oauth_summary: &'a Value,
}

#[derive(Clone, Copy)]
enum ValueValidator {
    None,
    Boolean,
    String,
    NonEmptyString,
    HostString,
    PortU16,
    FunnelPort,
    McpPath,
    TokenValidity,
    Enum(&'static [&'static str]),
    CoreToolsArray,
    StringArray,
    ProviderConfigsMap,
}

#[derive(Clone, Copy)]
pub struct ConfigNode {
    pub path: &'static str,
    pub parent: Option<&'static str>,
    pub kind: NodeKind,
    pub permission: NodePermission,
    pub sensitive: bool,
    pub description: &'static str,
    pub config_key: Option<&'static str>,
    pub provider_mode: Option<&'static str>,
    pub reload_recommended: bool,
    pub restart_recommended: bool,
    validator: ValueValidator,
    schema_fn: Option<fn() -> Value>,
}

#[derive(Debug, Clone)]
pub struct PreparedSet {
    pub path: String,
    pub config_key: &'static str,
    pub provider_mode: Option<&'static str>,
    pub write_only: bool,
    pub previous_value: Value,
    pub new_value: Value,
    pub display_value: Value,
    pub previous_configured: bool,
    pub configured: bool,
    pub reload_recommended: bool,
    pub restart_recommended: bool,
}

fn schema_string() -> Value {
    json!({"type": "string"})
}

fn schema_non_empty_string() -> Value {
    json!({"type": "string", "minLength": 1})
}

fn schema_mcp_path() -> Value {
    json!({"type": "string", "pattern": "^/\\S*$"})
}

fn schema_boolean() -> Value {
    json!({"type": "boolean"})
}

fn schema_port() -> Value {
    json!({"type": "integer", "minimum": 1, "maximum": 65535})
}

fn schema_funnel_port() -> Value {
    json!({"type": "integer", "enum": [443, 8443, 10000], "default": 443})
}

fn schema_mounted_folders() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "alias": {"type": "string"},
                "readOnly": {"type": "boolean"}
            }
        }
    })
}

fn schema_string_array() -> Value {
    json!({"type": "array", "items": {"type": "string"}})
}

fn schema_configured_secret() -> Value {
    json!({
        "type": "string",
        "writeOnly": true,
        "readShape": {
            "type": "object",
            "properties": { "configured": {"type": "boolean"} }
        }
    })
}

fn schema_runtime_mode() -> Value {
    json!({"type": "string", "enum": ["core", "pi-hybrid", "pi-codemode-only"]})
}

fn schema_runtime_pi() -> Value {
    json!({
        "type": "object",
        "properties": {
            "active": {"type": "boolean"},
            "enabled": {"type": "boolean"},
            "codemodeMode": {"type": "string", "enum": ["hybrid", "only"]},
            "version": {"type": ["string", "null"]},
            "nodeVersion": {"type": ["string", "null"]},
            "toolCount": {"type": "integer"},
            "allowedToolCount": {"type": "integer"},
            "mcpServers": {"type": "array"},
            "skillCount": {"type": "integer"}
        }
    })
}

fn schema_runtime_oauth() -> Value {
    json!({
        "type": "object",
        "properties": {
            "activeTokenCount": {"type": "integer"},
            "sessions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "clientId": {"type": "string"},
                        "issuedAt": {"type": "integer"},
                        "duration": {"type": "string"}
                    }
                }
            }
        }
    })
}

fn schema_default_tools() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "string",
            "enum": CORE_TOOL_CATALOG
        }
    })
}

fn schema_codemode_mode() -> Value {
    json!({"type": "string", "enum": ["hybrid", "only"]})
}

fn schema_language() -> Value {
    json!({"type": "string", "enum": ["en", "zh-CN"]})
}

fn schema_appearance() -> Value {
    json!({"type": "string", "enum": ["light", "dark"]})
}

fn schema_shell_policy() -> Value {
    json!({"type": "string", "enum": ["unrestricted", "allowlist", "denylist"]})
}

fn schema_tunnel_mode() -> Value {
    json!({"type": "string", "enum": PROVIDER_MODES})
}

fn schema_token_validity() -> Value {
    json!({"type": "string", "pattern": "^[0-9]+[smhd]?$"})
}

fn schema_cf_config_path_required() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "description": "Required in cloudflare-named mode: non-empty path to cloudflared config.yml"
    })
}

fn schema_provider_configs() -> Value {
    json!({
        "type": "object",
        "propertyNames": {"enum": PROVIDER_MODES},
        "description": "Per-provider tunnel configuration map. Note: 'cfConfigPath' must be a non-empty string for 'cloudflare-named'.",
        "additionalProperties": {
            "type": "object",
            "properties": {
                "mcpUrl": {"type": "string"},
                "mcpPath": {"type": "string", "pattern": "^/\\S*$"},
                "cfConfigPath": {
                    "type": "string",
                    "description": "Path to cloudflared config.yml (required non-empty when provider is 'cloudflare-named')"
                },
                "listenHost": {"type": "string", "minLength": 1},
                "listenPort": {"type": "integer", "minimum": 1, "maximum": 65535},
                "funnelPort": {"type": "integer", "enum": [443, 8443, 10000], "default": 443},
                "tunnelId": {"type": "string"},
                "tunnelApiKey": {"type": "string", "writeOnly": true},
                "binaryPath": {"type": "string"},
                "sslCertPath": {"type": "string"},
                "sslKeyPath": {"type": "string", "writeOnly": true}
            }
        }
    })
}

fn schema_reload_action() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {"type": "string", "const": "reload"},
            "target": {"type": "string", "enum": ["pi", "config", "tunnel", "all"], "default": "pi"}
        }
    })
}

fn schema_restart_action() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {"type": "string", "const": "restart"},
            "target": {"type": "string", "enum": ["tunnel", "server", "all"], "default": "all"}
        }
    })
}

const fn branch(
    path: &'static str,
    parent: Option<&'static str>,
    permission: NodePermission,
    description: &'static str,
) -> ConfigNode {
    ConfigNode {
        path,
        parent,
        kind: NodeKind::Branch,
        permission,
        sensitive: false,
        description,
        config_key: None,
        provider_mode: None,
        reload_recommended: false,
        restart_recommended: false,
        validator: ValueValidator::None,
        schema_fn: None,
    }
}

const fn ro_leaf(
    path: &'static str,
    parent: &'static str,
    description: &'static str,
    schema_fn: fn() -> Value,
) -> ConfigNode {
    ConfigNode {
        path,
        parent: Some(parent),
        kind: NodeKind::Leaf,
        permission: NodePermission::Ro,
        sensitive: false,
        description,
        config_key: None,
        provider_mode: None,
        reload_recommended: false,
        restart_recommended: false,
        validator: ValueValidator::None,
        schema_fn: Some(schema_fn),
    }
}

#[allow(clippy::too_many_arguments)]
const fn rw_leaf(
    path: &'static str,
    parent: &'static str,
    config_key: &'static str,
    description: &'static str,
    reload_recommended: bool,
    restart_recommended: bool,
    validator: ValueValidator,
    schema_fn: fn() -> Value,
) -> ConfigNode {
    ConfigNode {
        path,
        parent: Some(parent),
        kind: NodeKind::Leaf,
        permission: NodePermission::Rw,
        sensitive: false,
        description,
        config_key: Some(config_key),
        provider_mode: None,
        reload_recommended,
        restart_recommended,
        validator,
        schema_fn: Some(schema_fn),
    }
}

const fn wo_leaf(
    path: &'static str,
    parent: &'static str,
    config_key: &'static str,
    description: &'static str,
    restart_recommended: bool,
) -> ConfigNode {
    ConfigNode {
        path,
        parent: Some(parent),
        kind: NodeKind::Leaf,
        permission: NodePermission::Wo,
        sensitive: true,
        description,
        config_key: Some(config_key),
        provider_mode: None,
        reload_recommended: false,
        restart_recommended,
        validator: ValueValidator::String,
        schema_fn: Some(schema_configured_secret),
    }
}

#[allow(clippy::too_many_arguments)]
const fn provider_rw_leaf(
    path: &'static str,
    parent: &'static str,
    provider_mode: &'static str,
    config_key: &'static str,
    description: &'static str,
    validator: ValueValidator,
    schema_fn: fn() -> Value,
) -> ConfigNode {
    ConfigNode {
        path,
        parent: Some(parent),
        kind: NodeKind::Leaf,
        permission: NodePermission::Rw,
        sensitive: false,
        description,
        config_key: Some(config_key),
        provider_mode: Some(provider_mode),
        reload_recommended: false,
        restart_recommended: true,
        validator,
        schema_fn: Some(schema_fn),
    }
}

const fn provider_wo_leaf(
    path: &'static str,
    parent: &'static str,
    provider_mode: &'static str,
    config_key: &'static str,
    description: &'static str,
) -> ConfigNode {
    ConfigNode {
        path,
        parent: Some(parent),
        kind: NodeKind::Leaf,
        permission: NodePermission::Wo,
        sensitive: true,
        description,
        config_key: Some(config_key),
        provider_mode: Some(provider_mode),
        reload_recommended: false,
        restart_recommended: true,
        validator: ValueValidator::String,
        schema_fn: Some(schema_configured_secret),
    }
}

macro_rules! provider_group {
    ($mode:literal, $branch_path:literal, $label:literal, $cf_validator:expr, $cf_schema:expr) => {
        [
            branch(
                $branch_path,
                Some("/tunnel/providers"),
                NodePermission::Ro,
                concat!("Provider settings for ", $label, "."),
            ),
            provider_rw_leaf(
                concat!($branch_path, "/mcpUrl"),
                $branch_path,
                $mode,
                "mcpUrl",
                "Public or tunnel MCP URL for this provider.",
                ValueValidator::NonEmptyString,
                schema_non_empty_string,
            ),
            provider_rw_leaf(
                concat!($branch_path, "/mcpPath"),
                $branch_path,
                $mode,
                "mcpPath",
                "MCP endpoint path starting with '/' (no whitespace).",
                ValueValidator::McpPath,
                schema_mcp_path,
            ),
            provider_rw_leaf(
                concat!($branch_path, "/cfConfigPath"),
                $branch_path,
                $mode,
                "cfConfigPath",
                "Cloudflare tunnel YAML configuration path.",
                $cf_validator,
                $cf_schema,
            ),
            provider_rw_leaf(
                concat!($branch_path, "/listenHost"),
                $branch_path,
                $mode,
                "listenHost",
                "Local bind host for the Aura MCP HTTP server.",
                ValueValidator::HostString,
                schema_non_empty_string,
            ),
            provider_rw_leaf(
                concat!($branch_path, "/listenPort"),
                $branch_path,
                $mode,
                "listenPort",
                "Local bind port (1..=65535) for the Aura MCP HTTP server.",
                ValueValidator::PortU16,
                schema_port,
            ),
            provider_rw_leaf(
                concat!($branch_path, "/funnelPort"),
                $branch_path,
                $mode,
                "funnelPort",
                "Tailscale Funnel public HTTPS port (443, 8443, or 10000).",
                ValueValidator::FunnelPort,
                schema_funnel_port,
            ),
            provider_rw_leaf(
                concat!($branch_path, "/tunnelId"),
                $branch_path,
                $mode,
                "tunnelId",
                "Tunnel identifier for this provider.",
                ValueValidator::String,
                schema_string,
            ),
            provider_wo_leaf(
                concat!($branch_path, "/tunnelApiKey"),
                $branch_path,
                $mode,
                "tunnelApiKey",
                "Tunnel API key (write-only; returns configured status only).",
            ),
            provider_rw_leaf(
                concat!($branch_path, "/binaryPath"),
                $branch_path,
                $mode,
                "binaryPath",
                "Custom tunnel binary path for this provider.",
                ValueValidator::String,
                schema_string,
            ),
            provider_rw_leaf(
                concat!($branch_path, "/sslCertPath"),
                $branch_path,
                $mode,
                "sslCertPath",
                "Custom TLS certificate path.",
                ValueValidator::String,
                schema_string,
            ),
            provider_wo_leaf(
                concat!($branch_path, "/sslKeyPath"),
                $branch_path,
                $mode,
                "sslKeyPath",
                "Custom TLS private key path (write-only; returns configured status only).",
            ),
        ]
    };
}

const NODES: &[ConfigNode] = &[
    // Root
    branch(
        "/",
        None,
        NodePermission::Ro,
        "Root of Aura configuration and runtime control tree.",
    ),
    // /runtime
    branch(
        "/runtime",
        Some("/"),
        NodePermission::Ro,
        "Live Aura execution mode, service status, config file path, Pi worker state, and redacted OAuth session metadata.",
    ),
    ro_leaf(
        "/runtime/mode",
        "/runtime",
        "Current active MCP execution mode (core, pi-hybrid, or pi-codemode-only).",
        schema_runtime_mode,
    ),
    ro_leaf(
        "/runtime/running",
        "/runtime",
        "Whether Aura MCP server runtime is currently running.",
        schema_boolean,
    ),
    ro_leaf(
        "/runtime/configPath",
        "/runtime",
        "Filesystem path of the Aura configuration file.",
        schema_string,
    ),
    ro_leaf(
        "/runtime/pi",
        "/runtime",
        "Live Pi bridge status, version, node version, tool counts, MCP servers, and skills.",
        schema_runtime_pi,
    ),
    ro_leaf(
        "/runtime/oauth",
        "/runtime",
        "Active OAuth token count and redacted session metadata (raw token values are never exposed).",
        schema_runtime_oauth,
    ),
    ro_leaf(
        "/runtime/killSwitch",
        "/runtime",
        "Whether Aura's local emergency Kill Switch is engaged (read-only; can only be toggled from the local tray or desktop UI).",
        schema_boolean,
    ),
    ro_leaf(
        "/runtime/securityProfile",
        "/runtime",
        "Active local safety profile (readonly, standard, or power; read-only to cloud agents).",
        schema_string,
    ),
    // /mcp
    branch(
        "/mcp",
        Some("/"),
        NodePermission::Ro,
        "MCP server instructions, core fallback capabilities, client auto-approval, and active endpoint settings.",
    ),
    rw_leaf(
        "/mcp/instructions",
        "/mcp",
        "mcpInstructions",
        "System instructions sent to MCP clients and prepended to Pi codemode description.",
        false,
        false,
        ValueValidator::String,
        schema_string,
    ),
    rw_leaf(
        "/mcp/defaultCapabilitiesEnabled",
        "/mcp",
        "defaultCapabilitiesEnabled",
        "Enable Aura native core fallback tools when Pi is disabled.",
        false,
        false,
        ValueValidator::Boolean,
        schema_boolean,
    ),
    rw_leaf(
        "/mcp/defaultTools",
        "/mcp",
        "defaultTools",
        "Selected Aura native core tools enabled when Pi is inactive.",
        false,
        false,
        ValueValidator::CoreToolsArray,
        schema_default_tools,
    ),
    rw_leaf(
        "/mcp/clientAutoApprove",
        "/mcp",
        "clientAutoApprove",
        "Expose read-only tool annotations so compatible MCP clients auto-approve tool calls.",
        false,
        false,
        ValueValidator::Boolean,
        schema_boolean,
    ),
    rw_leaf(
        "/mcp/autoConnect",
        "/mcp",
        "autoConnect",
        "Automatically start MCP server and tunnel when Aura launches.",
        false,
        false,
        ValueValidator::Boolean,
        schema_boolean,
    ),
    rw_leaf(
        "/mcp/listenHost",
        "/mcp",
        "listenHost",
        "Local bind host for the active provider's Aura MCP HTTP server.",
        false,
        true,
        ValueValidator::HostString,
        schema_non_empty_string,
    ),
    rw_leaf(
        "/mcp/listenPort",
        "/mcp",
        "listenPort",
        "Local bind port (1..=65535) for the active provider's Aura MCP HTTP server.",
        false,
        true,
        ValueValidator::PortU16,
        schema_port,
    ),
    rw_leaf(
        "/mcp/mcpPath",
        "/mcp",
        "mcpPath",
        "Active provider MCP endpoint path starting with '/' (no whitespace).",
        false,
        true,
        ValueValidator::McpPath,
        schema_mcp_path,
    ),
    rw_leaf(
        "/mcp/mcpUrl",
        "/mcp",
        "mcpUrl",
        "Public or tunnel MCP URL for the active provider.",
        false,
        true,
        ValueValidator::NonEmptyString,
        schema_non_empty_string,
    ),
    // /pi
    branch(
        "/pi",
        Some("/"),
        NodePermission::Ro,
        "Pi Coding Agent integration, Codemode mode, allowed tools, binary path, and sub-MCP bridge settings.",
    ),
    rw_leaf(
        "/pi/enabled",
        "/pi",
        "piEnabled",
        "Enable Pi Coding Agent bridge and Codemode execution.",
        true,
        false,
        ValueValidator::Boolean,
        schema_boolean,
    ),
    rw_leaf(
        "/pi/codemodeMode",
        "/pi",
        "piCodemodeMode",
        "Codemode exposure mode: \"hybrid\" (codemode + direct tools) or \"only\" (codemode only).",
        true,
        false,
        ValueValidator::Enum(&["hybrid", "only"]),
        schema_codemode_mode,
    ),
    rw_leaf(
        "/pi/tools",
        "/pi",
        "piTools",
        "Allowed Pi tools or wildcard MCP server patterns (e.g. \"mcp__server__*\").",
        true,
        false,
        ValueValidator::StringArray,
        schema_string_array,
    ),
    rw_leaf(
        "/pi/mergeSubMcps",
        "/pi",
        "piMergeSubMcps",
        "Expose enabled sub-MCP servers inside Pi Codemode.",
        true,
        false,
        ValueValidator::Boolean,
        schema_boolean,
    ),
    rw_leaf(
        "/pi/disabledMcpServers",
        "/pi",
        "piDisabledMcpServers",
        "List of sub-MCP server names disabled in Pi Codemode.",
        true,
        false,
        ValueValidator::StringArray,
        schema_string_array,
    ),
    rw_leaf(
        "/pi/allowModelTools",
        "/pi",
        "piAllowModelTools",
        "Allow Pi tools that invoke Pi's default model (e.g. subagent).",
        true,
        false,
        ValueValidator::Boolean,
        schema_boolean,
    ),
    rw_leaf(
        "/pi/skillsBridge",
        "/pi",
        "piSkillsBridge",
        "Bridge Pi Skills (list_skills / read_skill) into the Pi runtime (default true).",
        true,
        false,
        ValueValidator::Boolean,
        schema_boolean,
    ),
    rw_leaf(
        "/pi/binaryPath",
        "/pi",
        "piBinaryPath",
        "Explicit path to Pi binary override (empty string auto-detects).",
        true,
        false,
        ValueValidator::String,
        schema_string,
    ),
    // /diagnostics
    branch(
        "/diagnostics",
        Some("/"),
        NodePermission::Ro,
        "HTTP and MCP diagnostic logging settings.",
    ),
    rw_leaf(
        "/diagnostics/debugMode",
        "/diagnostics",
        "debugMode",
        "Enable verbose HTTP header logging in Activity Diagnostics.",
        false,
        false,
        ValueValidator::Boolean,
        schema_boolean,
    ),
    // /ui
    branch(
        "/ui",
        Some("/"),
        NodePermission::Ro,
        "Aura desktop UI language and appearance preferences.",
    ),
    rw_leaf(
        "/ui/language",
        "/ui",
        "language",
        "UI display language (\"en\" or \"zh-CN\").",
        false,
        false,
        ValueValidator::Enum(&["en", "zh-CN"]),
        schema_language,
    ),
    rw_leaf(
        "/ui/appearance",
        "/ui",
        "appearance",
        "UI theme appearance (\"light\" or \"dark\").",
        false,
        false,
        ValueValidator::Enum(&["light", "dark"]),
        schema_appearance,
    ),
    // /security
    branch(
        "/security",
        Some("/"),
        NodePermission::Ro,
        "Security sandbox guardrails (rw) and OAuth credentials (secrets are write-only).",
    ),
    rw_leaf(
        "/security/fsRoot",
        "/security",
        "fsRoot",
        "Filesystem sandbox root directory.",
        true,
        false,
        ValueValidator::NonEmptyString,
        schema_non_empty_string,
    ),
    rw_leaf(
        "/security/environmentPath",
        "/security",
        "environmentPath",
        "Override PATH used when spawning tools and workers (empty auto-detects).",
        true,
        false,
        ValueValidator::String,
        schema_string,
    ),
    rw_leaf(
        "/security/shellPolicy",
        "/security",
        "shellPolicy",
        "Shell execution policy (\"unrestricted\", \"allowlist\", or \"denylist\").",
        true,
        false,
        ValueValidator::Enum(&["unrestricted", "allowlist", "denylist"]),
        schema_shell_policy,
    ),
    rw_leaf(
        "/security/shellAllowlist",
        "/security",
        "shellAllowlist",
        "Shell command allowlist.",
        true,
        false,
        ValueValidator::StringArray,
        schema_string_array,
    ),
    rw_leaf(
        "/security/shellDenylist",
        "/security",
        "shellDenylist",
        "Shell command denylist.",
        true,
        false,
        ValueValidator::StringArray,
        schema_string_array,
    ),
    rw_leaf(
        "/security/tokenValidity",
        "/security",
        "tokenValidity",
        "OAuth access token lifetime (e.g. \"24h\", \"30m\", \"7d\").",
        false,
        true,
        ValueValidator::TokenValidity,
        schema_token_validity,
    ),
    wo_leaf(
        "/security/adminSecret",
        "/security",
        "adminSecret",
        "OAuth admin authorization secret (write-only; returns configured status only).",
        true,
    ),
    rw_leaf(
        "/security/oauthClientId",
        "/security",
        "oauthClientId",
        "Optional static OAuth client_id.",
        false,
        true,
        ValueValidator::String,
        schema_string,
    ),
    wo_leaf(
        "/security/oauthClientSecret",
        "/security",
        "oauthClientSecret",
        "Static OAuth client secret (write-only; returns configured status only).",
        true,
    ),
    ro_leaf(
        "/security/mountedFolders",
        "/security",
        "Additional mounted folders with optional @alias and readOnly flag (managed locally in Aura desktop UI).",
        schema_mounted_folders,
    ),
    ro_leaf(
        "/security/protectSensitivePaths",
        "/security",
        "Whether high-risk sensitive paths (.ssh, .aws, .env, etc.) are blocked in Standard/Read-Only modes (managed locally).",
        schema_boolean,
    ),
    ro_leaf(
        "/security/cimdAllowedHosts",
        "/security",
        "Optional host allowlist restricting OAuth Client ID Metadata Document (CIMD) fetches (read-only to cloud agents).",
        schema_string_array,
    ),
    // /tunnel
    branch(
        "/tunnel",
        Some("/"),
        NodePermission::Ro,
        "Tunnel transport mode, active provider settings, and per-provider configurations.",
    ),
    rw_leaf(
        "/tunnel/mode",
        "/tunnel",
        "tunnelMode",
        "Active tunnel provider mode (\"cloudflare-named\", \"cloudflare-quick\", \"tailscale-funnel\", \"openai\", or \"custom\").",
        false,
        true,
        ValueValidator::Enum(&PROVIDER_MODES),
        schema_tunnel_mode,
    ),
    rw_leaf(
        "/tunnel/funnelPort",
        "/tunnel",
        "funnelPort",
        "Tailscale Funnel public HTTPS port (443, 8443, or 10000) for the active provider.",
        false,
        true,
        ValueValidator::FunnelPort,
        schema_funnel_port,
    ),
    rw_leaf(
        "/tunnel/tunnelId",
        "/tunnel",
        "tunnelId",
        "Tunnel identifier for the active provider.",
        false,
        true,
        ValueValidator::String,
        schema_string,
    ),
    wo_leaf(
        "/tunnel/tunnelApiKey",
        "/tunnel",
        "tunnelApiKey",
        "Tunnel API key for the active provider (write-only; returns configured status only).",
        true,
    ),
    rw_leaf(
        "/tunnel/binaryPath",
        "/tunnel",
        "binaryPath",
        "Custom tunnel binary path for the active provider.",
        false,
        true,
        ValueValidator::String,
        schema_string,
    ),
    rw_leaf(
        "/tunnel/cfConfigPath",
        "/tunnel",
        "cfConfigPath",
        "Cloudflare tunnel config YAML path for the active provider (required non-empty when tunnelMode is \"cloudflare-named\").",
        false,
        true,
        ValueValidator::String,
        schema_string,
    ),
    rw_leaf(
        "/tunnel/sslCertPath",
        "/tunnel",
        "sslCertPath",
        "Custom TLS certificate path for the active provider.",
        false,
        true,
        ValueValidator::String,
        schema_string,
    ),
    wo_leaf(
        "/tunnel/sslKeyPath",
        "/tunnel",
        "sslKeyPath",
        "Custom TLS private key path for the active provider (write-only; returns configured status only).",
        true,
    ),
    rw_leaf(
        "/tunnel/providerConfigs",
        "/tunnel",
        "providerConfigs",
        "Per-provider tunnel configuration map (tunnelApiKey & sslKeyPath are always redacted on read).",
        false,
        true,
        ValueValidator::ProviderConfigsMap,
        schema_provider_configs,
    ),
    branch(
        "/tunnel/providers",
        Some("/tunnel"),
        NodePermission::Ro,
        "Per-provider tunnel configuration branches.",
    ),
    // /actions
    branch(
        "/actions",
        Some("/"),
        NodePermission::Action,
        "Executable runtime maintenance and restart actions.",
    ),
    ConfigNode {
        path: "/actions/reload",
        parent: Some("/actions"),
        kind: NodeKind::Leaf,
        permission: NodePermission::Action,
        sensitive: false,
        description: "Hot-reload Pi worker, sync config from disk, or schedule delayed tunnel reload via action=\"reload\" (target: \"pi\" | \"config\" | \"tunnel\" | \"all\").",
        config_key: None,
        provider_mode: None,
        reload_recommended: false,
        restart_recommended: false,
        validator: ValueValidator::None,
        schema_fn: Some(schema_reload_action),
    },
    ConfigNode {
        path: "/actions/restart",
        parent: Some("/actions"),
        kind: NodeKind::Leaf,
        permission: NodePermission::Action,
        sensitive: false,
        description: "Schedule a delayed (250ms) tunnel/server restart via action=\"restart\" (target: \"tunnel\" | \"server\" | \"all\").",
        config_key: None,
        provider_mode: None,
        reload_recommended: false,
        restart_recommended: false,
        validator: ValueValidator::None,
        schema_fn: Some(schema_restart_action),
    },
];

const PROVIDER_NODES: [[ConfigNode; 12]; 5] = [
    provider_group!(
        "cloudflare-named",
        "/tunnel/providers/cloudflare-named",
        "Cloudflare Named Tunnel",
        ValueValidator::NonEmptyString,
        schema_cf_config_path_required
    ),
    provider_group!(
        "cloudflare-quick",
        "/tunnel/providers/cloudflare-quick",
        "Cloudflare Quick Tunnel",
        ValueValidator::String,
        schema_string
    ),
    provider_group!(
        "tailscale-funnel",
        "/tunnel/providers/tailscale-funnel",
        "Tailscale Funnel",
        ValueValidator::String,
        schema_string
    ),
    provider_group!(
        "openai",
        "/tunnel/providers/openai",
        "OpenAI Secure Tunnel",
        ValueValidator::String,
        schema_string
    ),
    provider_group!(
        "custom",
        "/tunnel/providers/custom",
        "Custom Endpoint",
        ValueValidator::String,
        schema_string
    ),
];

fn all_nodes() -> impl Iterator<Item = &'static ConfigNode> {
    NODES.iter().chain(PROVIDER_NODES.iter().flatten())
}

pub fn normalize_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    let stripped = trimmed.trim_end_matches('/');
    let canonical = if stripped.is_empty() {
        "/".to_string()
    } else if stripped.starts_with('/') {
        stripped.to_string()
    } else {
        format!("/{stripped}")
    };

    match canonical.as_str() {
        "/security/tunnelMode" => "/tunnel/mode".to_string(),
        "/security/tunnelId" => "/tunnel/tunnelId".to_string(),
        "/security/tunnelApiKey" => "/tunnel/tunnelApiKey".to_string(),
        "/security/binaryPath" => "/tunnel/binaryPath".to_string(),
        "/security/cfConfigPath" => "/tunnel/cfConfigPath".to_string(),
        "/security/sslCertPath" => "/tunnel/sslCertPath".to_string(),
        "/security/sslKeyPath" => "/tunnel/sslKeyPath".to_string(),
        _ => canonical,
    }
}

pub fn find_node(path: &str) -> Option<&'static ConfigNode> {
    let normalized = normalize_path(path);
    all_nodes().find(|node| node.path == normalized)
}

pub fn redact_log_value(path: &str, value: Value) -> Value {
    let normalized = normalize_path(path);
    if normalized == "/tunnel/providerConfigs" {
        return redact_provider_configs(&value);
    }
    if find_node(&normalized).is_some_and(|node| node.sensitive) {
        return Value::String("[REDACTED]".into());
    }
    value
}

fn children_of(parent_path: &str) -> Vec<&'static ConfigNode> {
    all_nodes()
        .filter(|node| node.parent == Some(parent_path))
        .collect()
}

fn unknown_path_error(path: &str) -> String {
    format!("Unknown config path '{path}'. Call action='tree' with path='/' to inspect available branches.")
}

fn is_secret_configured_value(val: Option<&Value>, key: &str) -> bool {
    val.and_then(Value::as_str)
        .map(str::trim)
        .is_some_and(|s| {
            !s.is_empty() && !(matches!(key, "adminSecret" | "oauthClientSecret") && s == "keyring")
        })
}

fn is_secret_configured(effective: &Value, key: &str, provider_mode: Option<&str>) -> bool {
    let val = if let Some(mode) = provider_mode {
        effective.pointer(&format!("/providerConfigs/{mode}/{key}"))
    } else {
        effective.get(key)
    };
    is_secret_configured_value(val, key)
}

pub fn redact_provider_configs(raw: &Value) -> Value {
    let Some(providers) = raw.as_object() else {
        return json!({});
    };
    let mut out = Map::new();
    for (mode, entry) in providers {
        if let Some(fields) = entry.as_object() {
            let mut clean = Map::new();
            for (k, v) in fields {
                if k == "tunnelApiKey" || k == "sslKeyPath" {
                    clean.insert(
                        k.clone(),
                        json!({"configured": is_secret_configured_value(Some(v), k)}),
                    );
                } else {
                    clean.insert(k.clone(), v.clone());
                }
            }
            out.insert(mode.clone(), Value::Object(clean));
        } else {
            out.insert(mode.clone(), entry.clone());
        }
    }
    Value::Object(out)
}

fn read_node_value(node: &ConfigNode, ctx: &RuntimeContext<'_>) -> Value {
    match node.path {
        "/runtime/mode" => {
            let mode = if ctx.pi.active {
                if ctx.pi.codemode_mode == "only" {
                    "pi-codemode-only"
                } else {
                    "pi-hybrid"
                }
            } else {
                "core"
            };
            Value::String(mode.to_string())
        }
        "/runtime/running" => Value::Bool(ctx.running),
        "/runtime/configPath" => Value::String(ctx.config_path.to_string_lossy().to_string()),
        "/runtime/pi" => serde_json::to_value(ctx.pi).unwrap_or(Value::Null),
        "/runtime/oauth" => ctx.oauth_summary.clone(),
        "/runtime/killSwitch" => Value::Bool(ctx.kill_switch),
        "/runtime/securityProfile" => Value::String(ctx.security_profile.to_string()),
        "/security/mountedFolders" => ctx
            .effective_config
            .get("mountedFolders")
            .cloned()
            .unwrap_or_else(|| json!([])),
        "/security/protectSensitivePaths" => ctx
            .effective_config
            .get("protectSensitivePaths")
            .cloned()
            .unwrap_or(Value::Bool(false)),
        "/security/cimdAllowedHosts" => ctx
            .effective_config
            .get("cimdAllowedHosts")
            .cloned()
            .unwrap_or_else(|| json!([])),
        "/actions/reload" => json!({
            "action": "reload",
            "targets": ["pi", "config", "tunnel", "all"],
            "defaultTarget": "pi"
        }),
        "/actions/restart" => json!({
            "action": "restart",
            "targets": ["tunnel", "server", "all"],
            "defaultTarget": "all"
        }),
        _ => {
            let Some(key) = node.config_key else {
                return Value::Null;
            };
            if node.sensitive {
                return json!({
                    "configured": is_secret_configured(ctx.effective_config, key, node.provider_mode)
                });
            }
            if let Some(mode) = node.provider_mode {
                let raw = ctx
                    .effective_config
                    .pointer(&format!("/providerConfigs/{mode}/{key}"))
                    .cloned()
                    .unwrap_or(Value::Null);
                if key == "mcpUrl" {
                    if let Some(text) = raw.as_str() {
                        return Value::String(http_logger::redact_sensitive_text(text));
                    }
                }
                return raw;
            }
            if key == "providerConfigs" {
                return redact_provider_configs(
                    ctx.effective_config
                        .get("providerConfigs")
                        .unwrap_or(&Value::Null),
                );
            }
            if key == "mcpUrl" {
                let raw = ctx
                    .effective_config
                    .get("mcpUrl")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                return Value::String(http_logger::redact_sensitive_text(raw));
            }
            if key == "piSkillsBridge" {
                return Value::Bool(
                    ctx.effective_config
                        .get("piSkillsBridge")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                );
            }
            ctx.effective_config
                .get(key)
                .cloned()
                .unwrap_or(Value::Null)
        }
    }
}

fn tree_child_entry(node: &ConfigNode) -> Value {
    let mut obj = json!({
        "path": node.path,
        "kind": node.kind,
        "permission": node.permission,
        "description": node.description,
    });
    if node.sensitive {
        obj["sensitive"] = Value::Bool(true);
    }
    obj
}

fn effective_node_schema(node: &ConfigNode, ctx: &RuntimeContext<'_>) -> Value {
    if node.path == "/tunnel/cfConfigPath"
        && ctx
            .effective_config
            .get("tunnelMode")
            .and_then(Value::as_str)
            .unwrap_or("cloudflare-named")
            == "cloudflare-named"
    {
        return schema_cf_config_path_required();
    }
    node.schema_fn.map(|f| f()).unwrap_or_else(|| json!({}))
}

fn leaf_detail_entry(node: &ConfigNode, ctx: &RuntimeContext<'_>) -> Value {
    let mut obj = json!({
        "path": node.path,
        "kind": node.kind,
        "permission": node.permission,
        "sensitive": node.sensitive,
        "description": node.description,
        "value": read_node_value(node, ctx),
        "schema": effective_node_schema(node, ctx),
    });
    if matches!(node.permission, NodePermission::Rw | NodePermission::Wo) {
        obj["reloadRecommended"] = Value::Bool(node.reload_recommended);
        obj["restartRecommended"] = Value::Bool(node.restart_recommended);
    }
    obj
}

pub fn execute_tree(path: Option<&str>) -> Result<Value, String> {
    let normalized = normalize_path(path.unwrap_or("/"));
    let node = find_node(&normalized).ok_or_else(|| unknown_path_error(&normalized))?;
    let children = children_of(node.path)
        .into_iter()
        .map(tree_child_entry)
        .collect::<Vec<_>>();
    let mut result = json!({
        "path": node.path,
        "kind": node.kind,
        "permission": node.permission,
        "description": node.description,
        "children": children,
    });
    if node.sensitive {
        result["sensitive"] = Value::Bool(true);
    }
    if node.kind == NodeKind::Leaf {
        result["hint"] = Value::String(
            "Leaf node: call action='get' with this path to read its current value and schema."
                .into(),
        );
    }
    Ok(result)
}

pub fn execute_get(path: Option<&str>, ctx: &RuntimeContext<'_>) -> Result<Value, String> {
    let raw_path = path
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing required 'path' parameter for action='get'.".to_string())?;
    let normalized = normalize_path(raw_path);
    let node = find_node(&normalized).ok_or_else(|| unknown_path_error(&normalized))?;

    if node.path == "/" {
        let branches = children_of("/")
            .into_iter()
            .map(|child| {
                json!({
                    "path": child.path,
                    "kind": child.kind,
                    "permission": child.permission,
                    "description": child.description,
                    "childCount": children_of(child.path).len(),
                })
            })
            .collect::<Vec<_>>();
        return Ok(json!({
            "path": "/",
            "kind": NodeKind::Branch,
            "permission": NodePermission::Ro,
            "description": node.description,
            "branches": branches,
            "hint": "Drill down with action='get' or action='tree' on a specific branch or leaf path (e.g. '/runtime', '/mcp', '/pi/enabled', '/security', '/tunnel') to read values and schemas.",
        }));
    }

    if node.kind == NodeKind::Branch {
        let children = children_of(node.path)
            .into_iter()
            .map(|child| {
                if child.kind == NodeKind::Branch {
                    let mut entry = tree_child_entry(child);
                    entry["childCount"] = json!(children_of(child.path).len());
                    entry
                } else {
                    leaf_detail_entry(child, ctx)
                }
            })
            .collect::<Vec<_>>();
        return Ok(json!({
            "path": node.path,
            "kind": node.kind,
            "permission": node.permission,
            "description": node.description,
            "children": children,
        }));
    }

    Ok(leaf_detail_entry(node, ctx))
}

fn validate_by_kind(
    path: &str,
    validator: ValueValidator,
    schema: &Value,
    value: &Value,
) -> Result<Value, String> {
    let schema_str = serde_json::to_string(schema).unwrap_or_else(|_| "{}".into());

    match validator {
        ValueValidator::None => Err(format!(
            "Node '{path}' does not accept configuration values."
        )),
        ValueValidator::Boolean => value.as_bool().map(Value::Bool).ok_or_else(|| {
            format!("Invalid value for '{path}': expected boolean. Expected schema: {schema_str}")
        }),
        ValueValidator::String => value
            .as_str()
            .map(|s| Value::String(s.to_string()))
            .ok_or_else(|| {
                format!(
                    "Invalid value for '{path}': expected string. Expected schema: {schema_str}"
                )
            }),
        ValueValidator::NonEmptyString => {
            let Some(text) = value.as_str() else {
                return Err(format!(
                    "Invalid value for '{path}': expected non-empty string. Expected schema: {schema_str}"
                ));
            };
            if text.trim().is_empty() {
                return Err(format!(
                    "Invalid value for '{path}': string cannot be empty. Expected schema: {schema_str}"
                ));
            }
            Ok(Value::String(text.to_string()))
        }
        ValueValidator::HostString => {
            let Some(text) = value.as_str() else {
                return Err(format!(
                    "Invalid value for '{path}': expected host string. Expected schema: {schema_str}"
                ));
            };
            let trimmed = text.trim();
            if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
                return Err(format!(
                    "Invalid listenHost '{text}' for '{path}': must be a non-empty host without whitespace. Expected schema: {schema_str}"
                ));
            }
            Ok(Value::String(trimmed.to_string()))
        }
        ValueValidator::PortU16 => {
            let Some(port) = value.as_u64() else {
                return Err(format!(
                    "Invalid value for '{path}': expected integer port (1..=65535). Expected schema: {schema_str}"
                ));
            };
            if !(1..=65535).contains(&port) {
                return Err(format!(
                    "Invalid port {port} for '{path}': must be between 1 and 65535. Expected schema: {schema_str}"
                ));
            }
            Ok(json!(port))
        }
        ValueValidator::FunnelPort => {
            let Some(port) = value.as_u64() else {
                return Err(format!(
                    "Invalid value for '{path}': expected integer Funnel port (443, 8443, or 10000). Expected schema: {schema_str}"
                ));
            };
            if !matches!(port, 443 | 8443 | 10000) {
                return Err(format!(
                    "Invalid funnelPort {port} for '{path}': allowed values are 443, 8443, or 10000. Expected schema: {schema_str}"
                ));
            }
            Ok(json!(port))
        }
        ValueValidator::McpPath => {
            let Some(text) = value.as_str() else {
                return Err(format!(
                    "Invalid value for '{path}': expected path string starting with '/'. Expected schema: {schema_str}"
                ));
            };
            if !text.starts_with('/') || text.chars().any(char::is_whitespace) {
                return Err(format!(
                    "Invalid mcpPath '{text}' for '{path}': must start with '/' and contain no whitespace. Expected schema: {schema_str}"
                ));
            }
            Ok(Value::String(text.to_string()))
        }
        ValueValidator::TokenValidity => {
            let Some(text) = value.as_str() else {
                return Err(format!(
                    "Invalid value for '{path}': expected duration string (e.g. '24h', '30m', '7d'). Expected schema: {schema_str}"
                ));
            };
            let trimmed = text.trim().to_ascii_lowercase();
            let digits = trimmed
                .strip_suffix(['s', 'm', 'h', 'd'])
                .unwrap_or(trimmed.as_str());
            if digits.is_empty() || digits.parse::<u64>().ok().filter(|n| *n > 0).is_none() {
                return Err(format!(
                    "Invalid tokenValidity '{text}' for '{path}': expected positive number with optional unit s/m/h/d (e.g. '24h'). Expected schema: {schema_str}"
                ));
            }
            Ok(Value::String(trimmed))
        }
        ValueValidator::Enum(allowed) => {
            let Some(text) = value.as_str() else {
                return Err(format!(
                    "Invalid value for '{path}': expected string enum {allowed:?}. Expected schema: {schema_str}"
                ));
            };
            if allowed.contains(&text) {
                Ok(Value::String(text.to_string()))
            } else {
                Err(format!(
                    "Invalid value '{text}' for '{path}': expected one of {allowed:?}. Expected schema: {schema_str}"
                ))
            }
        }
        ValueValidator::CoreToolsArray => {
            let Some(items) = value.as_array() else {
                return Err(format!(
                    "Invalid value for '{path}': expected array of core tool names. Expected schema: {schema_str}"
                ));
            };
            let mut deduped = Vec::with_capacity(items.len());
            for item in items {
                let Some(name) = item.as_str() else {
                    return Err(format!(
                        "Invalid entry in '{path}': every tool name must be a string. Expected schema: {schema_str}"
                    ));
                };
                if !CORE_TOOL_CATALOG.contains(&name) {
                    return Err(format!(
                        "Unknown core tool '{name}' in '{path}': allowed values are {CORE_TOOL_CATALOG:?}. Expected schema: {schema_str}"
                    ));
                }
                if !deduped.iter().any(|existing| existing == name) {
                    deduped.push(name.to_string());
                }
            }
            Ok(Value::Array(
                deduped.into_iter().map(Value::String).collect(),
            ))
        }
        ValueValidator::StringArray => {
            let Some(items) = value.as_array() else {
                return Err(format!(
                    "Invalid value for '{path}': expected array of strings. Expected schema: {schema_str}"
                ));
            };
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(format!(
                        "Invalid entry in '{path}': every element must be a string. Expected schema: {schema_str}"
                    ));
                };
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return Err(format!(
                        "Invalid empty entry in '{path}': entries must be non-empty strings. Expected schema: {schema_str}"
                    ));
                }
                if !out.iter().any(|existing| existing == trimmed) {
                    out.push(trimmed.to_string());
                }
            }
            Ok(Value::Array(out.into_iter().map(Value::String).collect()))
        }
        ValueValidator::ProviderConfigsMap => {
            let Some(providers) = value.as_object() else {
                return Err(format!(
                    "Invalid value for '{path}': expected object keyed by provider mode ({PROVIDER_MODES:?}). Expected schema: {schema_str}"
                ));
            };
            if providers.is_empty() {
                return Err(format!(
                    "Invalid value for '{path}': provide at least one provider mode ({PROVIDER_MODES:?})."
                ));
            }
            let mut validated_providers = Map::new();
            for (mode, entry) in providers {
                if !PROVIDER_MODES.contains(&mode.as_str()) {
                    return Err(format!(
                        "Unknown provider mode '{mode}' in '{path}': expected one of {PROVIDER_MODES:?}."
                    ));
                }
                let Some(fields) = entry.as_object() else {
                    return Err(format!(
                        "Invalid entry for provider '{mode}' in '{path}': expected object."
                    ));
                };
                let mut validated_fields = Map::new();
                for (field_name, field_val) in fields {
                    let (validator, field_schema) = match field_name.as_str() {
                        "mcpUrl" => (ValueValidator::NonEmptyString, schema_non_empty_string()),
                        "mcpPath" => (ValueValidator::McpPath, schema_mcp_path()),
                        "cfConfigPath" => {
                            if mode == "cloudflare-named" {
                                (
                                    ValueValidator::NonEmptyString,
                                    schema_cf_config_path_required(),
                                )
                            } else {
                                (ValueValidator::String, schema_string())
                            }
                        }
                        "tunnelId" | "tunnelApiKey" | "binaryPath" | "sslCertPath"
                        | "sslKeyPath" => (ValueValidator::String, schema_string()),
                        "listenHost" => (ValueValidator::HostString, schema_non_empty_string()),
                        "listenPort" => (ValueValidator::PortU16, schema_port()),
                        "funnelPort" => (ValueValidator::FunnelPort, schema_funnel_port()),
                        other => {
                            return Err(format!(
                                "Unknown provider field '{other}' for '{mode}' in '{path}'."
                            ));
                        }
                    };
                    let field_path = format!("/tunnel/providers/{mode}/{field_name}");
                    let checked =
                        validate_by_kind(&field_path, validator, &field_schema, field_val)?;
                    validated_fields.insert(field_name.clone(), checked);
                }
                validated_providers.insert(mode.clone(), Value::Object(validated_fields));
            }
            Ok(Value::Object(validated_providers))
        }
    }
}

pub fn prepare_set(
    path: Option<&str>,
    value: Option<&Value>,
    ctx: &RuntimeContext<'_>,
) -> Result<PreparedSet, String> {
    let raw_path = path
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing required 'path' parameter for action='set'.".to_string())?;
    let normalized = normalize_path(raw_path);
    let node = find_node(&normalized).ok_or_else(|| unknown_path_error(&normalized))?;

    if node.kind == NodeKind::Branch {
        return Err(format!(
            "Cannot set branch path '{}'. Specify a writable leaf path.",
            node.path
        ));
    }

    match node.permission {
        NodePermission::Ro => {
            return Err(format!("Write rejected: '{}' is read-only.", node.path));
        }
        NodePermission::Action => {
            return Err(format!(
                "Write rejected: '{}' is an executable action, not a configurable field. Call the action directly instead.",
                node.path
            ));
        }
        NodePermission::Rw | NodePermission::Wo => {}
    }

    let raw_value = value
        .ok_or_else(|| format!("Missing required 'value' parameter for set '{}'.", node.path))?;
    let active_tunnel_mode = ctx
        .effective_config
        .get("tunnelMode")
        .and_then(Value::as_str)
        .unwrap_or("cloudflare-named");
    let (validator, schema) = if node.path == "/tunnel/cfConfigPath"
        && active_tunnel_mode == "cloudflare-named"
    {
        (
            ValueValidator::NonEmptyString,
            schema_cf_config_path_required(),
        )
    } else {
        (node.validator, effective_node_schema(node, ctx))
    };
    let validated = validate_by_kind(node.path, validator, &schema, raw_value)?;
    let config_key = node
        .config_key
        .ok_or_else(|| format!("Internal error: node '{}' has no config key.", node.path))?;

    let write_only = node.permission == NodePermission::Wo;
    let previous_configured = if write_only {
        is_secret_configured(ctx.effective_config, config_key, node.provider_mode)
    } else {
        false
    };
    let configured = if write_only {
        is_secret_configured_value(Some(&validated), config_key)
    } else {
        false
    };

    let previous_value = if write_only {
        Value::Null
    } else {
        read_node_value(node, ctx)
    };
    let display_value = if write_only {
        Value::Null
    } else if config_key == "providerConfigs" {
        redact_provider_configs(&validated)
    } else {
        validated.clone()
    };

    Ok(PreparedSet {
        path: node.path.to_string(),
        config_key,
        provider_mode: node.provider_mode,
        write_only,
        previous_value,
        new_value: validated,
        display_value,
        previous_configured,
        configured,
        reload_recommended: node.reload_recommended,
        restart_recommended: node.restart_recommended,
    })
}

pub fn apply_set_to_config(mut current: Value, prepared: &PreparedSet) -> Value {
    if let Some(mode) = prepared.provider_mode {
        return config::update_provider(
            current,
            mode,
            &json!({ prepared.config_key: prepared.new_value.clone() }),
        );
    }

    if prepared.config_key == "providerConfigs" {
        if let Some(providers) = prepared.new_value.as_object() {
            for (mode, fields) in providers {
                current = config::update_provider(current, mode, fields);
            }
        }
        return current;
    }

    if matches!(prepared.config_key, "adminSecret" | "oauthClientSecret") {
        let trimmed = prepared
            .new_value
            .as_str()
            .map(str::trim)
            .unwrap_or_default();
        if let Some(root) = current.as_object_mut() {
            if trimmed.is_empty() {
                root.remove(prepared.config_key);
            } else {
                root.insert(
                    prepared.config_key.to_string(),
                    prepared.new_value.clone(),
                );
            }
        }
        return current;
    }

    config::update(
        current,
        &json!({ prepared.config_key: prepared.new_value.clone() }),
    )
}

pub fn set_result_json(prepared: &PreparedSet, dry_run: bool) -> Value {
    if prepared.write_only {
        return json!({
            "path": prepared.path,
            "dryRun": dry_run,
            "applied": !dry_run,
            "valid": true,
            "previousConfigured": prepared.previous_configured,
            "configured": prepared.configured,
            "restartRecommended": prepared.restart_recommended,
        });
    }
    json!({
        "path": prepared.path,
        "dryRun": dry_run,
        "applied": !dry_run,
        "valid": true,
        "previousValue": prepared.previous_value,
        "value": prepared.display_value,
        "reloadRecommended": prepared.reload_recommended,
        "restartRecommended": prepared.restart_recommended,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn test_ctx<'a>(
        effective: &'a Value,
        pi: &'a PiSnapshot,
        path: &'a Path,
        oauth: &'a Value,
    ) -> RuntimeContext<'a> {
        RuntimeContext {
            running: true,
            kill_switch: false,
            security_profile: "standard",
            config_path: path,
            effective_config: effective,
            pi,
            oauth_summary: oauth,
        }
    }

    #[test]
    fn tree_returns_compact_single_level_without_dumping_config_or_schemas() {
        let root_tree = execute_tree(None).expect("root tree");
        assert_eq!(root_tree["path"], "/");
        assert_eq!(root_tree["kind"], "branch");
        let children = root_tree["children"].as_array().expect("children");
        assert_eq!(children.len(), 8);
        assert!(children.iter().any(|c| c["path"] == "/tunnel"));
        for child in children {
            assert!(child.get("value").is_none());
            assert!(child.get("schema").is_none());
        }

        let sec_tree = execute_tree(Some("/security")).expect("security branch tree");
        let sec_children = sec_tree["children"].as_array().expect("sec children");
        assert!(sec_children
            .iter()
            .any(|c| c["path"] == "/security/adminSecret"
                && c["permission"] == "wo"
                && c["sensitive"] == true));
        assert!(sec_children
            .iter()
            .any(|c| c["path"] == "/security/fsRoot" && c["permission"] == "rw"));
        for child in sec_children {
            assert!(child.get("value").is_none());
            assert!(child.get("schema").is_none());
        }
    }

    #[test]
    fn get_redacts_secrets_and_provider_configs_and_oauth_tokens() {
        let mut cfg = config::effective(&config::default_config(), None);
        if let Some(obj) = cfg.as_object_mut() {
            obj.insert("adminSecret".into(), json!("super-secret-admin"));
            obj.insert("oauthClientSecret".into(), json!("super-secret-oauth"));
            obj.insert("tunnelApiKey".into(), json!("sk-tunnel-secret-key"));
            obj.insert("sslKeyPath".into(), json!("/etc/ssl/private/aura.key"));
            obj.insert("mcpPath".into(), json!("/deadbeef/mcp"));
            obj.insert(
                "mcpUrl".into(),
                json!("https://mcp.example.com/deadbeef/mcp"),
            );
            obj["providerConfigs"]["openai"]["tunnelApiKey"] = json!("openai-tunnel-secret");
            obj["providerConfigs"]["custom"]["sslKeyPath"] = json!("/custom/private.key");
        }
        let pi = PiSnapshot::default();
        let path = PathBuf::from("/tmp/aura-config.json");
        let oauth = json!({
            "activeTokenCount": 1,
            "sessions": [{"clientId": "gemini", "issuedAt": 12345, "duration": "24h"}]
        });
        let ctx = test_ctx(&cfg, &pi, &path, &oauth);

        let root_get = execute_get(Some("/"), &ctx).expect("get root");
        assert!(root_get.get("branches").is_some());
        assert!(root_get.get("hint").is_some());

        let sec_get = execute_get(Some("/security"), &ctx).expect("get security");
        let sec_str = serde_json::to_string(&sec_get).unwrap();
        assert!(!sec_str.contains("super-secret-admin"));
        assert!(!sec_str.contains("super-secret-oauth"));

        let tunnel_get = execute_get(Some("/tunnel"), &ctx).expect("get tunnel");
        let tunnel_str = serde_json::to_string(&tunnel_get).unwrap();
        assert!(!tunnel_str.contains("sk-tunnel-secret-key"));
        assert!(!tunnel_str.contains("/etc/ssl/private/aura.key"));
        assert!(!tunnel_str.contains("openai-tunnel-secret"));
        assert!(!tunnel_str.contains("/custom/private.key"));

        let pc_get = execute_get(Some("/tunnel/providerConfigs"), &ctx).expect("get providerConfigs");
        assert_eq!(
            pc_get["value"]["openai"]["tunnelApiKey"],
            json!({"configured": true})
        );
        assert_eq!(
            pc_get["value"]["custom"]["sslKeyPath"],
            json!({"configured": true})
        );

        let oauth_get = execute_get(Some("/runtime/oauth"), &ctx).expect("get oauth");
        assert_eq!(oauth_get["value"]["activeTokenCount"], 1);
    }

    #[test]
    fn writable_security_and_tunnel_fields_validate_and_wo_secrets_never_echo() {
        let mut cfg = config::effective(&config::default_config(), None);
        cfg["adminSecret"] = json!("existing-admin-secret");
        let pi = PiSnapshot::default();
        let path = PathBuf::from("/tmp/aura-config.json");
        let oauth = json!({"activeTokenCount": 0, "sessions": []});
        let ctx = test_ctx(&cfg, &pi, &path, &oauth);

        // Security guardrails are now writable
        let fs_root = prepare_set(Some("/security/fsRoot"), Some(&json!("~/workspace")), &ctx)
            .expect("fsRoot is rw");
        assert_eq!(fs_root.new_value, "~/workspace");
        assert!(fs_root.reload_recommended);

        let shell_pol =
            prepare_set(Some("/security/shellPolicy"), Some(&json!("allowlist")), &ctx)
                .expect("shellPolicy is rw");
        assert_eq!(shell_pol.new_value, "allowlist");
        assert!(prepare_set(Some("/security/shellPolicy"), Some(&json!("invalid")), &ctx).is_err());

        let allowlist = prepare_set(
            Some("/security/shellAllowlist"),
            Some(&json!(["git", "cargo"])),
            &ctx,
        )
        .expect("shellAllowlist is rw");
        assert_eq!(allowlist.new_value, json!(["git", "cargo"]));

        // Tunnel / connection fields are writable with strict validation
        assert!(prepare_set(Some("/mcp/listenPort"), Some(&json!(0)), &ctx).is_err());
        assert!(prepare_set(Some("/mcp/listenPort"), Some(&json!(70000)), &ctx).is_err());
        let port =
            prepare_set(Some("/mcp/listenPort"), Some(&json!(8080)), &ctx).expect("valid port");
        assert!(port.restart_recommended);

        assert!(prepare_set(Some("/mcp/mcpPath"), Some(&json!("no-leading-slash")), &ctx).is_err());
        assert!(prepare_set(Some("/mcp/mcpPath"), Some(&json!("/has space")), &ctx).is_err());
        let mcp_path =
            prepare_set(Some("/mcp/mcpPath"), Some(&json!("/custom/mcp")), &ctx).expect("valid mcpPath");
        assert!(mcp_path.restart_recommended);

        let mode =
            prepare_set(Some("/tunnel/mode"), Some(&json!("openai")), &ctx).expect("valid tunnelMode");
        assert!(mode.restart_recommended);
        assert!(prepare_set(Some("/tunnel/mode"), Some(&json!("ngrok")), &ctx).is_err());

        // Write-only secret set returns configured status only, never plaintext
        let set_secret = prepare_set(
            Some("/security/adminSecret"),
            Some(&json!("new-top-secret-pw")),
            &ctx,
        )
        .expect("adminSecret wo");
        let res_json = set_result_json(&set_secret, false);
        let res_text = serde_json::to_string(&res_json).unwrap();
        assert!(!res_text.contains("new-top-secret-pw"));
        assert!(!res_text.contains("existing-admin-secret"));
        assert_eq!(res_json["previousConfigured"], true);
        assert_eq!(res_json["configured"], true);
        assert_eq!(res_json["restartRecommended"], true);

        // Clearing secret with empty string updates configured -> false
        let clear_secret =
            prepare_set(Some("/security/adminSecret"), Some(&json!("")), &ctx).expect("clear secret");
        let clear_json = set_result_json(&clear_secret, false);
        assert_eq!(clear_json["previousConfigured"], true);
        assert_eq!(clear_json["configured"], false);
        let updated = apply_set_to_config(config::default_config(), &clear_secret);
        assert!(updated.get("adminSecret").is_none());

        // providerConfigs set redacts nested tunnelApiKey & sslKeyPath
        let set_pc = prepare_set(
            Some("/tunnel/providerConfigs"),
            Some(&json!({
                "openai": {
                    "listenPort": 4567,
                    "tunnelApiKey": "secret-openai-key"
                }
            })),
            &ctx,
        )
        .expect("providerConfigs set");
        let pc_res = set_result_json(&set_pc, false);
        let pc_res_str = serde_json::to_string(&pc_res).unwrap();
        assert!(!pc_res_str.contains("secret-openai-key"));
        assert_eq!(
            pc_res["value"]["openai"]["tunnelApiKey"],
            json!({"configured": true})
        );
        assert_eq!(pc_res["value"]["openai"]["listenPort"], 4567);
    }

    #[test]
    fn reload_and_restart_targets_validate_cleanly() {
        assert_eq!(ReloadTarget::parse(None).unwrap(), ReloadTarget::Pi);
        assert_eq!(ReloadTarget::parse(Some("tunnel")).unwrap(), ReloadTarget::Tunnel);
        assert_eq!(ReloadTarget::parse(Some("config")).unwrap(), ReloadTarget::Config);
        assert_eq!(ReloadTarget::parse(Some("all")).unwrap(), ReloadTarget::All);
        assert!(ReloadTarget::parse(Some("invalid")).is_err());

        assert_eq!(RestartTarget::parse(None).unwrap(), RestartTarget::All);
        assert_eq!(RestartTarget::parse(Some("tunnel")).unwrap(), RestartTarget::Tunnel);
        assert_eq!(RestartTarget::parse(Some("server")).unwrap(), RestartTarget::Server);
        assert!(RestartTarget::parse(Some("invalid")).is_err());
    }

    #[test]
    fn cf_config_path_required_only_in_cloudflare_named_mode() {
        let mut cfg = config::effective(&config::default_config(), None);
        let pi = PiSnapshot::default();
        let path = PathBuf::from("/tmp/aura-config.json");
        let oauth = json!({"activeTokenCount": 0, "sessions": []});

        // 1. Provider-specific path: /tunnel/providers/cloudflare-named/cfConfigPath rejects "" & whitespace
        {
            let ctx = test_ctx(&cfg, &pi, &path, &oauth);
            let err_empty = prepare_set(
                Some("/tunnel/providers/cloudflare-named/cfConfigPath"),
                Some(&json!("")),
                &ctx,
            )
            .expect_err("cloudflare-named cfConfigPath must reject empty string");
            assert!(err_empty.contains("cannot be empty"));

            let err_ws = prepare_set(
                Some("/tunnel/providers/cloudflare-named/cfConfigPath"),
                Some(&json!("   ")),
                &ctx,
            )
            .expect_err("cloudflare-named cfConfigPath must reject whitespace");
            assert!(err_ws.contains("cannot be empty"));

            let valid = prepare_set(
                Some("/tunnel/providers/cloudflare-named/cfConfigPath"),
                Some(&json!("~/.cloudflared/config.yml")),
                &ctx,
            )
            .expect("valid cloudflare-named cfConfigPath should succeed");
            assert_eq!(valid.new_value, "~/.cloudflared/config.yml");
        }

        // 2. Non-cloudflare-named provider paths still accept ""
        {
            let ctx = test_ctx(&cfg, &pi, &path, &oauth);
            for mode in ["cloudflare-quick", "openai", "custom"] {
                let node_path = format!("/tunnel/providers/{mode}/cfConfigPath");
                let cleared = prepare_set(Some(&node_path), Some(&json!("")), &ctx)
                    .unwrap_or_else(|e| panic!("{node_path} should allow empty string: {e}"));
                assert_eq!(cleared.new_value, "");
            }
        }

        // 3. Active /tunnel/cfConfigPath (and legacy /security/cfConfigPath) enforces non-empty when tunnelMode == "cloudflare-named"
        {
            cfg["tunnelMode"] = json!("cloudflare-named");
            let ctx = test_ctx(&cfg, &pi, &path, &oauth);
            let active_get = execute_get(Some("/tunnel/cfConfigPath"), &ctx).expect("get active cfConfigPath");
            assert_eq!(active_get["schema"]["minLength"], 1);

            assert!(prepare_set(Some("/tunnel/cfConfigPath"), Some(&json!("")), &ctx).is_err());
            assert!(prepare_set(Some("/tunnel/cfConfigPath"), Some(&json!("  \t ")), &ctx).is_err());
            assert!(prepare_set(Some("/security/cfConfigPath"), Some(&json!("")), &ctx).is_err());

            let valid = prepare_set(
                Some("/tunnel/cfConfigPath"),
                Some(&json!("/etc/cloudflared/config.yml")),
                &ctx,
            )
            .expect("valid active cfConfigPath in cloudflare-named mode");
            assert_eq!(valid.new_value, "/etc/cloudflared/config.yml");
        }

        // 4. Active /tunnel/cfConfigPath allows "" when active tunnelMode is non-cloudflare-named
        for mode in ["cloudflare-quick", "openai", "custom"] {
            cfg["tunnelMode"] = json!(mode);
            let ctx = test_ctx(&cfg, &pi, &path, &oauth);
            let cleared = prepare_set(Some("/tunnel/cfConfigPath"), Some(&json!("")), &ctx)
                .unwrap_or_else(|e| panic!("/tunnel/cfConfigPath in {mode} should allow empty: {e}"));
            assert_eq!(cleared.new_value, "");
        }

        // 5. /tunnel/providerConfigs enforces non-empty cfConfigPath for cloudflare-named only
        {
            let ctx = test_ctx(&cfg, &pi, &path, &oauth);
            let err_pc_empty = prepare_set(
                Some("/tunnel/providerConfigs"),
                Some(&json!({
                    "cloudflare-named": { "cfConfigPath": "" }
                })),
                &ctx,
            )
            .expect_err("providerConfigs cloudflare-named empty cfConfigPath must fail");
            assert!(err_pc_empty.contains("cannot be empty"));

            let err_pc_ws = prepare_set(
                Some("/tunnel/providerConfigs"),
                Some(&json!({
                    "cloudflare-named": { "cfConfigPath": "   " }
                })),
                &ctx,
            )
            .expect_err("providerConfigs cloudflare-named whitespace cfConfigPath must fail");
            assert!(err_pc_ws.contains("cannot be empty"));

            let ok_pc = prepare_set(
                Some("/tunnel/providerConfigs"),
                Some(&json!({
                    "cloudflare-named": { "cfConfigPath": "~/.cloudflared/config.yml" },
                    "cloudflare-quick": { "cfConfigPath": "" },
                    "openai": { "cfConfigPath": "" },
                    "custom": { "cfConfigPath": "" }
                })),
                &ctx,
            )
            .expect("providerConfigs valid cloudflare-named + empty non-named should succeed");
            assert_eq!(
                ok_pc.new_value["cloudflare-named"]["cfConfigPath"],
                "~/.cloudflared/config.yml"
            );
            assert_eq!(ok_pc.new_value["cloudflare-quick"]["cfConfigPath"], "");
        }
    }

    #[test]
    fn tailscale_funnel_mode_and_funnel_port_validation() {
        let mut cfg = config::effective(&config::default_config(), Some("tailscale-funnel"));
        let pi = PiSnapshot::default();
        let path = PathBuf::from("/tmp/aura-config.json");
        let oauth = json!({"activeTokenCount": 0, "sessions": []});
        let ctx = test_ctx(&cfg, &pi, &path, &oauth);

        let mode_set = prepare_set(Some("/tunnel/mode"), Some(&json!("tailscale-funnel")), &ctx)
            .expect("tailscale-funnel must be a valid tunnel mode");
        assert_eq!(mode_set.new_value, "tailscale-funnel");
        assert!(mode_set.restart_recommended);

        let ts_tree = execute_tree(Some("/tunnel/providers/tailscale-funnel"))
            .expect("tailscale-funnel provider branch must exist");
        let ts_children = ts_tree["children"].as_array().expect("ts children");
        assert!(ts_children
            .iter()
            .any(|c| c["path"] == "/tunnel/providers/tailscale-funnel/funnelPort"));

        let active_fp = execute_get(Some("/tunnel/funnelPort"), &ctx)
            .expect("active /tunnel/funnelPort leaf must exist");
        assert_eq!(active_fp["value"], 443);
        assert_eq!(active_fp["restartRecommended"], true);

        for valid_port in [443, 8443, 10000] {
            let active_set = prepare_set(Some("/tunnel/funnelPort"), Some(&json!(valid_port)), &ctx)
                .expect("valid active funnelPort");
            assert_eq!(active_set.new_value, valid_port);
            assert!(active_set.restart_recommended);

            let provider_set = prepare_set(
                Some("/tunnel/providers/tailscale-funnel/funnelPort"),
                Some(&json!(valid_port)),
                &ctx,
            )
            .expect("valid provider funnelPort");
            assert_eq!(provider_set.new_value, valid_port);

            let map_set = prepare_set(
                Some("/tunnel/providerConfigs"),
                Some(&json!({
                    "tailscale-funnel": { "funnelPort": valid_port, "cfConfigPath": "" }
                })),
                &ctx,
            )
            .expect("valid providerConfigs funnelPort");
            assert_eq!(map_set.new_value["tailscale-funnel"]["funnelPort"], valid_port);
        }

        for invalid_port in [json!(80), json!(444), json!(8080), json!(0), json!("443"), json!(true)] {
            assert!(
                prepare_set(Some("/tunnel/funnelPort"), Some(&invalid_port), &ctx).is_err(),
                "expected active /tunnel/funnelPort to reject {invalid_port}"
            );
            assert!(
                prepare_set(
                    Some("/tunnel/providers/tailscale-funnel/funnelPort"),
                    Some(&invalid_port),
                    &ctx,
                )
                .is_err(),
                "expected provider funnelPort to reject {invalid_port}"
            );
            assert!(
                prepare_set(
                    Some("/tunnel/providerConfigs"),
                    Some(&json!({ "tailscale-funnel": { "funnelPort": invalid_port } })),
                    &ctx,
                )
                .is_err(),
                "expected providerConfigs funnelPort to reject {invalid_port}"
            );
        }

        // Apply set to config persists funnelPort under tailscale-funnel
        let prepared = prepare_set(
            Some("/tunnel/providers/tailscale-funnel/funnelPort"),
            Some(&json!(8443)),
            &ctx,
        )
        .expect("prepare 8443");
        let applied = apply_set_to_config(config::default_config(), &prepared);
        assert_eq!(
            applied
                .pointer("/providerConfigs/tailscale-funnel/funnelPort")
                .and_then(Value::as_u64),
            Some(8443)
        );
        cfg["tunnelMode"] = json!("tailscale-funnel");
        assert!(prepare_set(Some("/tunnel/cfConfigPath"), Some(&json!("")), &test_ctx(&cfg, &pi, &path, &oauth)).is_ok());
    }
}
