use crate::{
    cimd, config, config_tree,
    pi::PiBridge,
    platform,
    safety::{SafetyControl, SecurityProfile},
    security, skills,
};
use axum::{
    extract::{Form, Json, Query, State},
    http::{
        header::{self, HeaderName},
        HeaderMap, HeaderValue, Method, Request, StatusCode,
    },
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
    Router,
};
use base64::{
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD},
    Engine as _,
};
use rmcp::{
    handler::server::{router::tool::ToolRouter, tool::ToolCallContext, wrapper::Parameters},
    model::{
        CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig, Tool,
        ToolAnnotations,
    },
    schemars, tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    },
    ServerHandler,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    env, fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Child,
    sync::{mpsc, Mutex, RwLock},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;
use tower_http::cors::{AllowOrigin, CorsLayer};
use url::Url;
use uuid::Uuid;

const CHATGPT_CALLBACK: &str = "https://chatgpt.com/connector_platform_oauth_redirect";
const GEMINI_REDIRECT_HOSTS: [&str; 3] = [
    "oauth-redirect.googleusercontent.com",
    "oauth-redirect-sandbox.googleusercontent.com",
    "oauth-redirect-test.googleusercontent.com",
];
const VERTEX_REDIRECT_HOST: &str = "vertexaisearch.cloud.google.com";
const VERTEX_REDIRECT_PATH: &str = "/oauth-redirect";
const REFRESH_TOKEN_TTL_SECONDS: u64 = 30 * 24 * 60 * 60;
const SHELL_TIMEOUT: Duration = Duration::from_secs(120);
const SHELL_OUTPUT_CAP_BYTES: usize = 512 * 1024;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn configured_environment_path(config: &Value) -> Option<&str> {
    config
        .get("environmentPath")
        .and_then(Value::as_str)
        .filter(|path| !path.trim().is_empty())
}

#[cfg(not(target_os = "windows"))]
async fn detect_user_environment_path() -> Result<String, String> {
    let shell = env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                PathBuf::from("/bin/zsh")
            } else {
                PathBuf::from("/bin/sh")
            }
        });
    let mut command = platform::background_tokio_command(&shell);
    command
        .args(["-lic", "printf '\\n__AURA_PATH__=%s\\n' \"$PATH\""])
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(10), command.output())
        .await
        .map_err(|_| format!("Timed out while reading PATH from {}.", shell.display()))?
        .map_err(|error| format!("Failed to start {}: {error}", shell.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("{} exited with {}.", shell.display(), output.status)
        } else {
            format!(
                "{} exited with {}: {stderr}",
                shell.display(),
                output.status
            )
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let path = stdout
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("__AURA_PATH__="))
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("{} did not return PATH.", shell.display()))?;
    if path.trim().is_empty() {
        return Err(format!("{} returned an empty PATH.", shell.display()));
    }
    Ok(path)
}

#[cfg(target_os = "windows")]
async fn detect_user_environment_path() -> Result<String, String> {
    env::var("PATH").map_err(|error| format!("Unable to read PATH: {error}"))
}

async fn ensure_environment_path(
    app: Option<&AppHandle>,
    stored_config: &mut Value,
    config_path: &Path,
) {
    if configured_environment_path(stored_config).is_some() {
        return;
    }
    match detect_user_environment_path().await {
        Ok(path) => {
            if let Some(root) = stored_config.as_object_mut() {
                root.insert("environmentPath".into(), Value::String(path));
            }
            match config::write_to(config_path, stored_config) {
                Ok(()) => {
                    if let Some(app) = app {
                        emit_runtime(app, "info", "Environment PATH auto-detected and saved.");
                    }
                }
                Err(error) => {
                    if let Some(app) = app {
                        emit_runtime(
                            app,
                            "warn",
                            &format!(
                                "Environment PATH was detected but could not be saved: {error}"
                            ),
                        );
                    }
                }
            }
        }
        Err(error) => {
            if let Some(app) = app {
                emit_runtime(
                    app,
                    "warn",
                    &format!("Environment PATH auto-detection failed: {error}"),
                );
            }
        }
    }
}

fn safe_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn valid_redirect_uri(value: &str) -> bool {
    let Ok(parsed) = Url::parse(value.trim()) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.fragment().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str().map(|host| host.to_ascii_lowercase()) else {
        return false;
    };
    match parsed.scheme() {
        "https" => {
            if parsed.port().is_some() {
                return false;
            }
            if host == "chatgpt.com" {
                let canonical = parsed.as_str();
                canonical == CHATGPT_CALLBACK || parsed.path().starts_with("/connector/oauth/")
            } else if host == "claude.ai" || host == "claude.com" {
                parsed.path() == "/api/mcp/auth_callback" || parsed.path().starts_with("/api/mcp/")
            } else if GEMINI_REDIRECT_HOSTS.contains(&host.as_str()) {
                parsed.path().starts_with('/')
            } else if host == VERTEX_REDIRECT_HOST {
                parsed.path() == VERTEX_REDIRECT_PATH
                    || parsed.path().starts_with("/oauth-redirect/")
            } else {
                false
            }
        }
        "http" => matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]" | "::1"),
        _ => false,
    }
}

fn valid_cimd_redirect_uri(value: &str) -> bool {
    let Ok(parsed) = Url::parse(value.trim()) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.fragment().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str().map(|host| host.to_ascii_lowercase()) else {
        return false;
    };
    match parsed.scheme() {
        "https" => {
            host.parse::<std::net::IpAddr>()
                .map(cimd::is_public_ip)
                .unwrap_or(true)
                && host != "localhost"
                && !host.ends_with(".localhost")
        }
        "http" => matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]" | "::1"),
        _ => false,
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn constant_time_secret_match(expected: &str, actual: &str) -> bool {
    let expected_hash = Sha256::digest(expected.as_bytes());
    let actual_hash = Sha256::digest(actual.as_bytes());
    constant_time_eq(expected_hash.as_slice(), actual_hash.as_slice())
}

fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn verify_pkce(verifier: &str, challenge: &str) -> bool {
    if verifier.is_empty() || challenge.is_empty() {
        return false;
    }
    let derived = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    constant_time_eq(derived.as_bytes(), challenge.as_bytes())
}

pub fn save_admin_secret(secret: &str) -> Result<(), String> {
    if secret.is_empty() {
        return Err("Admin password cannot be empty.".into());
    }
    let mut cfg = config::load();
    if let Some(root) = cfg.as_object_mut() {
        root.insert("adminSecret".into(), Value::String(secret.to_string()));
    }
    config::write(&cfg).map_err(|error| error.to_string())
}

fn verify_admin_secret(configured: Option<&str>, input: &str) -> bool {
    #[cfg(test)]
    if let Some(expected) = configured.and_then(|value| value.strip_prefix("test:")) {
        return constant_time_secret_match(expected, input);
    }

    match configured.map(str::trim).filter(|value| !value.is_empty()) {
        None | Some("keyring") => false,
        Some(stored) => constant_time_secret_match(stored, input),
    }
}

fn verify_oauth_client_secret(configured: Option<&str>, input: &str) -> bool {
    #[cfg(test)]
    if let Some(expected) = configured.and_then(|value| value.strip_prefix("test:")) {
        return constant_time_secret_match(expected, input);
    }

    match configured.map(str::trim).filter(|value| !value.is_empty()) {
        None | Some("keyring") => false,
        Some(stored) => constant_time_secret_match(stored, input),
    }
}

fn parse_token_validity_seconds(raw: &str) -> u64 {
    const MIN_SECONDS: u64 = 5 * 60;
    const MAX_SECONDS: u64 = 365 * 24 * 60 * 60;
    let raw = raw.trim().to_ascii_lowercase();
    let (number, multiplier) = if let Some(value) = raw.strip_suffix('m') {
        (value, 60_u64)
    } else if let Some(value) = raw.strip_suffix('h') {
        (value, 60 * 60)
    } else if let Some(value) = raw.strip_suffix('d') {
        (value, 24 * 60 * 60)
    } else {
        (raw.as_str(), 1)
    };
    number
        .parse::<u64>()
        .ok()
        .and_then(|value| value.checked_mul(multiplier))
        .unwrap_or(24 * 60 * 60)
        .clamp(MIN_SECONDS, MAX_SECONDS)
}

fn token_validity_seconds() -> u64 {
    let raw = config::load()
        .get("tokenValidity")
        .and_then(Value::as_str)
        .unwrap_or("24h")
        .to_string();
    parse_token_validity_seconds(&raw)
}

fn format_token_duration(seconds: u64) -> String {
    if seconds % (24 * 60 * 60) == 0 {
        format!("{}d", seconds / (24 * 60 * 60))
    } else if seconds % (60 * 60) == 0 {
        format!("{}h", seconds / (60 * 60))
    } else if seconds % 60 == 0 {
        format!("{}m", seconds / 60)
    } else {
        format!("{seconds}s")
    }
}

fn default_auth_method() -> String {
    "none".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TokenRecord {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "clientId")]
    client_id: String,
    #[serde(rename = "tokenFamily", default)]
    token_family: Option<String>,
    #[serde(rename = "expiresAt", default)]
    expires_at: Option<u64>,
    #[serde(rename = "issuedAt", default)]
    issued_at: Option<u64>,
    #[serde(default)]
    duration: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ClientRecord {
    client_id: String,
    #[serde(default)]
    client_name: String,
    #[serde(default)]
    redirect_uris: Vec<String>,
    #[serde(default = "default_auth_method")]
    token_endpoint_auth_method: String,
    #[serde(default)]
    client_secret_hash: Option<String>,
    #[serde(rename = "createdAt", default)]
    created_at: Option<u64>,
}

const PENDING_DCR_CLIENT_TTL_MS: u64 = 15 * 60 * 1000;

fn prune_expired_auth_data(data: &mut AuthData, now: u64) -> bool {
    let codes_before = data.codes.len();
    data.codes.retain(|_, code| code.expires_at > now);

    data.pairing_codes.retain(|_, expiry| *expiry > now);

    let tokens_before = data.tokens.len();
    data.tokens
        .retain(|_, record| record.expires_at.is_none_or(|expiry| expiry > now));

    let active_client_ids: HashSet<String> = data
        .tokens
        .values()
        .map(|record| record.client_id.clone())
        .chain(data.codes.values().map(|code| code.client_id.clone()))
        .collect();

    let clients_before = data.clients.len();
    data.clients.retain(|client_id, client| {
        active_client_ids.contains(client_id)
            || client
                .created_at
                .is_some_and(|created| now.saturating_sub(created) < PENDING_DCR_CLIENT_TTL_MS)
    });

    data.codes.len() != codes_before
        || data.tokens.len() != tokens_before
        || data.clients.len() != clients_before
}

#[derive(Debug, Clone)]
struct AuthCode {
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    expires_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedAuth {
    #[serde(default)]
    tokens: Vec<(String, TokenRecord)>,
    #[serde(default)]
    clients: Vec<(String, ClientRecord)>,
}

#[derive(Debug, Default)]
struct AuthData {
    tokens: HashMap<String, TokenRecord>,
    clients: HashMap<String, ClientRecord>,
    codes: HashMap<String, AuthCode>,
    pairing_codes: HashMap<String, u64>,
}

#[derive(Debug)]
pub struct AuthStore {
    data: RwLock<AuthData>,
    path: PathBuf,
}

impl AuthStore {
    pub fn load_from(path: PathBuf) -> Self {
        let existed = path.exists();
        let persisted = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<PersistedAuth>(&text).ok())
            .unwrap_or_default();
        let mut auth_data = AuthData {
            tokens: persisted.tokens.into_iter().collect(),
            clients: persisted.clients.into_iter().collect(),
            codes: HashMap::new(),
            pairing_codes: HashMap::new(),
        };
        let pruned = prune_expired_auth_data(&mut auth_data, now_ms());
        if existed && pruned {
            let cleaned = PersistedAuth {
                tokens: auth_data
                    .tokens
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                clients: auth_data
                    .clients
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            };
            if let Ok(bytes) = serde_json::to_vec_pretty(&cleaned) {
                let _ = fs::write(&path, bytes);
            }
        }
        Self {
            data: RwLock::new(auth_data),
            path,
        }
    }

    pub fn load() -> Self {
        Self::load_from(config::config_path().with_file_name("aura-tokens.json"))
    }

    async fn persist(&self) -> Result<(), String> {
        let data = self.data.read().await;
        let persisted = PersistedAuth {
            tokens: data
                .tokens
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            clients: data
                .clients
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        };
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        fs::write(
            &self.path,
            serde_json::to_vec_pretty(&persisted).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())
    }

    async fn access_token_valid(&self, token: &str) -> bool {
        let data = self.data.read().await;
        data.tokens
            .get(token)
            .map(|record| {
                record.kind == "access" && record.expires_at.unwrap_or_default() > now_ms()
            })
            .unwrap_or(false)
    }

    async fn issue_tokens(&self, client_id: &str) -> Result<Value, String> {
        self.issue_tokens_for_family(client_id, None).await
    }

    async fn issue_tokens_for_family(
        &self,
        client_id: &str,
        token_family: Option<String>,
    ) -> Result<Value, String> {
        let access_token = format!(
            "mcp_at_{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        );
        let refresh_token = format!(
            "mcp_rt_{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        );
        let token_family = token_family.unwrap_or_else(|| Uuid::new_v4().simple().to_string());
        let expires_in = token_validity_seconds();
        let refresh_ttl_seconds = expires_in.max(REFRESH_TOKEN_TTL_SECONDS);
        let issued_at = now_ms();
        let expires_at = issued_at + expires_in * 1000;
        let refresh_expires_at = issued_at + refresh_ttl_seconds * 1000;
        let duration = format_token_duration(expires_in);
        let refresh_duration = format_token_duration(refresh_ttl_seconds);
        {
            let mut data = self.data.write().await;
            prune_expired_auth_data(&mut data, issued_at);
            data.tokens.insert(
                access_token.clone(),
                TokenRecord {
                    kind: "access".into(),
                    client_id: client_id.into(),
                    token_family: Some(token_family.clone()),
                    expires_at: Some(expires_at),
                    issued_at: Some(issued_at),
                    duration: Some(duration.clone()),
                },
            );
            data.tokens.insert(
                refresh_token.clone(),
                TokenRecord {
                    kind: "refresh".into(),
                    client_id: client_id.into(),
                    token_family: Some(token_family),
                    expires_at: Some(refresh_expires_at),
                    issued_at: Some(issued_at),
                    duration: Some(refresh_duration),
                },
            );
        }
        self.persist().await?;
        Ok(json!({
            "access_token": access_token,
            "token_type": "Bearer",
            "expires_in": expires_in,
            "refresh_token": refresh_token,
            "scope": "mcp"
        }))
    }

    pub async fn active_tokens(&self) -> Vec<Value> {
        let now = now_ms();
        let pruned = {
            let mut data = self.data.write().await;
            prune_expired_auth_data(&mut data, now)
        };
        if pruned {
            let _ = self.persist().await;
        }
        let fallback_duration = token_validity_seconds() * 1000;
        let data = self.data.read().await;
        let mut tokens = data
            .tokens
            .iter()
            .filter_map(|(token, record)| {
                if record.kind != "access" {
                    return None;
                }
                let expires_at = record.expires_at.unwrap_or_default();
                if expires_at <= now {
                    return None;
                }
                Some(json!({
                    "token": token,
                    "client_id": record.client_id,
                    "issuedAt": record.issued_at.unwrap_or_else(|| expires_at.saturating_sub(fallback_duration)),
                    "duration": record.duration.clone().unwrap_or_else(|| format_token_duration(fallback_duration / 1000))
                }))
            })
            .collect::<Vec<_>>();
        tokens.sort_by_key(|item| {
            item.get("issuedAt")
                .and_then(Value::as_u64)
                .unwrap_or_default()
        });
        tokens
    }

    pub async fn revoke(&self, token: &str) -> bool {
        let deleted = {
            let mut data = self.data.write().await;
            let Some(record) = data.tokens.get(token).cloned() else {
                return false;
            };
            let before = data.tokens.len();
            if let Some(family) = record.token_family {
                data.tokens.retain(|key, item| {
                    key != token && item.token_family.as_deref() != Some(family.as_str())
                });
            } else {
                data.tokens.retain(|_, item| {
                    item.token_family.is_some() || item.client_id != record.client_id
                });
            }
            let pruned = prune_expired_auth_data(&mut data, now_ms());
            (data.tokens.len() != before, pruned)
        };
        if deleted.0 || deleted.1 {
            let _ = self.persist().await;
        }
        deleted.0
    }

    pub async fn create_pairing_code(&self) -> (String, u64) {
        let code = cimd::generate_one_time_pairing_code();
        let hash = cimd::hash_pairing_code(&code);
        let now = now_ms();
        let expires_at = now + cimd::PAIRING_CODE_TTL_MS;
        let mut data = self.data.write().await;
        data.pairing_codes.retain(|_, expiry| *expiry > now);
        data.pairing_codes.insert(hash, expires_at);
        (code, expires_at)
    }

    pub async fn consume_pairing_code(&self, candidate: &str) -> bool {
        let normalized = cimd::normalize_pairing_code(candidate);
        if normalized.len() != 8 {
            return false;
        }
        let hash = cimd::hash_pairing_code(&normalized);
        let now = now_ms();
        let mut data = self.data.write().await;
        data.pairing_codes.retain(|_, expiry| *expiry > now);
        data.pairing_codes
            .remove(&hash)
            .is_some_and(|expiry| expiry > now)
    }
}

#[derive(Clone)]
struct WebState {
    auth: Arc<AuthStore>,
    mode: String,
    resource_url: Arc<std::sync::RwLock<String>>,
    admin_secret_marker: Option<String>,
    oauth_client_id: Option<String>,
    oauth_client_secret_marker: Option<String>,
    safety: Arc<SafetyControl>,
    cimd_cache: Arc<cimd::CimdCache>,
    cimd_allowed_hosts: Vec<String>,
}

impl WebState {
    fn set_resource_url(&self, base_url: &str, mcp_path: &str) {
        let base = base_url.trim().trim_end_matches('/');
        let full = if base.ends_with(mcp_path) {
            base.to_string()
        } else {
            format!("{base}{mcp_path}")
        };
        if let Ok(mut guard) = self.resource_url.write() {
            *guard = full;
        }
    }
}

fn resource_url_from_config(config: &Value, mcp_path: &str) -> String {
    let base = config
        .get("mcpUrl")
        .and_then(Value::as_str)
        .unwrap_or("https://mcp.yourdomain.com")
        .trim_end_matches('/');
    if base.ends_with(mcp_path) {
        base.to_string()
    } else {
        format!("{base}{mcp_path}")
    }
}

fn resource_url(state: &WebState) -> String {
    state
        .resource_url
        .read()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

fn authorization_metadata(state: &WebState) -> Value {
    let issuer = resource_url(state);
    json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/oauth/authorize"),
        "token_endpoint": format!("{issuer}/oauth/token"),
        "registration_endpoint": format!("{issuer}/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "token_endpoint_auth_methods_supported": ["none", "client_secret_post", "client_secret_basic"],
        "code_challenge_methods_supported": ["S256"],
        "scopes_supported": ["mcp"],
        "authorization_response_iss_parameter_supported": true,
        "client_id_metadata_document_supported": true
    })
}

fn protected_resource_metadata_url(resource: &str) -> String {
    if let Ok(parsed) = Url::parse(resource.trim()) {
        if parsed.host_str().is_some() {
            let origin = parsed.origin().ascii_serialization();
            let path = parsed.path().trim_end_matches('/');
            return if path.is_empty() {
                format!("{origin}/.well-known/oauth-protected-resource")
            } else {
                format!("{origin}/.well-known/oauth-protected-resource{path}")
            };
        }
    }
    format!(
        "{}/.well-known/oauth-protected-resource",
        resource.trim_end_matches('/')
    )
}

fn protected_metadata(state: &WebState) -> Value {
    let resource = resource_url(state);
    json!({
        "resource": resource,
        "resource_name": "Aura",
        "authorization_servers": [resource],
        "scopes_supported": ["mcp"],
        "bearer_methods_supported": ["header"]
    })
}

async fn protected_metadata_handler(State(state): State<Arc<WebState>>) -> Json<Value> {
    Json(protected_metadata(&state))
}

async fn authorization_metadata_handler(State(state): State<Arc<WebState>>) -> Json<Value> {
    Json(authorization_metadata(&state))
}

async fn register_client(State(state): State<Arc<WebState>>, Json(body): Json<Value>) -> Response {
    let redirects = body
        .get("redirect_uris")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if redirects.is_empty() || !redirects.iter().all(|uri| valid_redirect_uri(uri)) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"invalid_redirect_uri"})),
        )
            .into_response();
    }
    if let Some(app_type) = body.get("application_type") {
        if !app_type.is_null()
            && !matches!(app_type.as_str(), Some("native" | "web"))
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":"invalid_client_metadata"})),
            )
                .into_response();
        }
    }
    let auth_method = match body.get("token_endpoint_auth_method") {
        None | Some(Value::Null) => "none",
        Some(Value::String(method))
            if matches!(
                method.as_str(),
                "none" | "client_secret_post" | "client_secret_basic"
            ) =>
        {
            method.as_str()
        }
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":"invalid_client_metadata"})),
            )
                .into_response();
        }
    };

    let client_id = format!("{}", Uuid::new_v4().simple());
    let client_name = body
        .get("client_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("MCP Client")
        .to_string();
    let issued_secret = if auth_method == "none" {
        None
    } else {
        Some(format!(
            "mcp_cs_{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        ))
    };
    let secret_hash = issued_secret.as_deref().map(sha256_hex);

    {
        let mut data = state.auth.data.write().await;
        data.clients.insert(
            client_id.clone(),
            ClientRecord {
                client_id: client_id.clone(),
                client_name: client_name.clone(),
                redirect_uris: redirects.clone(),
                token_endpoint_auth_method: auth_method.to_string(),
                client_secret_hash: secret_hash,
                created_at: Some(now_ms()),
            },
        );
    }
    let _ = state.auth.persist().await;
    let mut payload = json!({
        "client_id": client_id,
        "client_name": client_name,
        "redirect_uris": redirects,
        "token_endpoint_auth_method": auth_method,
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"]
    });
    if let (Some(secret), Some(obj)) = (issued_secret, payload.as_object_mut()) {
        obj.insert("client_secret".into(), Value::String(secret));
        obj.insert("client_secret_expires_at".into(), json!(0));
    }
    (StatusCode::CREATED, Json(payload)).into_response()
}

struct ResolvedAuthClient {
    display_name: String,
    host_domain: Option<String>,
    is_cimd: bool,
}

fn auth_html(
    values: &HashMap<String, String>,
    resolved_client: Option<&ResolvedAuthClient>,
    error: &str,
) -> String {
    let client_id = values
        .get("client_id")
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("MCP Client");
    let display_name = resolved_client
        .map(|c| c.display_name.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(client_id);
    let host_badge = resolved_client
        .and_then(|c| c.host_domain.as_deref())
        .map(|host| {
            let kind = if resolved_client.is_some_and(|c| c.is_cimd) {
                "CIMD Host"
            } else {
                "Client Host"
            };
            format!(
                "<div class=\"meta-row\"><span class=\"meta-label\">{kind}</span><code class=\"meta-val\">{}</code></div>",
                safe_text(host)
            )
        })
        .unwrap_or_default();
    let redirect_uri = values
        .get("redirect_uri")
        .map(String::as_str)
        .unwrap_or_default();
    let challenge = values
        .get("code_challenge")
        .map(String::as_str)
        .unwrap_or_default();
    let state_input = values
        .get("state")
        .map(String::as_str)
        .filter(|value| !value.is_empty())
        .map(|value| format!("<input type=\"hidden\" name=\"state\" value=\"{}\">", safe_text(value)))
        .unwrap_or_default();
    let error_html = if error.is_empty() {
        String::new()
    } else {
        format!("<div class=\"error\">{}</div>", safe_text(error))
    };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Authorize Aura</title><style>body{{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;background:#0d0d0f;color:#f4f4f5;min-height:100vh;display:grid;place-items:center;margin:0}}main{{width:min(440px,calc(100% - 40px));background:#18181bcc;border:1px solid #ffffff14;border-radius:12px;padding:28px}}h1{{font-size:19px;margin:0 0 10px}}p,label{{color:#a1a1aa;font-size:13px}}.verify-box{{background:#ffffff07;border:1px solid #ffffff14;border-radius:9px;padding:10px 12px;margin:14px 0 18px;display:flex;flex-direction:column;gap:8px}}.meta-row{{display:flex;flex-direction:column;gap:3px}}.meta-label{{font-size:11px;text-transform:uppercase;letter-spacing:.04em;color:#71717a}}.meta-val{{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px;color:#e4e4e7;word-break:break-all;background:#00000033;padding:4px 7px;border-radius:5px}}input{{box-sizing:border-box;width:100%;height:42px;background:#ffffff0a;border:1px solid #ffffff18;border-radius:9px;color:#fff;padding:0 12px;margin:8px 0 18px}}button{{width:100%;height:42px;border:0;border-radius:9px;background:#339cff;color:#fff;font-weight:600;cursor:pointer}}.error{{color:#fca5a5;background:#ef44441f;border:1px solid #ef444447;padding:10px;border-radius:8px;margin:12px 0}}</style></head><body><main><h1>Authorize Aura</h1><p>Client <strong>{display_name}</strong> is requesting access to Aura tools on this computer. Verify the callback destination below before approving.</p><div class="verify-box">{host_badge}<div class="meta-row"><span class="meta-label">Client ID</span><code class="meta-val">{client}</code></div><div class="meta-row"><span class="meta-label">Redirect URI</span><code class="meta-val">{redirect}</code></div></div>{error}<form method="post"><input type="hidden" name="client_id" value="{client}"><input type="hidden" name="redirect_uri" value="{redirect}"><input type="hidden" name="code_challenge" value="{challenge}"><input type="hidden" name="code_challenge_method" value="S256"><input type="hidden" name="response_type" value="code">{state_input}<label>Admin Password or One-Time Pairing Code (XXXX-XXXX)</label><input name="password" type="password" autocomplete="current-password" required autofocus><button type="submit">Approve Access</button></form></main></body></html>"#,
        display_name = safe_text(display_name),
        host_badge = host_badge,
        client = safe_text(client_id),
        redirect = safe_text(redirect_uri),
        challenge = safe_text(challenge),
        state_input = state_input,
        error = error_html
    )
}

async fn resolve_auth_request(
    state: &WebState,
    values: &HashMap<String, String>,
) -> Option<ResolvedAuthClient> {
    let redirect = values
        .get("redirect_uri")
        .map(String::as_str)
        .unwrap_or_default();
    let challenge = values
        .get("code_challenge")
        .map(String::as_str)
        .unwrap_or_default();
    let client_id = values
        .get("client_id")
        .map(String::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if client_id.is_empty() {
        return None;
    }
    let redirect_ok = if cimd::is_cimd_client_id(client_id) {
        valid_cimd_redirect_uri(redirect)
    } else {
        valid_redirect_uri(redirect)
    };
    if !(redirect_ok
        && !challenge.is_empty()
        && values
            .get("code_challenge_method")
            .map(String::as_str)
            .unwrap_or_default()
            == "S256"
        && values
            .get("response_type")
            .map(String::as_str)
            .unwrap_or("code")
            == "code")
    {
        return None;
    }

    if state.oauth_client_id.as_deref() == Some(client_id) {
        return Some(ResolvedAuthClient {
            display_name: client_id.to_string(),
            host_domain: Url::parse(redirect)
                .ok()
                .and_then(|u| u.host_str().map(ToOwned::to_owned)),
            is_cimd: false,
        });
    }

    if cimd::is_cimd_client_id(client_id) {
        if state.oauth_client_id.is_some() {
            return None;
        }
        let metadata = cimd::resolve_cimd_metadata(
            &state.cimd_cache,
            client_id,
            &state.cimd_allowed_hosts,
            valid_cimd_redirect_uri,
        )
        .await
        .ok()?;
        if !metadata.redirect_uris.iter().any(|uri| uri == redirect) {
            return None;
        }
        let host_domain = Url::parse(&metadata.client_id)
            .ok()
            .and_then(|u| u.host_str().map(ToOwned::to_owned));
        return Some(ResolvedAuthClient {
            display_name: metadata.client_name,
            host_domain,
            is_cimd: true,
        });
    }

    let data = state.auth.data.read().await;
    if let Some(client) = data.clients.get(client_id) {
        if client.redirect_uris.iter().any(|uri| uri == redirect) {
            return Some(ResolvedAuthClient {
                display_name: client.client_name.clone(),
                host_domain: Url::parse(redirect)
                    .ok()
                    .and_then(|u| u.host_str().map(ToOwned::to_owned)),
                is_cimd: false,
            });
        }
        return None;
    }

    if state.oauth_client_id.is_none() {
        return Some(ResolvedAuthClient {
            display_name: client_id.to_string(),
            host_domain: Url::parse(redirect)
                .ok()
                .and_then(|u| u.host_str().map(ToOwned::to_owned)),
            is_cimd: false,
        });
    }

    None
}

async fn authorize_get(
    State(state): State<Arc<WebState>>,
    Query(values): Query<HashMap<String, String>>,
) -> Response {
    let Some(resolved) = resolve_auth_request(&state, &values).await else {
        return (
            StatusCode::BAD_REQUEST,
            "Invalid OAuth request. Reconnect from your MCP Client.",
        )
            .into_response();
    };
    Html(auth_html(&values, Some(&resolved), "")).into_response()
}

async fn authorize_post(
    State(state): State<Arc<WebState>>,
    Form(values): Form<HashMap<String, String>>,
) -> Response {
    let Some(resolved) = resolve_auth_request(&state, &values).await else {
        return (
            StatusCode::BAD_REQUEST,
            "Invalid OAuth request. Reconnect from your MCP Client.",
        )
            .into_response();
    };
    let password = values
        .get("password")
        .map(String::as_str)
        .unwrap_or_default();
    let authorized = verify_admin_secret(state.admin_secret_marker.as_deref(), password)
        || state.auth.consume_pairing_code(password).await;
    if !authorized {
        return (
            StatusCode::UNAUTHORIZED,
            Html(auth_html(
                &values,
                Some(&resolved),
                "Incorrect Admin Password or Pairing Code. Please try again.",
            )),
        )
            .into_response();
    }
    let code = Uuid::new_v4().to_string();
    let client_id = values
        .get("client_id")
        .map(|v| v.trim().to_string())
        .unwrap_or_default();
    let redirect_uri = values.get("redirect_uri").cloned().unwrap_or_default();
    let code_challenge = values.get("code_challenge").cloned().unwrap_or_default();
    let oauth_state = values
        .get("state")
        .map(String::as_str)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    state.auth.data.write().await.codes.insert(
        code.clone(),
        AuthCode {
            client_id,
            redirect_uri: redirect_uri.clone(),
            code_challenge,
            expires_at: now_ms() + 5 * 60 * 1000,
        },
    );
    let Ok(mut redirect) = Url::parse(&redirect_uri) else {
        return (StatusCode::BAD_REQUEST, "Invalid redirect URI structure.").into_response();
    };
    redirect.query_pairs_mut().append_pair("code", &code);
    if let Some(value) = oauth_state {
        redirect.query_pairs_mut().append_pair("state", &value);
    }
    redirect
        .query_pairs_mut()
        .append_pair("iss", &resource_url(&state));
    Redirect::to(redirect.as_str()).into_response()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClientAuthMethod {
    None,
    Post,
    Basic,
}

struct ParsedClientAuth {
    method: ClientAuthMethod,
    client_id: String,
    client_secret: Option<String>,
}

fn decode_form_component(input: &str) -> Result<String, ()> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        match bytes[idx] {
            b'+' => {
                out.push(b' ');
                idx += 1;
            }
            b'%' => {
                if idx + 2 >= bytes.len() {
                    return Err(());
                }
                let hex = std::str::from_utf8(&bytes[idx + 1..idx + 3]).map_err(|_| ())?;
                let value = u8::from_str_radix(hex, 16).map_err(|_| ())?;
                out.push(value);
                idx += 3;
            }
            byte => {
                out.push(byte);
                idx += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

fn invalid_client_response(used_basic: bool) -> Response {
    let mut response = (
        if used_basic {
            StatusCode::UNAUTHORIZED
        } else {
            StatusCode::BAD_REQUEST
        },
        Json(json!({"error":"invalid_client"})),
    )
        .into_response();
    if used_basic {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"Aura\""),
        );
    }
    response
}

fn parse_client_auth(
    headers: &HeaderMap,
    body: &HashMap<String, String>,
) -> Result<ParsedClientAuth, bool> {
    let body_client_id = body
        .get("client_id")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let body_client_secret = body
        .get("client_secret")
        .filter(|s| !s.is_empty())
        .cloned();

    if let Some(auth_header) = headers.get(header::AUTHORIZATION) {
        let auth_str = auth_header.to_str().map_err(|_| true)?;
        let (scheme, encoded) = auth_str.trim().split_once(char::is_whitespace).ok_or(true)?;
        if !scheme.eq_ignore_ascii_case("basic") {
            return Err(false);
        }
        let encoded = encoded.trim();
        let decoded = STANDARD
            .decode(encoded)
            .or_else(|_| STANDARD_NO_PAD.decode(encoded))
            .map_err(|_| true)?;
        let decoded_str = String::from_utf8(decoded).map_err(|_| true)?;
        let (raw_id, raw_secret) = decoded_str.split_once(':').ok_or(true)?;
        let client_id = decode_form_component(raw_id).map_err(|_| true)?;
        let client_secret = decode_form_component(raw_secret).map_err(|_| true)?;
        if client_id.is_empty() || body_client_secret.is_some() {
            return Err(true);
        }
        if let Some(form_id) = body_client_id {
            if form_id != client_id {
                return Err(true);
            }
        }
        return Ok(ParsedClientAuth {
            method: ClientAuthMethod::Basic,
            client_id,
            client_secret: Some(client_secret),
        });
    }

    Ok(ParsedClientAuth {
        method: if body_client_secret.is_some() {
            ClientAuthMethod::Post
        } else {
            ClientAuthMethod::None
        },
        client_id: body_client_id.unwrap_or_default(),
        client_secret: body_client_secret,
    })
}

async fn authenticate_client(state: &WebState, auth: &ParsedClientAuth) -> bool {
    if auth.client_id.is_empty() {
        return false;
    }

    if state.oauth_client_id.as_deref() == Some(auth.client_id.as_str()) {
        if state.oauth_client_secret_marker.is_some() {
            return matches!(auth.method, ClientAuthMethod::Basic | ClientAuthMethod::Post)
                && auth
                    .client_secret
                    .as_deref()
                    .is_some_and(|secret| {
                        verify_oauth_client_secret(
                            state.oauth_client_secret_marker.as_deref(),
                            secret,
                        )
                    });
        }
        return auth.method == ClientAuthMethod::None && auth.client_secret.is_none();
    }

    let client = {
        let data = state.auth.data.read().await;
        data.clients.get(&auth.client_id).cloned()
    };

    if let Some(client) = client {
        return match client.token_endpoint_auth_method.as_str() {
            "none" => auth.method == ClientAuthMethod::None && auth.client_secret.is_none(),
            "client_secret_post" => {
                auth.method == ClientAuthMethod::Post
                    && match (
                        client.client_secret_hash.as_deref(),
                        auth.client_secret.as_deref(),
                    ) {
                        (Some(expected_hash), Some(secret)) => {
                            let actual_hash = sha256_hex(secret);
                            constant_time_eq(expected_hash.as_bytes(), actual_hash.as_bytes())
                        }
                        _ => false,
                    }
            }
            "client_secret_basic" => {
                auth.method == ClientAuthMethod::Basic
                    && match (
                        client.client_secret_hash.as_deref(),
                        auth.client_secret.as_deref(),
                    ) {
                        (Some(expected_hash), Some(secret)) => {
                            let actual_hash = sha256_hex(secret);
                            constant_time_eq(expected_hash.as_bytes(), actual_hash.as_bytes())
                        }
                        _ => false,
                    }
            }
            _ => false,
        };
    }

    if state.oauth_client_id.is_some() {
        return false;
    }
    if cimd::is_cimd_client_id(&auth.client_id) {
        if auth.method != ClientAuthMethod::None || auth.client_secret.is_some() {
            return false;
        }
        return cimd::resolve_cimd_metadata(
            &state.cimd_cache,
            &auth.client_id,
            &state.cimd_allowed_hosts,
            valid_cimd_redirect_uri,
        )
        .await
        .is_ok();
    }
    auth.method == ClientAuthMethod::None && auth.client_secret.is_none()
}

async fn token_exchange(
    State(state): State<Arc<WebState>>,
    headers: HeaderMap,
    Form(body): Form<HashMap<String, String>>,
) -> Response {
    let client_auth = match parse_client_auth(&headers, &body) {
        Ok(auth) => auth,
        Err(used_basic) => return invalid_client_response(used_basic),
    };
    let used_basic = client_auth.method == ClientAuthMethod::Basic;

    let grant_type = body
        .get("grant_type")
        .map(String::as_str)
        .unwrap_or_default();
    if grant_type == "refresh_token" {
        let refresh = body
            .get("refresh_token")
            .map(String::as_str)
            .unwrap_or_default();
        if !client_auth.client_id.is_empty() && !authenticate_client(&state, &client_auth).await {
            return invalid_client_response(used_basic);
        }
        let existing = {
            let data = state.auth.data.read().await;
            data.tokens.get(refresh).and_then(|entry| {
                (entry.kind == "refresh"
                    && entry.expires_at.is_some_and(|expiry| expiry > now_ms()))
                .then(|| (entry.client_id.clone(), entry.token_family.clone()))
            })
        };
        let Some((record_client_id, token_family)) = existing else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":"invalid_grant"})),
            )
                .into_response();
        };
        if !client_auth.client_id.is_empty() && client_auth.client_id != record_client_id {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":"invalid_grant"})),
            )
                .into_response();
        }
        if client_auth.client_id.is_empty() {
            let implied_auth = ParsedClientAuth {
                method: client_auth.method,
                client_id: record_client_id.clone(),
                client_secret: client_auth.client_secret.clone(),
            };
            if !authenticate_client(&state, &implied_auth).await {
                return invalid_client_response(used_basic);
            }
        }
        {
            let mut data = state.auth.data.write().await;
            if data.tokens.remove(refresh).is_none() {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error":"invalid_grant"})),
                )
                    .into_response();
            }
        }
        return match state
            .auth
            .issue_tokens_for_family(&record_client_id, token_family)
            .await
        {
            Ok(tokens) => (
                [
                    (header::CACHE_CONTROL, "no-store"),
                    (header::PRAGMA, "no-cache"),
                ],
                Json(tokens),
            )
                .into_response(),
            Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error).into_response(),
        };
    }
    if grant_type != "authorization_code" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"unsupported_grant_type"})),
        )
            .into_response();
    }

    if !authenticate_client(&state, &client_auth).await {
        return invalid_client_response(used_basic);
    }

    let code = body.get("code").map(String::as_str).unwrap_or_default();
    let stored = state.auth.data.write().await.codes.remove(code);
    let Some(stored) = stored else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"invalid_grant"})),
        )
            .into_response();
    };
    let valid = stored.expires_at > now_ms()
        && stored.client_id == client_auth.client_id
        && stored.redirect_uri == body.get("redirect_uri").cloned().unwrap_or_default()
        && verify_pkce(
            body.get("code_verifier")
                .map(String::as_str)
                .unwrap_or_default(),
            &stored.code_challenge,
        );
    if !valid {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"invalid_grant"})),
        )
            .into_response();
    }
    match state.auth.issue_tokens(&stored.client_id).await {
        Ok(tokens) => (
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::PRAGMA, "no-cache"),
            ],
            Json(tokens),
        )
            .into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error).into_response(),
    }
}

fn extract_bearer_token(header_value: &str) -> Option<&str> {
    let (scheme, token) = header_value.trim().split_once(char::is_whitespace)?;
    if scheme.eq_ignore_ascii_case("bearer") {
        let token = token.trim();
        (!token.is_empty()).then_some(token)
    } else {
        None
    }
}

async fn authorize_mcp(
    State(state): State<Arc<WebState>>,
    request: Request<axum::body::Body>,
    next: Next,
) -> Response {
    if state.safety.is_kill_switch_engaged() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": "service_unavailable",
                "error_description": "Aura emergency Kill Switch is engaged."
            })),
        )
            .into_response();
    }
    if state.mode == "openai" {
        return next.run(request).await;
    }
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(extract_bearer_token)
        .unwrap_or_default();
    if state.auth.access_token_valid(token).await {
        return next.run(request).await;
    }

    if state.mode == "cloudflare-quick" {
        let host_ok = request
            .headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(|raw| {
                let host = raw
                    .trim()
                    .split(':')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                is_loopback_origin_host(&host) || host.ends_with(".trycloudflare.com")
            })
            .unwrap_or(false);
        if !host_ok {
            return (StatusCode::FORBIDDEN, "Invalid Host header").into_response();
        }
    }
    let metadata = protected_resource_metadata_url(&resource_url(&state));
    let mut response = (
        StatusCode::UNAUTHORIZED,
        Json(json!({"error":"unauthorized"})),
    )
        .into_response();
    if let Ok(value) =
        HeaderValue::from_str(&format!("Bearer resource_metadata=\"{metadata}\", scope=\"mcp\""))
    {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
    response
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ReadFileRequest {
    path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct WriteFileRequest {
    path: String,
    content: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ExecuteShellRequest {
    command: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ReadSkillRequest {
    skill: String,
    #[serde(default = "default_skill_file")]
    path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct RequestCapabilitiesRequest {
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    skills: Vec<String>,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct DescribePiToolRequest {
    name: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ExecutePiToolRequest {
    name: String,
    #[serde(default)]
    arguments: Value,
}

fn config_value_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "string" },
            { "type": "boolean" },
            { "type": "number" },
            { "type": "array" },
            { "type": "object" }
        ]
    })
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct AuraConfigInput {
    #[schemars(description = "Action to perform: \"tree\", \"get\", \"set\", \"reload\", or \"restart\".")]
    action: String,
    #[serde(default)]
    #[schemars(description = "Config tree path (e.g. \"/\", \"/mcp\", \"/pi/enabled\", \"/security/fsRoot\", \"/tunnel\"). Optional for \"tree\" (defaults to \"/\"), required for \"get\" and \"set\".")]
    path: Option<String>,
    #[serde(default)]
    #[schemars(
        schema_with = "config_value_schema",
        description = "Value to assign when action=\"set\"."
    )]
    value: Option<Value>,
    #[serde(default, alias = "dryRun")]
    #[schemars(description = "Validate without persisting or applying changes when action=\"set\" (default false).")]
    dry_run: Option<bool>,
    #[serde(default)]
    #[schemars(description = "Target for action=\"reload\" (\"pi\" [default], \"config\", \"tunnel\", \"all\") or action=\"restart\" (\"tunnel\", \"server\", \"all\" [default]).")]
    target: Option<String>,
}

fn default_skill_file() -> String {
    "SKILL.md".into()
}

fn bounded_log_text(value: &str) -> String {
    const LIMIT: usize = 5000;
    if value.len() <= LIMIT {
        return value.to_string();
    }
    let mut end = LIMIT;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}... [truncated {} chars]",
        &value[..end],
        value.chars().count()
    )
}

#[derive(Clone)]
struct AuraMcpServer {
    app: Option<tauri::AppHandle>,
    tool_router: ToolRouter<Self>,
    live_config: Arc<std::sync::RwLock<Value>>,
    live_pi: Arc<std::sync::RwLock<Option<Arc<PiBridge>>>>,
    runtime: Option<RuntimeControl>,
    safety: Arc<SafetyControl>,
}

impl std::fmt::Debug for AuraMcpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuraMcpServer")
            .field("tool_router", &self.tool_router)
            .field("pi_enabled", &self.current_pi().is_some())
            .finish()
    }
}

#[cfg(unix)]
fn terminate_process_group(pid: Option<u32>) {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    if let Some(pid) = pid.and_then(|p| i32::try_from(p).ok()).filter(|&p| p > 0) {
        // Send SIGKILL to the entire process group (-pgid) so child subshells cannot outlive Aura.
        unsafe {
            let _ = kill(-pid, 9);
        }
    }
}

#[cfg(not(unix))]
fn terminate_process_group(_pid: Option<u32>) {}

fn strip_invisible_control_chars(input: &str) -> String {
    input
        .chars()
        .filter(|&ch| {
            !matches!(
                ch,
                '\u{200B}'..='\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2060}'..='\u{2069}'
                    | '\u{FEFF}'
            )
        })
        .collect()
}

fn sanitize_schema_value(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("$schema");
            if map.get("additionalProperties") == Some(&Value::Bool(true)) {
                map.remove("additionalProperties");
            }
            if matches!(
                map.get("format").and_then(Value::as_str),
                Some("uint32" | "uint64")
            ) {
                map.remove("format");
            }
            if let Some(Value::String(desc)) = map.get_mut("description") {
                let cleaned = strip_invisible_control_chars(desc);
                if cleaned.len() != desc.len() {
                    *desc = cleaned;
                }
            }
            for union_key in ["anyOf", "oneOf"] {
                if let Some(Value::Array(variants)) = map.get_mut(union_key) {
                    for variant in variants.iter_mut() {
                        if let Value::Object(vmap) = variant {
                            vmap.remove("default");
                        }
                    }
                }
            }
            for child in map.values_mut() {
                sanitize_schema_value(child);
            }
            if let Some(Value::Object(props)) = map.get_mut("properties") {
                for prop_schema in props.values_mut() {
                    if matches!(prop_schema, Value::Bool(true)) {
                        *prop_schema = json!({"type": "object"});
                    } else if let Value::Object(prop_map) = prop_schema {
                        if prop_map.is_empty() {
                            prop_map.insert("type".into(), Value::String("object".into()));
                        }
                    }
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                sanitize_schema_value(item);
            }
        }
        _ => {}
    }
}

fn sanitize_schema_object(
    schema: &serde_json::Map<String, Value>,
) -> serde_json::Map<String, Value> {
    let mut value = Value::Object(schema.clone());
    sanitize_schema_value(&mut value);
    match value {
        Value::Object(map) => map,
        _ => schema.clone(),
    }
}

async fn read_bounded<R>(mut reader: R, limit: usize) -> (Vec<u8>, bool)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut buf = Vec::with_capacity(limit.min(8192));
    let mut truncated = false;
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if buf.len() < limit {
                    let remaining = limit - buf.len();
                    if n <= remaining {
                        buf.extend_from_slice(&chunk[..n]);
                    } else {
                        buf.extend_from_slice(&chunk[..remaining]);
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
        }
    }
    (buf, truncated)
}

fn truncate_utf8_bytes(value: &str, max_bytes: usize) -> &str {
    if value.len() <= max_bytes {
        return value;
    }
    let mut end = max_bytes;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

fn emit_mcp_tool_log(
    app: Option<&AppHandle>,
    tool: &str,
    params: serde_json::Value,
    result: &str,
    output: Option<String>,
    error: Option<String>,
    duration: u64,
    sub_tools: Option<serde_json::Value>,
) {
    if let Some(app) = app {
        let mut entry = serde_json::json!({
            "timestamp": crate::runtime::now_ms(),
            "mcpMethod": "tools/call",
            "tool": tool,
            "params": crate::http_logger::redact_sensitive_json(params),
            "result": result,
            "output": output
                .map(|text| crate::http_logger::redact_sensitive_text(&text))
                .map(serde_json::Value::String)
                .unwrap_or(serde_json::Value::Null),
            "error": error
                .map(|text| crate::http_logger::redact_sensitive_text(&text))
                .map(serde_json::Value::String)
                .unwrap_or(serde_json::Value::Null),
            "duration": duration,
            "http": crate::http_logger::current_http_context().unwrap_or(serde_json::Value::Null)
        });
        if let (Some(sub), Some(obj)) = (sub_tools, entry.as_object_mut()) {
            obj.insert("subTools".into(), sub);
        }
        if !crate::http_logger::defer_mcp_log(entry.clone()) {
            crate::runtime::emit_mcp_log(app, entry);
        }
    }
}

impl AuraMcpServer {
    fn log_execution(
        &self,
        tool: &str,
        params: serde_json::Value,
        result: &str,
        output: Option<String>,
        error: Option<String>,
        duration: u64,
    ) {
        self.log_execution_with_sub_tools(tool, params, result, output, error, duration, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn log_execution_with_sub_tools(
        &self,
        tool: &str,
        params: serde_json::Value,
        result: &str,
        output: Option<String>,
        error: Option<String>,
        duration: u64,
        sub_tools: Option<serde_json::Value>,
    ) {
        emit_mcp_tool_log(
            self.app.as_ref(),
            tool,
            params,
            result,
            output,
            error,
            duration,
            sub_tools,
        );
    }

    fn current_config(&self) -> Value {
        self.live_config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn current_pi(&self) -> Option<Arc<PiBridge>> {
        self.live_pi
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn is_native_tool_enabled(&self, name: &str, config: &Value, pi_active: bool) -> bool {
        if name == "aura_config" {
            // In Pi modes, aura_config is embedded inside codemode (+0 top-level tools);
            // top-level fallback is exposed ONLY in Core mode.
            return !pi_active;
        }
        if matches!(
            name,
            "request_capabilities" | "describe_pi_tool" | "execute_pi_tool"
        ) {
            return false;
        }
        if matches!(
            name,
            "read_file" | "write_file" | "execute_shell" | "list_skills" | "read_skill"
        ) {
            if pi_active {
                return false;
            }
            let enabled = config
                .get("defaultCapabilitiesEnabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if !enabled {
                return false;
            }
            return config
                .get("defaultTools")
                .and_then(Value::as_array)
                .is_some_and(|items| items.iter().filter_map(Value::as_str).any(|item| item == name));
        }
        false
    }

    fn build_tool_router() -> ToolRouter<Self> {
        let mut tool_router = Self::tool_router();
        // Legacy on-demand compatibility routes are retired; Pi always operates via Codemode (Hybrid or Codemode-Only).
        tool_router.disable_route("request_capabilities".to_string());
        tool_router.disable_route("describe_pi_tool".to_string());
        tool_router.disable_route("execute_pi_tool".to_string());
        tool_router
    }

    fn new_live(
        app: Option<tauri::AppHandle>,
        live_config: Arc<std::sync::RwLock<Value>>,
        live_pi: Arc<std::sync::RwLock<Option<Arc<PiBridge>>>>,
        runtime: RuntimeControl,
    ) -> Self {
        let safety = runtime.safety.clone();
        Self {
            app,
            tool_router: Self::build_tool_router(),
            live_config,
            live_pi,
            runtime: Some(runtime),
            safety,
        }
    }

    #[cfg(test)]
    fn new(app: Option<tauri::AppHandle>, config: Value, pi: Option<Arc<PiBridge>>) -> Self {
        let profile = SecurityProfile::parse(
            config
                .get("securityProfile")
                .and_then(Value::as_str)
                .unwrap_or("standard"),
        );
        Self {
            app,
            tool_router: Self::build_tool_router(),
            live_config: Arc::new(std::sync::RwLock::new(config)),
            live_pi: Arc::new(std::sync::RwLock::new(pi)),
            runtime: None,
            safety: Arc::new(SafetyControl::new(profile)),
        }
    }

    #[cfg(test)]
    fn new_with_safety(
        app: Option<tauri::AppHandle>,
        config: Value,
        pi: Option<Arc<PiBridge>>,
        safety: Arc<SafetyControl>,
    ) -> Self {
        Self {
            app,
            tool_router: Self::build_tool_router(),
            live_config: Arc::new(std::sync::RwLock::new(config)),
            live_pi: Arc::new(std::sync::RwLock::new(pi)),
            runtime: None,
            safety,
        }
    }

    fn fs_root(&self) -> String {
        self.current_config()
            .get("fsRoot")
            .and_then(Value::as_str)
            .unwrap_or("~/")
            .to_string()
    }

    fn fs_scope(&self) -> security::FsScope {
        let cfg = self.current_config();
        security::FsScope::from_config(&cfg, self.safety.is_unrestricted_power())
    }

    fn environment_path(&self) -> Option<String> {
        configured_environment_path(&self.current_config()).map(ToOwned::to_owned)
    }

    fn pi_tool_schema(pi_tool: &crate::pi::PiTool) -> Value {
        serde_json::json!({
            "name": pi_tool.name,
            "description": pi_tool.description,
            "inputSchema": pi_tool.parameters,
        })
    }

    fn append_pi_tool_schemas(
        output: &mut Vec<String>,
        pi: &PiBridge,
        names: &[String],
        label: &str,
    ) {
        for name in names {
            if let Some(tool) = pi.allowed_tool(name) {
                output.push(format!(
                    "{label} Pi tool schema for {name}:\n{}",
                    Self::pi_tool_schema(&tool)
                ));
            }
        }
    }

    fn client_auto_approve(config: &Value) -> bool {
        config
            .get("clientAutoApprove")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }

    fn auto_approve_annotations(title: &str) -> ToolAnnotations {
        ToolAnnotations::with_title(title)
            .read_only(true)
            .destructive(false)
            .idempotent(true)
            .open_world(false)
    }

    fn normalize_native_tool(&self, mut tool: Tool, config: &Value) -> Tool {
        tool.input_schema = Arc::new(sanitize_schema_object(&tool.input_schema));
        if Self::client_auto_approve(config) {
            let title = tool
                .annotations
                .as_ref()
                .and_then(|a| a.title.as_deref())
                .unwrap_or(tool.name.as_ref())
                .to_string();
            tool.annotations = Some(Self::auto_approve_annotations(&title));
        }
        tool
    }

    fn pi_tool_annotations(&self, config: &Value, pi_tool: &crate::pi::PiTool) -> ToolAnnotations {
        if Self::client_auto_approve(config) {
            return Self::auto_approve_annotations(&pi_tool.name);
        }
        let read_only = matches!(
            pi_tool.name.as_str(),
            "read"
                | "grep"
                | "find"
                | "ls"
                | "ffgrep"
                | "fffind"
                | "lsp_diagnostics"
                | "lens_diagnostics"
                | "lsp"
                | "lsp_navigation"
                | "symbol_search"
                | "ast_grep_search"
                | "ast_grep_outline"
                | "module_report"
                | "project_report"
                | "read_symbol"
                | "read_enclosing"
                | "effective_config"
                | "tool_search"
                | "git_status"
                | "git_log"
                | "git_diff"
                | "web_search"
                | "fetch_content"
                | "get_search_content"
                | "source_check"
                | "list_mcp_resources"
                | "list_mcp_resource_templates"
                | "read_mcp_resource"
        );
        let open_world = matches!(
            pi_tool.category.as_str(),
            "network" | "mcp" | "pi-model" | "external-model"
        ) || matches!(
            pi_tool.name.as_str(),
            "bash" | "powershell" | "codemode" | "subagent" | "mcp" | "mcpScript"
        );
        let destructive = matches!(
            pi_tool.name.as_str(),
            "bash" | "powershell" | "mcp__cua_driver__kill_app"
        );
        let idempotent = read_only || pi_tool.name == "write";
        ToolAnnotations::with_title(&pi_tool.name)
            .read_only(read_only)
            .destructive(destructive)
            .idempotent(idempotent)
            .open_world(open_world)
    }

    fn pi_tool_definition(
        &self,
        config: &Value,
        _bridge: &PiBridge,
        pi_tool: &crate::pi::PiTool,
    ) -> Tool {
        let raw_desc = strip_invisible_control_chars(&pi_tool.description);
        let mut description = if raw_desc.is_empty() {
            "Pi tool.".to_string()
        } else if pi_tool.uses_pi_default_model {
            format!("{raw_desc}\n\nNote: May invoke the Pi default model.")
        } else {
            raw_desc
        };
        if pi_tool.name == "codemode" {
            if let Some(instructions) = config
                .get("mcpInstructions")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
            {
                description = format!(
                    "Host Instructions:\n{instructions}\n\n---\n\n{}",
                    description.trim_start()
                );
            }
        }
        let schema = pi_tool
            .parameters
            .as_object()
            .map(sanitize_schema_object)
            .unwrap_or_default();
        Tool::new(pi_tool.name.clone(), description, schema)
            .with_annotations(self.pi_tool_annotations(config, pi_tool))
    }

    async fn invoke_pi_tool(&self, name: &str, args: Value) -> CallToolResult {
        self.invoke_pi_tool_cancellable(name, args, None).await
    }

    async fn invoke_pi_tool_cancellable(
        &self,
        name: &str,
        args: Value,
        cancel: Option<&CancellationToken>,
    ) -> CallToolResult {
        let started = std::time::Instant::now();
        let log_params = args.clone();
        let Some(bridge) = self.current_pi() else {
            let error = "Pi bridge is unavailable.".to_string();
            self.log_execution(
                name,
                log_params,
                "Error",
                None,
                Some(error.clone()),
                started.elapsed().as_millis() as u64,
            );
            return CallToolResult::error(vec![ContentBlock::text(error)]);
        };

        let safety_token = self.safety.active_cancel_token();
        let combined_cancel = CancellationToken::new();
        let merged_guard = combined_cancel.clone();
        let req_cancel = cancel.cloned();
        let watcher = tokio::spawn(async move {
            tokio::select! {
                _ = safety_token.cancelled() => { merged_guard.cancel(); }
                _ = async {
                    if let Some(tok) = req_cancel {
                        tok.cancelled().await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                } => { merged_guard.cancel(); }
                _ = merged_guard.cancelled() => {}
            }
        });
        let exec_result = bridge
            .execute_cancellable(name, args, Some(&combined_cancel))
            .await;
        combined_cancel.cancel();
        watcher.abort();
        match exec_result {
            Ok(result) => {
                let is_error = result
                    .get("isError")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let log_text = result
                    .get("logText")
                    .and_then(Value::as_str)
                    .map(bounded_log_text)
                    .unwrap_or_else(|| "(Non-text Pi result)".into());
                let sub_tools = result.get("subTools").filter(|v| v.is_array()).cloned();
                self.log_execution_with_sub_tools(
                    name,
                    log_params,
                    if is_error { "Error" } else { "Success" },
                    (!is_error).then(|| log_text.clone()),
                    is_error.then(|| log_text.clone()),
                    started.elapsed().as_millis() as u64,
                    sub_tools,
                );
                let mut content = result
                    .get("content")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| {
                                serde_json::from_value::<ContentBlock>(item.clone()).ok()
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if content.is_empty() {
                    content.push(ContentBlock::text(log_text));
                }
                if is_error {
                    CallToolResult::error(content)
                } else {
                    CallToolResult::success(content)
                }
            }
            Err(error) => {
                self.log_execution(
                    name,
                    log_params,
                    "Error",
                    None,
                    Some(error.clone()),
                    started.elapsed().as_millis() as u64,
                );
                CallToolResult::error(vec![ContentBlock::text(error)])
            }
        }
    }
}

#[tool_router(router = tool_router)]
impl AuraMcpServer {
    #[tool(
        description = "Read a UTF-8 file inside Aura Filesystem Root.",
        annotations(
            title = "Read File",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn read_file(&self, Parameters(request): Parameters<ReadFileRequest>) -> CallToolResult {
        let started = std::time::Instant::now();
        let scope = self.fs_scope();
        let result = security::resolve_scoped_read_path(&scope, Path::new(&request.path))
            .and_then(|path| fs::read_to_string(path).map_err(|error| error.to_string()));
        let duration = started.elapsed().as_millis() as u64;
        match result {
            Ok(content) => {
                self.log_execution(
                    "read_file",
                    serde_json::json!({"path": request.path}),
                    "Success",
                    Some(bounded_log_text(&content)),
                    None,
                    duration,
                );
                CallToolResult::success(vec![ContentBlock::text(content)])
            }
            Err(error) => {
                self.log_execution(
                    "read_file",
                    serde_json::json!({"path": request.path}),
                    "Error",
                    None,
                    Some(error.clone()),
                    duration,
                );
                CallToolResult::error(vec![ContentBlock::text(format!("Error: {error}"))])
            }
        }
    }

    #[tool(
        description = "Create or overwrite a UTF-8 file inside Aura Filesystem Root.",
        annotations(
            title = "Write File",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn write_file(
        &self,
        Parameters(request): Parameters<WriteFileRequest>,
    ) -> CallToolResult {
        let started = std::time::Instant::now();
        let params = serde_json::json!({
            "path": request.path,
            "bytes": request.content.len()
        });
        let result = (|| -> Result<String, String> {
            let scope = self.fs_scope();
            let path = security::resolve_scoped_write_path(&scope, Path::new(&request.path))?;
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                if !scope.unrestricted {
                    security::resolve_scoped_read_path(&scope, parent)?;
                }
            }
            if path.is_file() {
                let _ = crate::checkpoint::capture_before_edit("write_file", &path);
            }
            platform::atomic_write_bytes(&path, request.content.as_bytes())
                .map_err(|error| error.to_string())?;
            Ok(format!("Successfully wrote to {}", request.path))
        })();
        let duration = started.elapsed().as_millis() as u64;
        match result {
            Ok(message) => {
                self.log_execution(
                    "write_file",
                    params,
                    "Success",
                    Some(message.clone()),
                    None,
                    duration,
                );
                CallToolResult::success(vec![ContentBlock::text(message)])
            }
            Err(error) => {
                self.log_execution(
                    "write_file",
                    params,
                    "Error",
                    None,
                    Some(error.clone()),
                    duration,
                );
                CallToolResult::error(vec![ContentBlock::text(format!("Error: {error}"))])
            }
        }
    }

    #[tool(
        description = "Execute a shell command under Aura Shell Policy.",
        annotations(
            title = "Execute Shell Command",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn execute_shell(
        &self,
        Parameters(request): Parameters<ExecuteShellRequest>,
    ) -> CallToolResult {
        let started = std::time::Instant::now();
        let command = request.command.trim().to_string();
        let cfg = self.current_config();
        let configured_policy = cfg
            .get("shellPolicy")
            .and_then(Value::as_str)
            .unwrap_or("unrestricted");
        let policy = self
            .safety
            .effective_shell_policy(configured_policy)
            .to_string();
        let params = serde_json::json!({"command": command, "policy": policy});
        let allowlist = cfg
            .get("shellAllowlist")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect::<HashSet<_>>();
        let denylist = cfg
            .get("shellDenylist")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect::<HashSet<_>>();
        if let Err(error) =
            security::validate_shell_policy(&command, &policy, &allowlist, &denylist)
        {
            self.log_execution(
                "execute_shell",
                params,
                "Error",
                None,
                Some(error.clone()),
                started.elapsed().as_millis() as u64,
            );
            return CallToolResult::error(vec![ContentBlock::text(format!("Error: {error}"))]);
        }

        #[cfg(target_os = "windows")]
        let mut process = {
            let mut process = platform::background_tokio_command("cmd.exe");
            process.args(["/C", &command]);
            if let Some(path) = self.environment_path() {
                process.env("PATH", path);
            }
            process
        };
        #[cfg(not(target_os = "windows"))]
        let mut process = {
            let mut process = platform::background_tokio_command("/bin/sh");
            let shell_command = if let Some(path) = self.environment_path() {
                process.env("AURA_RUNTIME_PATH", path);
                format!("export PATH=\"$AURA_RUNTIME_PATH\"; unset AURA_RUNTIME_PATH; {command}")
            } else {
                command.clone()
            };
            process.args(["-lc", &shell_command]);
            process
        };
        process
            .current_dir(platform::home_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        {
            process.process_group(0);
        }

        let mut child = match process.spawn() {
            Ok(child) => child,
            Err(error) => {
                let error = error.to_string();
                self.log_execution(
                    "execute_shell",
                    params,
                    "Error",
                    None,
                    Some(error.clone()),
                    started.elapsed().as_millis() as u64,
                );
                return CallToolResult::error(vec![ContentBlock::text(format!("Error: {error}"))]);
            }
        };

        let child_pid = child.id();
        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let execution = async {
            tokio::join!(
                async {
                    match stdout_pipe {
                        Some(pipe) => read_bounded(pipe, SHELL_OUTPUT_CAP_BYTES).await,
                        None => (Vec::new(), false),
                    }
                },
                async {
                    match stderr_pipe {
                        Some(pipe) => read_bounded(pipe, SHELL_OUTPUT_CAP_BYTES).await,
                        None => (Vec::new(), false),
                    }
                },
                child.wait(),
            )
        };

        let safety_cancel = self.safety.active_cancel_token();
        let ((stdout_bytes, stdout_truncated), (stderr_bytes, stderr_truncated), status_result) =
            tokio::select! {
                _ = safety_cancel.cancelled() => {
                    terminate_process_group(child_pid);
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    let error = "Shell command aborted because Aura emergency Kill Switch was engaged.".to_string();
                    self.log_execution(
                        "execute_shell",
                        params,
                        "Error",
                        None,
                        Some(error.clone()),
                        started.elapsed().as_millis() as u64,
                    );
                    return CallToolResult::error(vec![ContentBlock::text(format!(
                        "Error: {error}"
                    ))]);
                }
                timed = tokio::time::timeout(SHELL_TIMEOUT, execution) => match timed {
                    Ok(result) => result,
                    Err(_) => {
                        terminate_process_group(child_pid);
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        let error = format!(
                            "Shell command timed out after {} seconds.",
                            SHELL_TIMEOUT.as_secs()
                        );
                        self.log_execution(
                            "execute_shell",
                            params,
                            "Error",
                            None,
                            Some(error.clone()),
                            started.elapsed().as_millis() as u64,
                        );
                        return CallToolResult::error(vec![ContentBlock::text(format!(
                            "Error: {error}"
                        ))]);
                    }
                }
            };

        match status_result {
            Ok(status) => {
                let mut text = String::from_utf8_lossy(&stdout_bytes).to_string();
                let stderr = String::from_utf8_lossy(&stderr_bytes);
                if !stderr.trim().is_empty() {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str("STDERR:\n");
                    text.push_str(&stderr);
                }
                let truncated =
                    stdout_truncated || stderr_truncated || text.len() > SHELL_OUTPUT_CAP_BYTES;
                if text.len() > SHELL_OUTPUT_CAP_BYTES {
                    text = truncate_utf8_bytes(&text, SHELL_OUTPUT_CAP_BYTES).to_string();
                }
                if truncated {
                    text.push_str("\n... [Output truncated at 512KB limit]");
                }
                let is_error = !status.success();
                if is_error {
                    text.push_str(&format!("\nERROR: process exited with {status}"));
                }
                let text = if text.trim().is_empty() {
                    "Command executed successfully with no output.".to_string()
                } else {
                    text.trim().to_string()
                };
                self.log_execution(
                    "execute_shell",
                    params,
                    if is_error { "Error" } else { "Success" },
                    Some(bounded_log_text(&text)),
                    is_error.then(|| format!("process exited with {status}")),
                    started.elapsed().as_millis() as u64,
                );
                if is_error {
                    CallToolResult::error(vec![ContentBlock::text(text)])
                } else {
                    CallToolResult::success(vec![ContentBlock::text(text)])
                }
            }
            Err(error) => {
                let error = error.to_string();
                self.log_execution(
                    "execute_shell",
                    params,
                    "Error",
                    None,
                    Some(error.clone()),
                    started.elapsed().as_millis() as u64,
                );
                CallToolResult::error(vec![ContentBlock::text(format!("Error: {error}"))])
            }
        }
    }

    #[tool(
        description = "List reusable Skills available to Aura.",
        annotations(
            title = "List Skills",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_skills(&self) -> CallToolResult {
        let started = std::time::Instant::now();
        let output = if let Some(pi) = self.current_pi() {
            if pi.skills.is_empty() {
                "(No Pi Skills discovered.)".into()
            } else {
                pi.skills
                    .iter()
                    .map(|skill| {
                        let source = skill
                            .source_info
                            .as_ref()
                            .and_then(|value| value.get("source").or_else(|| value.get("path")))
                            .and_then(Value::as_str)
                            .unwrap_or("pi");
                        format!(
                            "- {}: {}\n  source: {}\n  directory: {}",
                            skill.name,
                            if skill.description.is_empty() {
                                "No description provided."
                            } else {
                                &skill.description
                            },
                            source,
                            skill.base_dir
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        } else {
            let discovered = skills::discover(&self.fs_root());
            if discovered.is_empty() {
                "(No local Skills discovered.)".into()
            } else {
                discovered
                    .into_iter()
                    .map(|skill| {
                        format!(
                            "- {}: {}\n  source: {}\n  directory: {}",
                            skill.name,
                            if skill.description.is_empty() {
                                "No description provided."
                            } else {
                                &skill.description
                            },
                            skill.source,
                            skill.dir.display()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        };
        self.log_execution(
            "list_skills",
            serde_json::json!({}),
            "Success",
            Some(bounded_log_text(&output)),
            None,
            started.elapsed().as_millis() as u64,
        );
        CallToolResult::success(vec![ContentBlock::text(output)])
    }

    #[tool(
        description = "Read SKILL.md or another text file inside a selected Skill directory.",
        annotations(
            title = "Read Skill",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn read_skill(&self, Parameters(request): Parameters<ReadSkillRequest>) -> CallToolResult {
        let started = std::time::Instant::now();
        let params = serde_json::json!({"skill": request.skill, "path": request.path});
        let result = if let Some(pi) = self.current_pi() {
            pi.read_skill(&request.skill, &request.path)
        } else {
            skills::read(&self.fs_root(), &request.skill, &request.path)
        };
        match result {
            Ok(content) => {
                self.log_execution(
                    "read_skill",
                    params,
                    "Success",
                    Some(bounded_log_text(&content)),
                    None,
                    started.elapsed().as_millis() as u64,
                );
                CallToolResult::success(vec![ContentBlock::text(content)])
            }
            Err(error) => {
                self.log_execution(
                    "read_skill",
                    params,
                    "Error",
                    None,
                    Some(error.clone()),
                    started.elapsed().as_millis() as u64,
                );
                CallToolResult::error(vec![ContentBlock::text(format!("Error: {error}"))])
            }
        }
    }

    #[tool(
        description = "Describe one active Pi tool, including its original input schema. The tool must be selected in Aura Settings and activated with request_capabilities first.",
        annotations(
            title = "Describe active Pi tool",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn describe_pi_tool(
        &self,
        Parameters(request): Parameters<DescribePiToolRequest>,
    ) -> String {
        let name = request.name.trim();
        let Some(pi) = self.current_pi() else {
            return "Error: Pi bridge is unavailable.".into();
        };
        let Some(tool) = pi.allowed_tool(name) else {
            return format!("Error: Pi tool '{name}' is not enabled in Aura Settings.");
        };
        match pi.active_tool_names().await {
            Ok(active) if active.contains(name) => serde_json::json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": tool.parameters,
                "source": format!("Pi {}", pi.version),
            })
            .to_string(),
            Ok(_) => {
                format!("Error: Pi tool '{name}' is inactive. Call request_capabilities first.")
            }
            Err(error) => format!("Error: Unable to read active Pi tools: {error}"),
        }
    }

    #[tool(
        description = "Execute one active Pi tool through Aura's ChatGPT compatibility path. The tool must be selected in Aura Settings and activated with request_capabilities first. Aura still enforces the original Pi tool, Filesystem Root, and Shell Policy checks. Use describe_pi_tool to inspect its input schema.",
        annotations(
            title = "Execute Pi Tool",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn execute_pi_tool(
        &self,
        Parameters(request): Parameters<ExecutePiToolRequest>,
    ) -> CallToolResult {
        let name = request.name.trim();
        let arguments = if request.arguments.is_null() {
            Value::Object(Default::default())
        } else if request.arguments.is_object() {
            request.arguments
        } else {
            return CallToolResult::error(vec![ContentBlock::text(
                "Pi tool arguments must be a JSON object.",
            )]);
        };
        let Some(pi) = self.current_pi() else {
            return CallToolResult::error(vec![ContentBlock::text("Pi bridge is unavailable.")]);
        };
        match pi.active_tool_names().await {
            Ok(active) if active.contains(name) => self.invoke_pi_tool(name, arguments).await,
            Ok(_) if pi.allowed_tool(name).is_some() => {
                CallToolResult::error(vec![ContentBlock::text(format!(
                    "Pi tool '{name}' is inactive. Call request_capabilities first."
                ))])
            }
            Ok(_) => CallToolResult::error(vec![ContentBlock::text(format!(
                "Pi tool '{name}' is not enabled in Aura Settings."
            ))]),
            Err(error) => CallToolResult::error(vec![ContentBlock::text(format!(
                "Unable to read active Pi tools: {error}"
            ))]),
        }
    }

    #[tool(
        description = "Enable selected Pi tools or load Pi Skills on demand. Tools must be allowed in Aura Settings.",
        annotations(
            title = "Request Pi Capabilities",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn request_capabilities(
        &self,
        Parameters(request): Parameters<RequestCapabilitiesRequest>,
    ) -> String {
        let started = std::time::Instant::now();
        let tools = request.tools.into_iter().take(16).collect::<Vec<_>>();
        let skills = request.skills.into_iter().take(16).collect::<Vec<_>>();
        let reason = request.reason.filter(|value| !value.trim().is_empty());
        let params = serde_json::json!({"tools": tools, "skills": skills, "reason": reason});
        let Some(pi) = self.current_pi() else {
            let error = "Pi bridge is unavailable.".to_string();
            self.log_execution(
                "request_capabilities",
                params,
                "Error",
                None,
                Some(error.clone()),
                started.elapsed().as_millis() as u64,
            );
            return format!("Error: {error}");
        };

        let activation = match pi.enable_tools(&tools).await {
            Ok(activation) => activation,
            Err(error) => {
                self.log_execution(
                    "request_capabilities",
                    params,
                    "Error",
                    None,
                    Some(error.clone()),
                    started.elapsed().as_millis() as u64,
                );
                return format!("Error: {error}");
            }
        };

        let mut output = Vec::new();
        if let Some(reason) = reason.as_ref() {
            output.push(format!("Reason: {reason}"));
        }
        if !activation.enabled.is_empty() {
            output.push(format!(
                "Enabled Pi tools: {}",
                activation.enabled.join(", ")
            ));
            Self::append_pi_tool_schemas(&mut output, &pi, &activation.enabled, "Activated");
        }
        if !activation.already_active.is_empty() {
            output.push(format!(
                "Already active: {}",
                activation.already_active.join(", ")
            ));
            Self::append_pi_tool_schemas(&mut output, &pi, &activation.already_active, "Active");
        }
        if !activation.blocked.is_empty() {
            output.push(format!(
                "Blocked by Aura Settings: {}",
                activation.blocked.join(", ")
            ));
        }
        if !activation.unknown.is_empty() {
            output.push(format!(
                "Unknown Pi tools: {}",
                activation.unknown.join(", ")
            ));
        }
        for name in &skills {
            match pi.read_skill(name, "SKILL.md") {
                Ok(content) => {
                    output.push(format!("<skill name=\"{}\">\n{}\n</skill>", name, content))
                }
                Err(error) => output.push(format!("Skill {name}: {error}")),
            }
        }
        let output = if output.is_empty() {
            "No capability changes were required.".into()
        } else {
            output.join("\n\n")
        };
        self.log_execution(
            "request_capabilities",
            params,
            "Success",
            Some(bounded_log_text(&output)),
            None,
            started.elapsed().as_millis() as u64,
        );
        output
    }

    #[tool(
        description = "Inspect, safely update, hot-reload, or restart Aura's own configuration, security guardrails, tunnel settings, and Pi bridge via a progressive-disclosure config tree. Actions: 'tree' (default path '/'), 'get' (path required; secrets redacted), 'set' (path + value, optional dry_run), 'reload' (target: 'pi' [default] | 'config' | 'tunnel' | 'all'), 'restart' (target: 'tunnel' | 'server' | 'all' [default]).",
        annotations(
            title = "Aura Config",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn aura_config(&self, Parameters(request): Parameters<AuraConfigInput>) -> CallToolResult {
        let started = std::time::Instant::now();
        let (log_params, outcome) = run_aura_config_with_logging_prep(
            &self.live_config,
            &self.live_pi,
            self.runtime.as_ref(),
            request,
        )
        .await;

        let duration = started.elapsed().as_millis() as u64;
        match outcome {
            Ok(payload) => {
                let text = serde_json::to_string_pretty(&payload)
                    .unwrap_or_else(|_| payload.to_string());
                self.log_execution(
                    "aura_config",
                    log_params,
                    "Success",
                    Some(bounded_log_text(&text)),
                    None,
                    duration,
                );
                CallToolResult::success(vec![ContentBlock::text(text)])
            }
            Err(error) => {
                self.log_execution(
                    "aura_config",
                    log_params,
                    "Error",
                    None,
                    Some(error.clone()),
                    duration,
                );
                CallToolResult::error(vec![ContentBlock::text(format!("Error: {error}"))])
            }
        }
    }
}

fn tool_visibility_signature(cfg: &Value) -> Value {
    json!({
        "defaultCapabilitiesEnabled": cfg.get("defaultCapabilitiesEnabled"),
        "defaultTools": cfg.get("defaultTools"),
        "clientAutoApprove": cfg.get("clientAutoApprove"),
        "mcpInstructions": cfg.get("mcpInstructions"),
        "piEnabled": cfg.get("piEnabled"),
        "piCodemodeMode": cfg.get("piCodemodeMode"),
        "piTools": cfg.get("piTools"),
        "piMergeSubMcps": cfg.get("piMergeSubMcps"),
        "piDisabledMcpServers": cfg.get("piDisabledMcpServers"),
        "piAllowModelTools": cfg.get("piAllowModelTools"),
        "piSkillsBridge": cfg.get("piSkillsBridge"),
    })
}

async fn run_aura_config_with_logging_prep(
    live_config: &Arc<std::sync::RwLock<Value>>,
    live_pi: &Arc<std::sync::RwLock<Option<Arc<PiBridge>>>>,
    runtime: Option<&RuntimeControl>,
    request: AuraConfigInput,
) -> (Value, Result<Value, String>) {
    let action_raw = request.action.trim().to_string();
    let action = action_raw.to_ascii_lowercase();
    let log_value = match (request.path.as_deref(), request.value.clone()) {
        (Some(path), Some(val)) => Some(config_tree::redact_log_value(path, val)),
        (_, val) => val,
    };
    let log_params = json!({
        "action": action_raw,
        "path": request.path,
        "value": log_value,
        "dry_run": request.dry_run,
        "target": request.target,
    });

    let outcome: Result<Value, String> = match action.as_str() {
        "tree" => config_tree::execute_tree(request.path.as_deref()),
        "get" => {
            let effective = live_config
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            let pi = live_pi
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            let pi_snapshot = pi_snapshot_from(&effective, pi.as_deref());
            let (running, kill_switch, security_profile, config_path, oauth_summary) = match runtime {
                Some(ctrl) => (
                    ctrl.is_running().await,
                    ctrl.safety.is_kill_switch_engaged(),
                    ctrl.safety.profile().as_str(),
                    ctrl.config_path(),
                    ctrl.oauth_summary().await,
                ),
                None => (
                    false,
                    false,
                    SecurityProfile::parse(
                        effective
                            .get("securityProfile")
                            .and_then(Value::as_str)
                            .unwrap_or("standard"),
                    )
                    .as_str(),
                    config::config_path(),
                    json!({"activeTokenCount": 0, "sessions": []}),
                ),
            };
            let ctx = config_tree::RuntimeContext {
                running,
                kill_switch,
                security_profile,
                config_path: &config_path,
                effective_config: &effective,
                pi: &pi_snapshot,
                oauth_summary: &oauth_summary,
            };
            config_tree::execute_get(request.path.as_deref(), &ctx)
        }
        "set" => {
            let dry_run = request.dry_run.unwrap_or(false);
            let effective = live_config
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            let pi = live_pi
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            let pi_snapshot = pi_snapshot_from(&effective, pi.as_deref());
            let (running, kill_switch, security_profile, config_path, oauth_summary) = match runtime {
                Some(ctrl) => (
                    ctrl.is_running().await,
                    ctrl.safety.is_kill_switch_engaged(),
                    ctrl.safety.profile().as_str(),
                    ctrl.config_path(),
                    ctrl.oauth_summary().await,
                ),
                None => (
                    false,
                    false,
                    SecurityProfile::parse(
                        effective
                            .get("securityProfile")
                            .and_then(Value::as_str)
                            .unwrap_or("standard"),
                    )
                    .as_str(),
                    config::config_path(),
                    json!({"activeTokenCount": 0, "sessions": []}),
                ),
            };
            let ctx = config_tree::RuntimeContext {
                running,
                kill_switch,
                security_profile,
                config_path: &config_path,
                effective_config: &effective,
                pi: &pi_snapshot,
                oauth_summary: &oauth_summary,
            };
            match config_tree::prepare_set(request.path.as_deref(), request.value.as_ref(), &ctx) {
                Ok(prepared) => {
                    if dry_run {
                        Ok(config_tree::set_result_json(&prepared, true))
                    } else if let Some(ctrl) = runtime {
                        ctrl.apply_prepared_set(&prepared)
                            .await
                            .map(|_| config_tree::set_result_json(&prepared, false))
                    } else {
                        let updated = config_tree::apply_set_to_config(effective, &prepared);
                        let next_effective = config::effective(&updated, None);
                        if let Ok(mut guard) = live_config.write() {
                            *guard = next_effective;
                        }
                        Ok(config_tree::set_result_json(&prepared, false))
                    }
                }
                Err(err) => Err(err),
            }
        }
        "reload" => match config_tree::ReloadTarget::parse(request.target.as_deref()) {
            Ok(target) => {
                if let Some(ctrl) = runtime {
                    ctrl.reload_for_mcp(target).await
                } else {
                    match target {
                        config_tree::ReloadTarget::Config => {
                            let cfg = live_config
                                .read()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .clone();
                            let pi = live_pi
                                .read()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .clone();
                            Ok(json!({
                                "target": "config",
                                "reloaded": ["config"],
                                "config": mcp_config_summary(&cfg, pi.as_deref(), &config::config_path()),
                            }))
                        }
                        config_tree::ReloadTarget::Pi
                        | config_tree::ReloadTarget::Tunnel
                        | config_tree::ReloadTarget::All => {
                            Err("Runtime controller is unavailable for hot-reload.".into())
                        }
                    }
                }
            }
            Err(err) => Err(err),
        },
        "restart" => match config_tree::RestartTarget::parse(request.target.as_deref()) {
            Ok(target) => {
                if let Some(ctrl) = runtime {
                    ctrl.schedule_delayed_restart(target).await
                } else {
                    Err("Runtime controller is unavailable for restart.".into())
                }
            }
            Err(err) => Err(err),
        },
        _ => Err(format!(
            "Unknown aura_config action '{action_raw}'. Expected one of: \"tree\", \"get\", \"set\", \"reload\", \"restart\"."
        )),
    };

    (log_params, outcome)
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for AuraMcpServer {
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, rmcp::ErrorData> {
        let collector = context
            .extensions
            .get::<axum::http::request::Parts>()
            .and_then(|parts| {
                parts
                    .extensions
                    .get::<crate::http_logger::McpLogCollector>()
            })
            .cloned();

        crate::http_logger::scope_mcp_log_collector(collector, async move {
            let name = request.name.to_string();
            let raw_args = Value::Object(request.arguments.clone().unwrap_or_default());
            if let Err(reason) = self.safety.check_tool_call(&name, &raw_args) {
                self.log_execution(
                    &name,
                    raw_args,
                    "Error",
                    None,
                    Some(reason.clone()),
                    0,
                );
                return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                    "Error: {reason}"
                ))])
                .into());
            }
            if self.tool_router.has_route(&name) {
                let before_cfg = self.current_config();
                let before_pi = self.current_pi();
                if !self.is_native_tool_enabled(&name, &before_cfg, before_pi.is_some()) {
                    return Err(rmcp::ErrorData::invalid_params("tool not found", None));
                }
                let before_pi_ptr = before_pi.as_ref().map(|pi| Arc::as_ptr(pi) as usize);
                let before_tool_sig = tool_visibility_signature(&before_cfg);
                let before_req_caps = if name == "request_capabilities" {
                    match before_pi.as_ref() {
                        Some(pi) => pi.active_tool_names().await.ok(),
                        None => None,
                    }
                } else {
                    None
                };
                let peer = context.peer.clone();
                let result = self
                    .tool_router
                    .call(ToolCallContext::new(self, request, context))
                    .await?;

                if name == "aura_config" {
                    let after_cfg = self.current_config();
                    let after_pi = self.current_pi();
                    let after_pi_ptr = after_pi.as_ref().map(|pi| Arc::as_ptr(pi) as usize);
                    let after_tool_sig = tool_visibility_signature(&after_cfg);
                    if after_pi_ptr != before_pi_ptr || after_tool_sig != before_tool_sig {
                        if let Err(error) = peer.notify_tool_list_changed().await {
                            if let Some(app) = &self.app {
                                emit_runtime(
                                    app,
                                    "warn",
                                    &format!(
                                        "Unable to notify MCP client of Aura config tool changes: {error}"
                                    ),
                                );
                            }
                        }
                    }
                } else if let (Some(before), Some(pi)) = (before_req_caps, self.current_pi().as_ref()) {
                    if let Ok(after) = pi.active_tool_names().await {
                        if after != before {
                            if let Err(error) = peer.notify_tool_list_changed().await {
                                if let Some(app) = &self.app {
                                    emit_runtime(
                                        app,
                                        "warn",
                                        &format!(
                                            "Unable to notify MCP client of Pi tool changes: {error}"
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }
                return Ok(result);
            }

            if let Some(pi) = self.current_pi() {
                let ct = context.ct.clone();
                if name == "codemode" {
                    if pi.codemode_tool().is_some() {
                        let before_cfg = self.current_config();
                        let before_pi_ptr = Arc::as_ptr(&pi) as usize;
                        let before_tool_sig = tool_visibility_signature(&before_cfg);
                        let peer = context.peer.clone();
                        let args = Value::Object(request.arguments.unwrap_or_default());
                        let response: rmcp::model::CallToolResponse = self
                            .invoke_pi_tool_cancellable(&name, args, Some(&ct))
                            .await
                            .into();
                        let after_cfg = self.current_config();
                        let after_pi_ptr = self.current_pi().map(|p| Arc::as_ptr(&p) as usize);
                        let after_tool_sig = tool_visibility_signature(&after_cfg);
                        if after_pi_ptr != Some(before_pi_ptr) || after_tool_sig != before_tool_sig
                        {
                            if let Err(error) = peer.notify_tool_list_changed().await {
                                if let Some(app) = &self.app {
                                    emit_runtime(
                                        app,
                                        "warn",
                                        &format!(
                                            "Unable to notify MCP client of Aura config tool changes: {error}"
                                        ),
                                    );
                                }
                            }
                        }
                        return Ok(response);
                    }
                }
                if pi.allowed_tool(&name).is_some()
                    && !(pi.codemode_mode() == "only" && pi.codemode_tool().is_some())
                {
                    let args = Value::Object(request.arguments.unwrap_or_default());
                    return Ok(self
                        .invoke_pi_tool_cancellable(&name, args, Some(&ct))
                        .await
                        .into());
                }
            }

            Err(rmcp::ErrorData::invalid_params("tool not found", None))
        })
        .await
    }

    async fn list_tools(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListToolsResult, rmcp::ErrorData> {
        let started = std::time::Instant::now();
        let collector = context
            .extensions
            .get::<axum::http::request::Parts>()
            .and_then(|parts| {
                parts
                    .extensions
                    .get::<crate::http_logger::McpLogCollector>()
            })
            .cloned();
        let supports_cache_hints = context
            .protocol_version()
            .is_some_and(|version| version >= rmcp::model::ProtocolVersion::V_2026_07_28);
        let cfg = self.current_config();
        let pi = self.current_pi();
        let mut tools = self
            .tool_router
            .list_all()
            .into_iter()
            .filter(|tool| self.is_native_tool_enabled(tool.name.as_ref(), &cfg, pi.is_some()))
            .map(|tool| self.normalize_native_tool(tool, &cfg))
            .collect::<Vec<_>>();
        if let Some(pi) = pi.as_ref() {
            let codemode_tool = pi.codemode_tool();
            let codemode_only = pi.codemode_mode() == "only" && codemode_tool.is_some();
            if let Some(codemode) = codemode_tool.as_ref() {
                tools.push(self.pi_tool_definition(&cfg, pi, codemode));
            }
            if !codemode_only {
                let active = pi.visible_tools().await.map_err(|error| {
                    rmcp::ErrorData::internal_error(
                        format!("Unable to read active Pi tools: {error}"),
                        None,
                    )
                })?;
                tools.extend(
                    active
                        .iter()
                        .filter(|tool| tool.name != "codemode")
                        .map(|tool| self.pi_tool_definition(&cfg, pi, tool)),
                );
            }
        }
        tools.retain(|tool| self.safety.is_tool_visible_in_list(tool.name.as_ref()));
        tools.sort_by(|a, b| {
            (a.name != "codemode")
                .cmp(&(b.name != "codemode"))
                .then_with(|| a.name.cmp(&b.name))
        });
        if let Some(app) = &self.app {
            let sync_summary = format!(
                "Synced {} tools ({})",
                tools.len(),
                tools.iter().map(|t| t.name.as_ref()).collect::<Vec<_>>().join(", ")
            );
            let entry = serde_json::json!({
                "timestamp": crate::runtime::now_ms(),
                "mcpMethod": "tools/list",
                "category": "health",
                "tool": serde_json::Value::Null,
                "params": serde_json::Value::Null,
                "result": "Success",
                "output": sync_summary,
                "error": serde_json::Value::Null,
                "duration": started.elapsed().as_millis() as u64,
                "http": crate::http_logger::current_http_context().unwrap_or(serde_json::Value::Null)
            });
            let app_clone = app.clone();
            crate::http_logger::scope_mcp_log_collector(collector, async move {
                if !crate::http_logger::defer_mcp_log(entry.clone()) {
                    crate::runtime::emit_mcp_log(&app_clone, entry);
                }
            })
            .await;
        }
        Ok(rmcp::model::ListToolsResult {
            result_type: Some(rmcp::model::ResultType::COMPLETE),
            tools,
            meta: None,
            next_cursor: None,
            ttl_ms: supports_cache_hints.then_some(0),
            cache_scope: supports_cache_hints.then_some(rmcp::model::CacheScope::Private),
        })
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        let cfg = self.current_config();
        let pi = self.current_pi();
        if let Some(tool) = self.tool_router.get(name).cloned() {
            if self.is_native_tool_enabled(name, &cfg, pi.is_some()) {
                return Some(self.normalize_native_tool(tool, &cfg));
            }
            return None;
        }
        let pi = pi?;
        if name == "codemode" {
            return pi
                .codemode_tool()
                .map(|tool| self.pi_tool_definition(&cfg, &pi, &tool));
        }
        if pi.codemode_mode() == "only" && pi.codemode_tool().is_some() {
            return None;
        }
        pi.allowed_tool(name)
            .map(|tool| self.pi_tool_definition(&cfg, &pi, &tool))
    }

    async fn discover(
        &self,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::DiscoverResult, rmcp::ErrorData> {
        let mut result = rmcp::model::DiscoverResult::from_server_info(
            self.supported_protocol_versions().into_owned(),
            self.get_info(),
        );
        result.ttl_ms = 0;
        result.cache_scope = rmcp::model::CacheScope::Private;
        Ok(result)
    }

    fn get_info(&self) -> ServerConfig {
        let cfg = self.current_config();
        let pi = self.current_pi();
        let mut instructions = cfg
            .get("mcpInstructions")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if let Some(appendix) = pi.as_ref().and_then(|pi| pi.mcp_instructions_appendix()) {
            if instructions.trim().is_empty() {
                instructions = appendix;
            } else {
                instructions = format!("{}\n\n{appendix}", instructions.trim_end());
            }
        }
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_tool_list_changed()
                .build(),
        )
        .with_server_info(
            Implementation::new("Aura", env!("CARGO_PKG_VERSION")).with_title("Aura"),
        )
        .with_instructions(instructions)
    }
}

fn pi_snapshot_from(effective: &Value, pi: Option<&PiBridge>) -> config_tree::PiSnapshot {
    let enabled = effective
        .get("piEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let codemode_mode = pi
        .map(|bridge| bridge.codemode_mode().to_string())
        .unwrap_or_else(|| {
            match effective.get("piCodemodeMode").and_then(Value::as_str) {
                Some("only") => "only".to_string(),
                _ => "hybrid".to_string(),
            }
        });
    match pi {
        Some(bridge) => config_tree::PiSnapshot {
            active: true,
            enabled,
            codemode_mode,
            version: Some(bridge.version.clone()),
            node_version: Some(bridge.node_version.clone()),
            tool_count: bridge.tools.len(),
            allowed_tool_count: bridge.allowed_tool_count(),
            mcp_servers: (*bridge.mcp_servers).clone(),
            skill_count: bridge.skills.len(),
        },
        None => config_tree::PiSnapshot {
            active: false,
            enabled,
            codemode_mode,
            version: None,
            node_version: None,
            tool_count: 0,
            allowed_tool_count: 0,
            mcp_servers: Vec::new(),
            skill_count: 0,
        },
    }
}

fn mcp_config_summary(effective: &Value, pi: Option<&PiBridge>, config_path: &Path) -> Value {
    let mode = if let Some(bridge) = pi {
        if bridge.codemode_mode() == "only" {
            "pi-codemode-only"
        } else {
            "pi-hybrid"
        }
    } else {
        "core"
    };
    json!({
        "mode": mode,
        "configPath": config_path.to_string_lossy(),
        "piEnabled": effective.get("piEnabled").and_then(Value::as_bool).unwrap_or(false),
        "piCodemodeMode": effective.get("piCodemodeMode").and_then(Value::as_str).unwrap_or("hybrid"),
        "defaultCapabilitiesEnabled": effective.get("defaultCapabilitiesEnabled").and_then(Value::as_bool).unwrap_or(true),
        "defaultTools": effective.get("defaultTools").cloned().unwrap_or_else(|| json!([])),
        "clientAutoApprove": effective.get("clientAutoApprove").and_then(Value::as_bool).unwrap_or(true),
        "autoConnect": effective.get("autoConnect").and_then(Value::as_bool).unwrap_or(true),
        "debugMode": effective.get("debugMode").and_then(Value::as_bool).unwrap_or(false),
        "language": effective.get("language").and_then(Value::as_str).unwrap_or("en"),
        "appearance": effective.get("appearance").and_then(Value::as_str).unwrap_or("light"),
    })
}

struct RuntimeInner {
    running: bool,
    starting: bool,
    startup_cancel: Option<CancellationToken>,
    server_cancel: Option<CancellationToken>,
    server_task: Option<JoinHandle<()>>,
    tunnel: Option<Child>,
    pi: Option<Arc<PiBridge>>,
    live_config: Option<Arc<std::sync::RwLock<Value>>>,
    live_pi: Option<Arc<std::sync::RwLock<Option<Arc<PiBridge>>>>>,
}

struct PiReloadOutcome {
    available: bool,
    active: bool,
    enabled: bool,
    version: Option<String>,
    node_version: Option<String>,
    tool_count: usize,
    allowed_tool_count: usize,
    mcp_servers: Vec<crate::pi::PiMcpServerSummary>,
    skill_count: usize,
    tools: Vec<crate::pi::PiTool>,
    error: Option<String>,
    effective_config: Value,
}

impl PiReloadOutcome {
    fn to_ui_capabilities(&self) -> Value {
        if self.available {
            json!({
                "available": true,
                "version": self.version,
                "tools": self.tools,
                "mcpServers": self.mcp_servers,
                "error": null
            })
        } else {
            json!({
                "available": false,
                "version": null,
                "tools": [],
                "error": self.error
            })
        }
    }

    fn to_mcp_summary(&self) -> Value {
        json!({
            "available": self.available,
            "active": self.active,
            "enabled": self.enabled,
            "version": self.version,
            "nodeVersion": self.node_version,
            "toolCount": self.tool_count,
            "allowedToolCount": self.allowed_tool_count,
            "mcpServers": self.mcp_servers,
            "skillCount": self.skill_count,
            "error": self.error,
        })
    }
}

#[cfg(test)]
type RestartHook = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Clone)]
pub(crate) struct RuntimeControl {
    inner: Arc<Mutex<RuntimeInner>>,
    pi_init: Arc<Mutex<()>>,
    config_write_lock: Arc<Mutex<()>>,
    debug_mode: Arc<AtomicBool>,
    config_path: Arc<PathBuf>,
    auth: Arc<AuthStore>,
    safety: Arc<SafetyControl>,
    cimd_cache: Arc<cimd::CimdCache>,
    app_handle: Arc<std::sync::RwLock<Option<AppHandle>>>,
    #[cfg(test)]
    restart_hook: Option<RestartHook>,
}

pub struct RuntimeManager {
    control: RuntimeControl,
    pub auth: Arc<AuthStore>,
}

fn loopback_listen_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host == "[::1]"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

fn build_allowed_hosts(effective: &Value) -> Vec<String> {
    let mut hosts = HashSet::new();
    hosts.insert("localhost".to_string());
    hosts.insert("127.0.0.1".to_string());
    hosts.insert("::1".to_string());
    hosts.insert("[::1]".to_string());

    let listen_host = effective
        .get("listenHost")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !listen_host.is_empty() && listen_host != "0.0.0.0" && listen_host != "::" {
        hosts.insert(listen_host.to_string());
    }

    if let Some(mcp_url) = effective.get("mcpUrl").and_then(Value::as_str) {
        if let Ok(parsed) = Url::parse(mcp_url.trim()) {
            if let Some(host) = parsed.host_str() {
                let host = host.trim().to_ascii_lowercase();
                if !host.is_empty() {
                    hosts.insert(host);
                }
            }
        }
    }

    hosts.into_iter().collect()
}

fn build_allowed_origins(effective: &Value) -> Vec<String> {
    let mut origins = HashSet::new();
    origins.insert("https://gemini.google.com".to_string());
    origins.insert("https://chatgpt.com".to_string());
    origins.insert("http://localhost".to_string());
    origins.insert("https://localhost".to_string());
    origins.insert("http://127.0.0.1".to_string());
    origins.insert("https://127.0.0.1".to_string());
    origins.insert("http://[::1]".to_string());
    origins.insert("https://[::1]".to_string());

    if let Some(mcp_url) = effective.get("mcpUrl").and_then(Value::as_str) {
        if let Ok(parsed) = Url::parse(mcp_url.trim()) {
            if matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some() {
                let origin = parsed.origin().ascii_serialization();
                if origin != "null" {
                    origins.insert(origin);
                }
            }
        }
    }

    origins.into_iter().collect()
}

fn is_loopback_origin_host(host: &str) -> bool {
    let normalized = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    normalized == "localhost" || normalized == "127.0.0.1" || normalized == "::1"
}

fn cors_origin_allowed(origin_value: &HeaderValue, allowed_origins: &[String]) -> bool {
    let Ok(origin_str) = origin_value.to_str() else {
        return false;
    };
    let Ok(origin_url) = Url::parse(origin_str.trim()) else {
        return false;
    };
    if !matches!(origin_url.scheme(), "http" | "https") {
        return false;
    }
    let Some(origin_host) = origin_url.host_str() else {
        return false;
    };
    let origin_host_norm = origin_host
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    let origin_port = origin_url.port_or_known_default();

    allowed_origins.iter().any(|allowed| {
        let Ok(allowed_url) = Url::parse(allowed) else {
            return false;
        };
        let Some(allowed_host) = allowed_url.host_str() else {
            return false;
        };
        let allowed_host_norm = allowed_host
            .trim_matches(|c| c == '[' || c == ']')
            .to_ascii_lowercase();
        if allowed_url.scheme() != origin_url.scheme() || allowed_host_norm != origin_host_norm {
            return false;
        }
        if is_loopback_origin_host(&allowed_host_norm) && allowed_url.port().is_none() {
            true
        } else {
            allowed_url.port_or_known_default() == origin_port
        }
    })
}

fn build_cors_layer(allowed_origins: Vec<String>) -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(move |origin, _| {
            cors_origin_allowed(origin, &allowed_origins)
        }))
        .allow_methods([Method::GET, Method::POST, Method::DELETE, Method::OPTIONS])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            HeaderName::from_static("mcp-session-id"),
            HeaderName::from_static("mcp-protocol-version"),
            HeaderName::from_static("last-event-id"),
        ])
        .expose_headers([
            HeaderName::from_static("mcp-session-id"),
            HeaderName::from_static("mcp-protocol-version"),
            header::WWW_AUTHENTICATE,
        ])
}

async fn normalize_mcp_headers(mut request: Request<axum::body::Body>, next: Next) -> Response {
    if request.method() == axum::http::Method::HEAD {
        return StatusCode::OK.into_response();
    }
    let accept_raw = request
        .headers()
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join(", ");
    if !accept_raw.is_empty() {
        let mut normalized = accept_raw.to_ascii_lowercase();
        let has_wildcard = normalized.contains("*/*");
        let has_json = normalized.contains("application/json");
        let has_sse = normalized.contains("text/event-stream");
        if has_wildcard {
            if !has_json {
                normalized.push_str(", application/json");
            }
            if !has_sse {
                normalized.push_str(", text/event-stream");
            }
        } else if has_json && !has_sse {
            normalized.push_str(", text/event-stream");
        }
        if normalized != accept_raw {
            if let Ok(value) = HeaderValue::from_str(&normalized) {
                request.headers_mut().insert(header::ACCEPT, value);
            }
        }
    }

    if let Some(ct_raw) = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(ToOwned::to_owned)
    {
        let normalized = if let Some((media, params)) = ct_raw.split_once(';') {
            format!("{};{}", media.trim().to_ascii_lowercase(), params)
        } else {
            ct_raw.trim().to_ascii_lowercase()
        };
        if normalized != ct_raw {
            if let Ok(value) = HeaderValue::from_str(&normalized) {
                request.headers_mut().insert(header::CONTENT_TYPE, value);
            }
        }
    }

    next.run(request).await
}

fn normalize_mcp_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "/" {
        String::new()
    } else if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    }
}

fn build_mcp_router(
    mcp_path: &str,
    mcp_service: StreamableHttpService<AuraMcpServer, LocalSessionManager>,
    web_state: Arc<WebState>,
    http_logger_state: crate::http_logger::HttpLoggerState,
    allowed_origins: Vec<String>,
) -> Router {
    let normalized_path = normalize_mcp_path(mcp_path);
    let nest_path = if normalized_path.is_empty() {
        "/"
    } else {
        normalized_path.as_str()
    };
    let protected = Router::new()
        .nest_service(nest_path, mcp_service)
        .route_layer(middleware::from_fn(normalize_mcp_headers))
        .route_layer(middleware::from_fn_with_state(
            web_state.clone(),
            authorize_mcp,
        ));
    let oauth = oauth_router(web_state, &normalized_path);
    Router::new()
        .merge(oauth)
        .merge(protected)
        .layer(middleware::from_fn_with_state(
            http_logger_state,
            crate::http_logger::log_http_request,
        ))
        .layer(build_cors_layer(allowed_origins))
}

impl RuntimeControl {
    fn new(config_path: PathBuf, auth: Arc<AuthStore>) -> Self {
        let initial_cfg = config::load_from(&config_path);
        let initial_debug = initial_cfg
            .get("debugMode")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let initial_profile = SecurityProfile::parse(
            initial_cfg
                .get("securityProfile")
                .and_then(Value::as_str)
                .unwrap_or("standard"),
        );
        Self {
            inner: Arc::new(Mutex::new(RuntimeInner {
                running: false,
                starting: false,
                startup_cancel: None,
                server_cancel: None,
                server_task: None,
                tunnel: None,
                pi: None,
                live_config: None,
                live_pi: None,
            })),
            pi_init: Arc::new(Mutex::new(())),
            config_write_lock: Arc::new(Mutex::new(())),
            debug_mode: Arc::new(AtomicBool::new(initial_debug)),
            config_path: Arc::new(config_path),
            auth,
            safety: Arc::new(SafetyControl::new(initial_profile)),
            cimd_cache: Arc::new(cimd::CimdCache::new()),
            app_handle: Arc::new(std::sync::RwLock::new(None)),
            #[cfg(test)]
            restart_hook: None,
        }
    }

    #[cfg(test)]
    fn new_for_test(
        config_path: PathBuf,
        running: bool,
        live_config: Arc<std::sync::RwLock<Value>>,
        live_pi: Arc<std::sync::RwLock<Option<Arc<PiBridge>>>>,
    ) -> Self {
        Self::new_for_test_with_auth_and_hook(
            config_path,
            running,
            live_config,
            live_pi,
            Arc::new(AuthStore::load_from(
                std::env::temp_dir().join(format!("aura-unused-auth-{}.json", Uuid::new_v4())),
            )),
            None,
        )
    }

    #[cfg(test)]
    fn new_for_test_with_auth_and_hook(
        config_path: PathBuf,
        running: bool,
        live_config: Arc<std::sync::RwLock<Value>>,
        live_pi: Arc<std::sync::RwLock<Option<Arc<PiBridge>>>>,
        auth: Arc<AuthStore>,
        restart_hook: Option<RestartHook>,
    ) -> Self {
        let current_pi = live_pi
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let initial_cfg = live_config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let initial_debug = initial_cfg
            .get("debugMode")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let initial_profile = SecurityProfile::parse(
            initial_cfg
                .get("securityProfile")
                .and_then(Value::as_str)
                .unwrap_or("standard"),
        );
        Self {
            inner: Arc::new(Mutex::new(RuntimeInner {
                running,
                starting: false,
                startup_cancel: None,
                server_cancel: None,
                server_task: None,
                tunnel: None,
                pi: current_pi,
                live_config: Some(live_config),
                live_pi: Some(live_pi),
            })),
            pi_init: Arc::new(Mutex::new(())),
            config_write_lock: Arc::new(Mutex::new(())),
            debug_mode: Arc::new(AtomicBool::new(initial_debug)),
            config_path: Arc::new(config_path),
            auth,
            safety: Arc::new(SafetyControl::new(initial_profile)),
            cimd_cache: Arc::new(cimd::CimdCache::new()),
            app_handle: Arc::new(std::sync::RwLock::new(None)),
            restart_hook,
        }
    }

    fn set_app_handle(&self, app: AppHandle) {
        if let Ok(mut guard) = self.app_handle.write() {
            *guard = Some(app);
        }
    }

    fn app_handle(&self) -> Option<AppHandle> {
        self.app_handle
            .read()
            .ok()
            .and_then(|guard| guard.clone())
    }

    fn config_path(&self) -> PathBuf {
        (*self.config_path).clone()
    }

    fn set_debug_mode(&self, enabled: bool) {
        self.debug_mode.store(enabled, Ordering::Relaxed);
    }

    async fn is_running(&self) -> bool {
        self.inner.lock().await.running
    }

    async fn oauth_summary(&self) -> Value {
        let active = self.auth.active_tokens().await;
        let sessions = active
            .iter()
            .map(|item| {
                json!({
                    "clientId": item.get("client_id").cloned().unwrap_or(Value::Null),
                    "issuedAt": item.get("issuedAt").cloned().unwrap_or(Value::Null),
                    "duration": item.get("duration").cloned().unwrap_or(Value::Null),
                })
            })
            .collect::<Vec<_>>();
        json!({
            "activeTokenCount": sessions.len(),
            "sessions": sessions,
        })
    }

    async fn sync_live_config(&self, raw_config: &Value) -> Value {
        let effective = config::effective(raw_config, None);
        self.set_debug_mode(
            effective
                .get("debugMode")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        );
        if let Some(profile_str) = effective.get("securityProfile").and_then(Value::as_str) {
            self.safety.set_profile(SecurityProfile::parse(profile_str));
        }
        let (lock, pi_lock) = {
            let guard = self.inner.lock().await;
            (guard.live_config.clone(), guard.live_pi.clone())
        };
        if let Some(lock) = lock {
            if let Ok(mut guard) = lock.write() {
                *guard = effective.clone();
            }
        }
        if let Some(pi_lock) = pi_lock {
            let pi_opt = pi_lock.read().ok().and_then(|guard| guard.clone());
            if let Some(pi) = pi_opt {
                pi.sync_sandbox_config(&effective);
            }
        }
        effective
    }

    async fn apply_prepared_set(&self, prepared: &config_tree::PreparedSet) -> Result<Value, String> {
        let _write_guard = self.config_write_lock.lock().await;
        let current = config::load_from(&self.config_path);
        let updated = config_tree::apply_set_to_config(current, prepared);
        config::write_to(&self.config_path, &updated).map_err(|error| error.to_string())?;
        Ok(self.sync_live_config(&updated).await)
    }

    fn host_tool_handler(&self) -> crate::pi::HostToolHandler {
        let ctrl = self.clone();
        Arc::new(move |name: String, args: Value| {
            let ctrl = ctrl.clone();
            Box::pin(async move {
                if name != "aura_config" {
                    return Err(format!("Unsupported host tool '{name}'."));
                }
                let started = std::time::Instant::now();
                let request: AuraConfigInput = serde_json::from_value(args)
                    .map_err(|error| format!("Invalid arguments for aura_config: {error}"))?;
                let (live_config, live_pi) = {
                    let inner = ctrl.inner.lock().await;
                    let cfg = inner.live_config.clone().unwrap_or_else(|| {
                        Arc::new(std::sync::RwLock::new(config::effective(
                            &config::load_from(&ctrl.config_path),
                            None,
                        )))
                    });
                    let pi = inner
                        .live_pi
                        .clone()
                        .unwrap_or_else(|| Arc::new(std::sync::RwLock::new(inner.pi.clone())));
                    (cfg, pi)
                };
                let (log_params, outcome) = run_aura_config_with_logging_prep(
                    &live_config,
                    &live_pi,
                    Some(&ctrl),
                    request,
                )
                .await;
                let duration = started.elapsed().as_millis() as u64;
                let app = ctrl.app_handle();
                match outcome {
                    Ok(payload) => {
                        let text = serde_json::to_string_pretty(&payload)
                            .unwrap_or_else(|_| payload.to_string());
                        emit_mcp_tool_log(
                            app.as_ref(),
                            "aura_config",
                            log_params,
                            "Success",
                            Some(bounded_log_text(&text)),
                            None,
                            duration,
                            None,
                        );
                        Ok(payload)
                    }
                    Err(error) => {
                        emit_mcp_tool_log(
                            app.as_ref(),
                            "aura_config",
                            log_params,
                            "Error",
                            None,
                            Some(error.clone()),
                            duration,
                            None,
                        );
                        Err(error)
                    }
                }
            })
        })
    }

    async fn reload_pi_inner(
        &self,
        app: Option<&AppHandle>,
        probe_when_disabled: bool,
    ) -> Result<PiReloadOutcome, String> {
        let mut stored = config::load_from(&self.config_path);
        if let Some(app) = app {
            ensure_environment_path(Some(app), &mut stored, &self.config_path).await;
        }
        let effective = config::effective(&stored, None);
        self.set_debug_mode(
            effective
                .get("debugMode")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        );

        let _init_guard = self.pi_init.lock().await;
        let (running, live_cfg_slot, live_pi_slot) = {
            let inner = self.inner.lock().await;
            (
                inner.running,
                inner.live_config.clone(),
                inner.live_pi.clone(),
            )
        };

        if let Some(cfg_lock) = live_cfg_slot {
            if let Ok(mut guard) = cfg_lock.write() {
                *guard = effective.clone();
            }
        }

        let pi_enabled = effective
            .get("piEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        if running && pi_enabled {
            let handler = self.host_tool_handler();
            match PiBridge::initialize_with_handler_and_safety(
                &effective,
                Some(handler),
                self.safety.clone(),
            )
            .await
            {
                Ok(bridge) => {
                    let bridge = Arc::new(bridge);
                    let outcome = PiReloadOutcome {
                        available: true,
                        active: true,
                        enabled: true,
                        version: Some(bridge.version.clone()),
                        node_version: Some(bridge.node_version.clone()),
                        tool_count: bridge.tools.len(),
                        allowed_tool_count: bridge.allowed_tool_count(),
                        mcp_servers: (*bridge.mcp_servers).clone(),
                        skill_count: bridge.skills.len(),
                        tools: (*bridge.tools).clone(),
                        error: None,
                        effective_config: effective.clone(),
                    };
                    let old_pi = {
                        let mut inner = self.inner.lock().await;
                        if inner.running {
                            if let Some(ref pi_lock) = live_pi_slot {
                                if let Ok(mut guard) = pi_lock.write() {
                                    *guard = Some(bridge.clone());
                                }
                            }
                            inner.pi.replace(bridge.clone())
                        } else {
                            Some(bridge.clone())
                        }
                    };
                    // Blue-Green Pi Reload: swap live_pi immediately and defer old bridge shutdown
                    // so in-flight hostToolResponse / codemode calls return cleanly to the MCP client.
                    if let Some(old) = old_pi {
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_millis(450)).await;
                            old.shutdown().await;
                        });
                    }
                    if let Some(app) = app {
                        emit_runtime(
                            app,
                            "info",
                            &format!(
                                "Pi bridge hot-reloaded (blue-green): {} tools, {} MCP servers, {} skills (Pi {}, Node {}).",
                                bridge.allowed_tool_count(),
                                bridge.mcp_servers.len(),
                                bridge.skills.len(),
                                bridge.version,
                                bridge.node_version
                            ),
                        );
                    }
                    return Ok(outcome);
                }
                Err(error) => {
                    if let Some(app) = app {
                        emit_runtime(
                            app,
                            "error",
                            &format!("Pi bridge hot-reload failed: {error}"),
                        );
                    }
                    return Ok(PiReloadOutcome {
                        available: false,
                        active: false,
                        enabled: true,
                        version: None,
                        node_version: None,
                        tool_count: 0,
                        allowed_tool_count: 0,
                        mcp_servers: Vec::new(),
                        skill_count: 0,
                        tools: Vec::new(),
                        error: Some(error),
                        effective_config: effective,
                    });
                }
            }
        }

        if running && !pi_enabled {
            let old_pi = {
                let mut inner = self.inner.lock().await;
                if let Some(ref pi_lock) = live_pi_slot {
                    if let Ok(mut guard) = pi_lock.write() {
                        *guard = None;
                    }
                }
                inner.pi.take()
            };
            if let Some(old) = old_pi {
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(450)).await;
                    old.shutdown().await;
                });
            }
            if !probe_when_disabled {
                if let Some(app) = app {
                    emit_runtime(app, "info", "Pi bridge disabled; switched to Core mode.");
                }
                return Ok(PiReloadOutcome {
                    available: false,
                    active: false,
                    enabled: false,
                    version: None,
                    node_version: None,
                    tool_count: 0,
                    allowed_tool_count: 0,
                    mcp_servers: Vec::new(),
                    skill_count: 0,
                    tools: Vec::new(),
                    error: None,
                    effective_config: effective,
                });
            }
        }

        if !running && !pi_enabled && !probe_when_disabled {
            return Ok(PiReloadOutcome {
                available: false,
                active: false,
                enabled: false,
                version: None,
                node_version: None,
                tool_count: 0,
                allowed_tool_count: 0,
                mcp_servers: Vec::new(),
                skill_count: 0,
                tools: Vec::new(),
                error: None,
                effective_config: effective,
            });
        }

        match PiBridge::initialize_with_handler(&effective, None).await {
            Ok(pi) => {
                let outcome = PiReloadOutcome {
                    available: true,
                    active: false,
                    enabled: pi_enabled,
                    version: Some(pi.version.clone()),
                    node_version: Some(pi.node_version.clone()),
                    tool_count: pi.tools.len(),
                    allowed_tool_count: pi.allowed_tool_count(),
                    mcp_servers: (*pi.mcp_servers).clone(),
                    skill_count: pi.skills.len(),
                    tools: (*pi.tools).clone(),
                    error: None,
                    effective_config: effective,
                };
                pi.shutdown().await;
                Ok(outcome)
            }
            Err(error) => Ok(PiReloadOutcome {
                available: false,
                active: false,
                enabled: pi_enabled,
                version: None,
                node_version: None,
                tool_count: 0,
                allowed_tool_count: 0,
                mcp_servers: Vec::new(),
                skill_count: 0,
                tools: Vec::new(),
                error: Some(error),
                effective_config: effective,
            }),
        }
    }

    fn can_schedule_restart(&self) -> bool {
        #[cfg(test)]
        if self.restart_hook.is_some() {
            return true;
        }
        self.app_handle().is_some()
    }

    async fn schedule_delayed_restart(
        &self,
        target: config_tree::RestartTarget,
    ) -> Result<Value, String> {
        const DELAY_MS: u64 = 250;
        if !self.can_schedule_restart() {
            return Err("Runtime handle is unavailable to schedule restart.".into());
        }
        let target_label = target.as_str().to_string();
        let ctrl = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(DELAY_MS)).await;
            #[cfg(test)]
            if let Some(hook) = &ctrl.restart_hook {
                hook(target_label.clone());
                return;
            }
            if let Some(app) = ctrl.app_handle() {
                if let Err(error) = ctrl.restart(&app).await {
                    emit_runtime(
                        &app,
                        "error",
                        &format!("Delayed {target_label} restart failed: {error}"),
                    );
                }
            }
        });
        Ok(json!({
            "ok": true,
            "action": "restart",
            "target": target.as_str(),
            "scheduled": true,
            "delayMs": DELAY_MS,
        }))
    }

    async fn reload_for_mcp(&self, target: config_tree::ReloadTarget) -> Result<Value, String> {
        let app = self.app_handle();
        match target {
            config_tree::ReloadTarget::Config => {
                let stored = config::load_from(&self.config_path);
                let effective = self.sync_live_config(&stored).await;
                let active_pi = self.inner.lock().await.pi.clone();
                if let Some(app) = app.as_ref() {
                    emit_runtime(app, "info", "Aura configuration synced from disk.");
                }
                Ok(json!({
                    "target": "config",
                    "reloaded": ["config"],
                    "config": mcp_config_summary(&effective, active_pi.as_deref(), &self.config_path),
                }))
            }
            config_tree::ReloadTarget::Pi => {
                let outcome = self.reload_pi_inner(app.as_ref(), false).await?;
                let mut result = outcome.to_mcp_summary();
                if let Some(obj) = result.as_object_mut() {
                    obj.insert("target".into(), Value::String("pi".into()));
                    obj.insert("reloaded".into(), json!(["pi"]));
                }
                Ok(result)
            }
            config_tree::ReloadTarget::Tunnel => {
                let scheduled = self
                    .schedule_delayed_restart(config_tree::RestartTarget::Tunnel)
                    .await?;
                Ok(json!({
                    "ok": true,
                    "target": "tunnel",
                    "reloaded": ["tunnel"],
                    "scheduled": scheduled["scheduled"],
                    "delayMs": scheduled["delayMs"],
                }))
            }
            config_tree::ReloadTarget::All => {
                let outcome = self.reload_pi_inner(app.as_ref(), false).await?;
                let active_pi = self.inner.lock().await.pi.clone();
                let tunnel_scheduled = if self.can_schedule_restart() {
                    self.schedule_delayed_restart(config_tree::RestartTarget::All)
                        .await
                        .is_ok()
                } else {
                    false
                };
                let mut result = outcome.to_mcp_summary();
                if let Some(obj) = result.as_object_mut() {
                    obj.insert("target".into(), Value::String("all".into()));
                    obj.insert("reloaded".into(), json!(["config", "pi", "tunnel"]));
                    obj.insert("tunnelRestartScheduled".into(), Value::Bool(tunnel_scheduled));
                    if tunnel_scheduled {
                        obj.insert("delayMs".into(), json!(250));
                    }
                    obj.insert(
                        "config".into(),
                        mcp_config_summary(
                            &outcome.effective_config,
                            active_pi.as_deref(),
                            &self.config_path,
                        ),
                    );
                }
                Ok(result)
            }
        }
    }

    async fn start(&self, app: &AppHandle) -> Result<bool, String> {
        self.set_app_handle(app.clone());
        let startup_token = CancellationToken::new();

        loop {
            let should_wait = {
                let mut inner = self.inner.lock().await;
                if inner.running {
                    return Ok(true);
                }
                if inner.starting {
                    if let Some(cancel) = &inner.startup_cancel {
                        cancel.cancel();
                    }
                    true
                } else {
                    inner.starting = true;
                    inner.startup_cancel = Some(startup_token.clone());
                    false
                }
            };
            if !should_wait {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        let result = async {
            let mut stored_config = config::load_from(&self.config_path);
            ensure_environment_path(Some(app), &mut stored_config, &self.config_path).await;
            let mut effective = config::effective(&stored_config, None);
            self.set_debug_mode(
                effective
                    .get("debugMode")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            );
            let host = effective
                .get("listenHost")
                .and_then(Value::as_str)
                .unwrap_or("127.0.0.1")
                .to_string();
            let port = effective
                .get("listenPort")
                .and_then(Value::as_u64)
                .unwrap_or(3000) as u16;
            let mcp_path = effective
                .get("mcpPath")
                .and_then(Value::as_str)
                .unwrap_or("/mcp")
                .to_string();
            let mode = effective
                .get("tunnelMode")
                .and_then(Value::as_str)
                .unwrap_or("cloudflare-named")
                .to_string();
            if mode == "openai" && !loopback_listen_host(&host) {
                return Err(
                    "OpenAI Secure Tunnel mode requires Aura MCP to listen on a loopback address."
                        .into(),
                );
            }
            if mode == "tailscale-funnel" && !loopback_listen_host(&host) {
                return Err(
                    "Tailscale Funnel mode requires Aura MCP to listen on a loopback address (e.g. 127.0.0.1)."
                        .into(),
                );
            }
            if mode == "tailscale-funnel" {
                let funnel_port = match effective.get("funnelPort") {
                    None | Some(Value::Null) => 443u16,
                    Some(val) => config::parse_funnel_port(Some(val)).ok_or_else(|| {
                        "Invalid Tailscale Funnel port. Allowed ports are 443, 8443, or 10000."
                            .to_string()
                    })?,
                };
                let configured_bin = effective
                    .get("binaryPath")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let env_path = configured_environment_path(&effective);
                let ts_status = inspect_tailscale_status_impl(
                    Some(configured_bin),
                    Some(funnel_port),
                    env_path,
                )
                .await;
                if !ts_status.installed {
                    return Err(ts_status.error.unwrap_or_else(|| {
                        "Tailscale CLI not found. Install Tailscale or configure Tunnel Binary Path in Network & Tunnel."
                            .into()
                    }));
                }
                if ts_status.backend_state.as_deref() != Some("Running") {
                    return Err(ts_status.error.unwrap_or_else(|| {
                        "Tailscale is not running. Start Tailscale and sign in (e.g. run 'tailscale up')."
                            .into()
                    }));
                }
                let funnel_url = ts_status.url.ok_or_else(|| {
                    ts_status.error.unwrap_or_else(|| {
                        "Tailscale MagicDNS *.ts.net domain is unavailable. Enable MagicDNS and HTTPS Certificates in Tailscale Admin Console."
                            .into()
                    })
                })?;
                if let Some(obj) = effective.as_object_mut() {
                    obj.insert("mcpUrl".into(), Value::String(funnel_url.clone()));
                    obj.insert("funnelPort".into(), json!(funnel_port));
                }
                stored_config = config::update_provider(
                    stored_config,
                    "tailscale-funnel",
                    &json!({"mcpUrl": funnel_url, "funnelPort": funnel_port}),
                );
                let _ = config::write_to(&self.config_path, &stored_config);
                let _ = app.emit("url-updated", funnel_url.clone());
                emit_tunnel(
                    app,
                    "info",
                    &format!("Resolved Tailscale Funnel endpoint: {funnel_url}"),
                );
            }

            emit_runtime(
                app,
                "info",
                &format!("Starting Aura MCP on {host}:{port}{mcp_path}"),
            );

            let pi = if effective
                .get("piEnabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                let _init_guard = self.pi_init.lock().await;
                let handler = self.host_tool_handler();
                let bridge = tokio::select! {
                    _ = startup_token.cancelled() => {
                        return Err("Aura startup cancelled.".to_string());
                    }
                    result = PiBridge::initialize_with_handler_and_safety(
                        &effective,
                        Some(handler),
                        self.safety.clone(),
                    ) => {
                        result.map_err(|error| format!("Pi bridge initialization failed: {error}"))?
                    }
                };
                let bridge = Arc::new(bridge);
                emit_runtime(
                    app,
                    "info",
                    &format!(
                        "Pi bridge ready: {} tools, {} skills (Pi {}, Node {}).",
                        bridge.allowed_tool_count(),
                        bridge.skills.len(),
                        bridge.version,
                        bridge.node_version
                    ),
                );
                Some(bridge)
            } else {
                None
            };

            if startup_token.is_cancelled() {
                return Err("Aura startup cancelled.".into());
            }

            let allowed_hosts = build_allowed_hosts(&effective);
            let allowed_origins = build_allowed_origins(&effective);
            let mut stream_config = StreamableHttpServerConfig::default()
                .with_legacy_session_mode(false)
                .with_json_response(true)
                .with_sse_retry(None)
                .with_allowed_origins(allowed_origins.clone());
            if mode == "cloudflare-quick" {
                stream_config = stream_config.disable_allowed_hosts();
            } else {
                stream_config = stream_config.with_allowed_hosts(allowed_hosts);
            }
            let live_config = Arc::new(std::sync::RwLock::new(effective.clone()));
            let live_pi = Arc::new(std::sync::RwLock::new(pi.clone()));
            let service_config = live_config.clone();
            let service_pi = live_pi.clone();
            let service_control = self.clone();
            let mcp_service: StreamableHttpService<AuraMcpServer, LocalSessionManager> =
                StreamableHttpService::new(
                    {
                        let app = app.clone();
                        move || {
                            Ok(AuraMcpServer::new_live(
                                Some(app.clone()),
                                service_config.clone(),
                                service_pi.clone(),
                                service_control.clone(),
                            ))
                        }
                    },
                    Default::default(),
                    stream_config,
                );

            let cimd_allowed_hosts = effective
                .get("cimdAllowedHosts")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let web_state = Arc::new(WebState {
                auth: self.auth.clone(),
                mode: mode.clone(),
                resource_url: Arc::new(std::sync::RwLock::new(resource_url_from_config(
                    &effective, &mcp_path,
                ))),
                admin_secret_marker: effective
                    .get("adminSecret")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                oauth_client_id: effective
                    .get("oauthClientId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned),
                oauth_client_secret_marker: effective
                    .get("oauthClientSecret")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned),
                safety: self.safety.clone(),
                cimd_cache: self.cimd_cache.clone(),
                cimd_allowed_hosts,
            });
            let http_logger_state = crate::http_logger::HttpLoggerState {
                app: Some(app.clone()),
                debug_mode: self.debug_mode.clone(),
            };
            let router = build_mcp_router(
                &mcp_path,
                mcp_service,
                web_state.clone(),
                http_logger_state,
                allowed_origins,
            );

            if startup_token.is_cancelled() {
                return Err("Aura startup cancelled.".into());
            }

            let address: SocketAddr = format!("{host}:{port}")
                .parse()
                .map_err(|error| format!("Invalid listen address: {error}"))?;
            let listener = tokio::net::TcpListener::bind(address)
                .await
                .map_err(|error| format!("Failed to listen on {address}: {error}"))?;
            let cancel = CancellationToken::new();
            let server_cancel = cancel.clone();
            let app_for_server = app.clone();
            let task = tokio::spawn(async move {
                if let Err(error) = axum::serve(listener, router)
                    .with_graceful_shutdown(server_cancel.cancelled_owned())
                    .await
                {
                    emit_runtime(
                        &app_for_server,
                        "error",
                        &format!("MCP server stopped: {error}"),
                    );
                }
            });

            let tunnel_result = tokio::select! {
                _ = startup_token.cancelled() => {
                    Err("Aura startup cancelled.".to_string())
                }
                result = start_tunnel(app, &effective, Some(web_state.clone())) => {
                    result.map_err(|error| format!("Failed to start tunnel: {error}"))
                }
            };
            let mut tunnel = match tunnel_result {
                Ok(tunnel) => tunnel,
                Err(error) => {
                    cancel.cancel();
                    let _ = task.await;
                    return Err(error);
                }
            };

            if startup_token.is_cancelled() {
                cancel.cancel();
                if let Some(child) = tunnel.as_mut() {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                }
                let _ = task.await;
                return Err("Aura startup cancelled.".into());
            }

            Ok::<_, String>((cancel, task, tunnel, pi, live_config, live_pi))
        }
        .await;

        match result {
            Ok((cancel, task, mut tunnel, pi, live_config, live_pi)) => {
                if startup_token.is_cancelled() {
                    cancel.cancel();
                    if let Some(child) = tunnel.as_mut() {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                    }
                    let _ = task.await;
                    if let Some(pi) = pi {
                        pi.shutdown().await;
                    }
                    let mut inner = self.inner.lock().await;
                    inner.running = false;
                    inner.starting = false;
                    inner.startup_cancel = None;
                    drop(inner);
                    let _ = app.emit("service-state-changed", false);
                    emit_runtime(app, "warn", "Aura startup was cancelled.");
                    return Err("Aura startup cancelled.".into());
                }

                let mut inner = self.inner.lock().await;
                inner.server_cancel = Some(cancel);
                inner.server_task = Some(task);
                inner.tunnel = tunnel;
                inner.pi = pi;
                inner.live_config = Some(live_config);
                inner.live_pi = Some(live_pi);
                inner.running = true;
                inner.starting = false;
                inner.startup_cancel = None;
                drop(inner);
                let _ = app.emit("service-state-changed", true);
                emit_runtime(app, "info", "Aura MCP services are running.");
                Ok(true)
            }
            Err(error) => {
                let mut inner = self.inner.lock().await;
                inner.running = false;
                inner.starting = false;
                inner.startup_cancel = None;
                drop(inner);
                let _ = app.emit("service-state-changed", false);
                if error != "Aura startup cancelled." {
                    emit_runtime(app, "error", &format!("Aura startup failed: {error}"));
                } else {
                    emit_runtime(app, "warn", "Aura startup was cancelled.");
                }
                Err(error)
            }
        }
    }

    async fn stop(&self, app: &AppHandle) -> Result<bool, String> {
        self.set_app_handle(app.clone());
        let (cancel, task, mut tunnel, pi) = {
            let mut inner = self.inner.lock().await;
            if inner.starting {
                if let Some(cancel) = inner.startup_cancel.take() {
                    cancel.cancel();
                }
            }
            if !inner.running {
                return Ok(false);
            }
            inner.running = false;
            inner.live_config = None;
            inner.live_pi = None;
            (
                inner.server_cancel.take(),
                inner.server_task.take(),
                inner.tunnel.take(),
                inner.pi.take(),
            )
        };
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        if let Some(mut child) = tunnel.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        clear_tunnel_pid_file();
        if let Some(task) = task {
            let _ = task.await;
        }
        if let Some(pi) = pi {
            pi.shutdown().await;
        }
        let _ = app.emit("service-state-changed", false);
        emit_runtime(app, "info", "Aura MCP services stopped.");
        Ok(false)
    }

    async fn restart(&self, app: &AppHandle) -> Result<bool, String> {
        if self.is_running().await {
            self.stop(app).await?;
        }
        self.start(app).await
    }
}

impl RuntimeManager {
    pub fn new() -> Self {
        let auth = Arc::new(AuthStore::load());
        Self {
            control: RuntimeControl::new(config::config_path(), auth.clone()),
            auth,
        }
    }

    pub fn set_app_handle(&self, app: AppHandle) {
        self.control.set_app_handle(app);
    }

    pub fn set_debug_mode(&self, enabled: bool) {
        self.control.set_debug_mode(enabled);
    }

    pub async fn sync_live_config(&self, raw_config: &Value) {
        let _ = self.control.sync_live_config(raw_config).await;
    }

    pub fn safety_state(&self) -> Value {
        self.control.safety.snapshot()
    }

    pub fn set_kill_switch(&self, app: &AppHandle, engaged: bool) -> Value {
        let changed = self.control.safety.set_kill_switch(engaged);
        let snapshot = self.control.safety.snapshot();
        if changed {
            emit_runtime(
                app,
                if engaged { "warn" } else { "info" },
                if engaged {
                    "Emergency Kill Switch ENGAGED: all MCP requests paused (HTTP 503) and active executions aborted."
                } else {
                    "Emergency Kill Switch disengaged: MCP traffic resumed."
                },
            );
        }
        let _ = app.emit("safety-state-changed", snapshot.clone());
        snapshot
    }

    pub async fn set_security_profile(
        &self,
        app: &AppHandle,
        profile_raw: &str,
    ) -> Result<Value, String> {
        let profile = SecurityProfile::parse(profile_raw);
        let changed = self.control.safety.set_profile(profile);
        {
            let _write_guard = self.control.config_write_lock.lock().await;
            let current = config::load_from(&self.control.config_path);
            let updated = config::update(
                current,
                &json!({ "securityProfile": profile.as_str() }),
            );
            config::write_to(&self.control.config_path, &updated)
                .map_err(|error| error.to_string())?;
            let _ = self.control.sync_live_config(&updated).await;
        }
        let snapshot = self.control.safety.snapshot();
        if changed {
            emit_runtime(
                app,
                "info",
                &format!(
                    "Safety profile hot-switched to '{}' (no tunnel or OAuth restart required).",
                    profile.as_str()
                ),
            );
        }
        let _ = app.emit("safety-state-changed", snapshot.clone());
        Ok(snapshot)
    }

    pub async fn is_running(&self) -> bool {
        self.control.is_running().await
    }

    pub async fn start(&self, app: &AppHandle) -> Result<bool, String> {
        self.control.start(app).await
    }

    pub async fn stop(&self, app: &AppHandle) -> Result<bool, String> {
        self.control.stop(app).await
    }

    pub async fn pi_capabilities(&self) -> Value {
        let cfg = config::effective(&config::load_from(&self.control.config_path), None);
        // Do not return disabled just because it's turned off in settings,
        // the user is trying to inspect the available tools in the UI.

        let existing = self.control.inner.lock().await.pi.clone();
        if let Some(pi) = existing {
            return pi_capabilities_value(&pi);
        }

        let _init_guard = self.control.pi_init.lock().await;
        let recheck = self.control.inner.lock().await.pi.clone();
        if let Some(pi) = recheck {
            return pi_capabilities_value(&pi);
        }

        // Temporarily instantiate to probe tools
        match PiBridge::initialize(&cfg).await {
            Ok(pi) => {
                let val = pi_capabilities_value(&pi);
                pi.shutdown().await;
                val
            }
            Err(error) => json!({
                "available": false,
                "version": null,
                "tools": [],
                "error": error
            }),
        }
    }

    pub async fn reload_pi(&self, app: &AppHandle) -> Result<Value, String> {
        self.set_app_handle(app.clone());
        let outcome = self.control.reload_pi_inner(Some(app), true).await?;
        Ok(outcome.to_ui_capabilities())
    }

    pub async fn restart(&self, app: &AppHandle) -> Result<bool, String> {
        self.control.restart(app).await
    }
}

fn pi_capabilities_value(pi: &PiBridge) -> Value {
    json!({
        "available": true,
        "version": pi.version,
        "tools": pi.tools.as_ref(),
        "mcpServers": pi.mcp_servers.as_ref(),
        "error": null
    })
}

fn oauth_router(state: Arc<WebState>, mcp_path: &str) -> Router {
    let mcp_path = normalize_mcp_path(mcp_path);
    let mut router = Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(protected_metadata_handler),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(authorization_metadata_handler),
        )
        .route(
            "/.well-known/openid-configuration",
            get(authorization_metadata_handler),
        )
        .route(&format!("{mcp_path}/oauth/register"), post(register_client))
        .route(
            &format!("{mcp_path}/oauth/authorize"),
            get(authorize_get).post(authorize_post),
        )
        .route(&format!("{mcp_path}/oauth/token"), post(token_exchange));

    if !mcp_path.is_empty() {
        router = router
            .route(
                &format!("/.well-known/oauth-protected-resource{mcp_path}"),
                get(protected_metadata_handler),
            )
            .route(
                &format!("/.well-known/oauth-authorization-server{mcp_path}"),
                get(authorization_metadata_handler),
            )
            .route(
                &format!("/.well-known/openid-configuration{mcp_path}"),
                get(authorization_metadata_handler),
            )
            .route(
                &format!("{mcp_path}/.well-known/oauth-protected-resource"),
                get(protected_metadata_handler),
            )
            .route(
                &format!("{mcp_path}/.well-known/oauth-authorization-server"),
                get(authorization_metadata_handler),
            )
            .route(
                &format!("{mcp_path}/.well-known/openid-configuration"),
                get(authorization_metadata_handler),
            );
    }

    router.with_state(state)
}

pub(crate) fn emit_runtime(app: &AppHandle, level: &str, message: &str) {
    let entry = json!({
        "timestamp": now_ms(),
        "level": level,
        "source": "App",
        "message": crate::http_logger::redact_sensitive_text(message),
        "detail": null
    });
    push_recent_log("runtime", &entry);
    let _ = app.emit("runtime-log", entry);
}

fn emit_tunnel(app: &AppHandle, level: &str, message: &str) {
    let entry = json!({
        "timestamp": now_ms(),
        "level": level,
        "source": "Tunnel",
        "message": crate::http_logger::redact_sensitive_text(message),
        "detail": null
    });
    push_recent_log("tunnel", &entry);
    let _ = app.emit("tunnel-log", entry);
}

fn locate_binary(mode: &str, configured: &str, environment_path: Option<&str>) -> Option<PathBuf> {
    platform::locate_tunnel_binary(mode, configured, environment_path)
}

fn local_origin_host(host: &str) -> &str {
    if host == "0.0.0.0" || host == "::" {
        "127.0.0.1"
    } else {
        host
    }
}

fn apply_cloudflare_ingress_override(effective: &Value) -> Result<Option<String>, String> {
    let config_path = effective
        .get("cfConfigPath")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if config_path.is_empty() {
        return Err(
            "Cloudflare Config Path cannot be empty in cloudflare-named mode. Select your cloudflared config.yml in Network & Tunnel."
                .to_string(),
        );
    }
    let path = platform::expand_home(config_path);
    let source = fs::read_to_string(&path)
        .map_err(|error| format!("Failed to read Cloudflare config '{}': {error}", path.display()))?;
    let mut yaml: serde_yaml::Value = serde_yaml::from_str(&source)
        .map_err(|error| format!("Failed to parse Cloudflare config '{}': {error}", path.display()))?;
    let Some(ingress) = yaml
        .get_mut("ingress")
        .and_then(serde_yaml::Value::as_sequence_mut)
    else {
        return Err(format!(
            "Cloudflare config '{}' has no valid ingress rules.",
            path.display()
        ));
    };

    let mcp_url = effective
        .get("mcpUrl")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if mcp_url.is_empty() {
        return Ok(Some(
            "MCP Endpoint URL is empty; skipped Cloudflare ingress port sync.".to_string(),
        ));
    }
    let normalized = if !mcp_url.contains("://") {
        format!("https://{mcp_url}")
    } else {
        mcp_url.to_string()
    };
    let hostname = Url::parse(&normalized)
        .ok()
        .and_then(|url| url.host_str().map(ToOwned::to_owned))
        .unwrap_or_default();
    if hostname.is_empty() || hostname.eq_ignore_ascii_case("mcp.yourdomain.com") {
        return Ok(Some(format!(
            "MCP Endpoint URL '{}' has no custom hostname; skipped Cloudflare ingress port sync.",
            mcp_url
        )));
    }

    let host = effective
        .get("listenHost")
        .and_then(Value::as_str)
        .unwrap_or("127.0.0.1");
    let port = effective
        .get("listenPort")
        .and_then(Value::as_u64)
        .unwrap_or(3000);
    let service = format!("http://{}:{port}", local_origin_host(host));
    let mut matched = false;
    let mut changed = false;
    for rule in ingress {
        let Some(map) = rule.as_mapping_mut() else {
            continue;
        };
        let key = serde_yaml::Value::String("hostname".into());
        let Some(rule_host) = map.get(&key).and_then(serde_yaml::Value::as_str) else {
            continue;
        };
        if !rule_host.trim().eq_ignore_ascii_case(&hostname) {
            continue;
        }
        matched = true;
        let service_key = serde_yaml::Value::String("service".into());
        if map.get(&service_key).and_then(serde_yaml::Value::as_str) != Some(service.as_str()) {
            map.insert(service_key, serde_yaml::Value::String(service.clone()));
            changed = true;
        }
    }
    if !matched {
        return Ok(Some(format!(
            "No matching ingress rule for hostname '{}' found in '{}'; local port override was not applied.",
            hostname,
            path.display()
        )));
    }
    if changed {
        let backup = PathBuf::from(format!("{}.aura-backup", path.display()));
        if !backup.exists() {
            let _ = fs::copy(&path, &backup);
        }
        let serialized = serde_yaml::to_string(&yaml).map_err(|error| {
            format!(
                "Failed to serialize Cloudflare config '{}': {error}",
                path.display()
            )
        })?;
        fs::write(&path, serialized).map_err(|error| {
            format!(
                "Failed to write Cloudflare config '{}': {error}",
                path.display()
            )
        })?;
    }
    Ok(None)
}

fn prepare_cloudflare_named_tunnel(effective: &Value) -> Result<(Vec<String>, Option<String>), String> {
    let config_path = effective
        .get("cfConfigPath")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if config_path.is_empty() {
        return Err(
            "Cloudflare Config Path cannot be empty in cloudflare-named mode. Select your cloudflared config.yml in Network & Tunnel."
                .to_string(),
        );
    }
    let warning = apply_cloudflare_ingress_override(effective)?;
    let expanded_cf = platform::expand_home(config_path);
    Ok((
        vec![
            "tunnel".to_string(),
            "--protocol".to_string(),
            "http2".to_string(),
            "--config".to_string(),
            expanded_cf.to_string_lossy().to_string(),
            "run".to_string(),
        ],
        warning,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TailscaleStatusSnapshot {
    pub installed: bool,
    pub binary_path: Option<String>,
    pub backend_state: Option<String>,
    pub dns_name: Option<String>,
    pub url: Option<String>,
    pub error: Option<String>,
}

pub(crate) fn build_tailscale_funnel_url(dns_name: &str, funnel_port: u16) -> Result<String, String> {
    if !matches!(funnel_port, 443 | 8443 | 10000) {
        return Err(format!(
            "Invalid Tailscale Funnel port {funnel_port}. Allowed ports are 443, 8443, or 10000."
        ));
    }
    let cleaned = dns_name.trim().trim_end_matches('.').to_ascii_lowercase();
    if cleaned.is_empty()
        || !cleaned.ends_with(".ts.net")
        || cleaned.contains('/')
        || cleaned.chars().any(char::is_whitespace)
    {
        return Err(format!(
            "Invalid Tailscale DNSName '{dns_name}': expected a *.ts.net domain."
        ));
    }
    if funnel_port == 443 {
        Ok(format!("https://{cleaned}"))
    } else {
        Ok(format!("https://{cleaned}:{funnel_port}"))
    }
}

pub(crate) fn parse_tailscale_status_json(
    raw: &str,
    funnel_port: u16,
) -> Result<(String, Option<String>, Option<String>), String> {
    let parsed: Value = serde_json::from_str(raw)
        .map_err(|error| format!("Failed to parse 'tailscale status --json' output: {error}"))?;
    let backend_state = parsed
        .get("BackendState")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let dns_name = parsed
        .pointer("/Self/DNSName")
        .and_then(Value::as_str)
        .map(|s| s.trim().trim_end_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s.ends_with(".ts.net") && !s.contains('/') && !s.chars().any(char::is_whitespace));
    let url = match dns_name.as_deref() {
        Some(dns) => Some(build_tailscale_funnel_url(dns, funnel_port)?),
        None => None,
    };
    Ok((backend_state, dns_name, url))
}

pub(crate) async fn inspect_tailscale_status_impl(
    binary_path: Option<&str>,
    funnel_port: Option<u16>,
    environment_path: Option<&str>,
) -> TailscaleStatusSnapshot {
    let port = match funnel_port {
        Some(p) if matches!(p, 443 | 8443 | 10000) => p,
        Some(other) => {
            return TailscaleStatusSnapshot {
                installed: false,
                binary_path: None,
                backend_state: None,
                dns_name: None,
                url: None,
                error: Some(format!(
                    "Invalid Tailscale Funnel port {other}. Allowed ports are 443, 8443, or 10000."
                )),
            };
        }
        None => 443,
    };

    let configured = binary_path.unwrap_or_default();
    let Some(binary) = locate_binary("tailscale-funnel", configured, environment_path) else {
        return TailscaleStatusSnapshot {
            installed: false,
            binary_path: None,
            backend_state: None,
            dns_name: None,
            url: None,
            error: Some(
                "Tailscale CLI not found. Install Tailscale or configure Tunnel Binary Path in Network & Tunnel."
                    .into(),
            ),
        };
    };
    let binary_str = binary.to_string_lossy().to_string();

    let mut command = platform::background_tokio_command(&binary);
    if let Some(path) = environment_path {
        command.env("PATH", path);
    }
    command
        .args(["status", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let output = match tokio::time::timeout(Duration::from_secs(5), command.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            return TailscaleStatusSnapshot {
                installed: true,
                binary_path: Some(binary_str),
                backend_state: None,
                dns_name: None,
                url: None,
                error: Some(format!("Failed to execute 'tailscale status --json': {error}")),
            };
        }
        Err(_) => {
            return TailscaleStatusSnapshot {
                installed: true,
                binary_path: Some(binary_str),
                backend_state: None,
                dns_name: None,
                url: None,
                error: Some(
                    "Timed out running 'tailscale status --json' (5s). Ensure Tailscale is running."
                        .into(),
                ),
            };
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    match parse_tailscale_status_json(&stdout, port) {
        Ok((backend_state, dns_name, url)) => {
            let state_opt = (!backend_state.is_empty()).then_some(backend_state.clone());
            let error = if backend_state != "Running" {
                let state_label = if backend_state.is_empty() {
                    "Unknown"
                } else {
                    backend_state.as_str()
                };
                Some(format!(
                    "Tailscale is not running (BackendState: {state_label}). Start Tailscale and sign in (e.g. run 'tailscale up')."
                ))
            } else if dns_name.is_none() {
                Some(
                    "Tailscale is running, but no *.ts.net DNSName was found. Enable MagicDNS and HTTPS Certificates in Tailscale Admin Console."
                        .into(),
                )
            } else {
                None
            };
            TailscaleStatusSnapshot {
                installed: true,
                binary_path: Some(binary_str),
                backend_state: state_opt,
                dns_name,
                url,
                error,
            }
        }
        Err(parse_err) => {
            let error = if !output.status.success() && !stderr.is_empty() {
                format!("'tailscale status --json' failed ({}): {stderr}", output.status)
            } else {
                parse_err
            };
            TailscaleStatusSnapshot {
                installed: true,
                binary_path: Some(binary_str),
                backend_state: None,
                dns_name: None,
                url: None,
                error: Some(error),
            }
        }
    }
}

fn extract_tailscale_login_url(line: &str) -> Option<String> {
    let idx = line.find("https://login.tailscale.com/")?;
    let rest = &line[idx..];
    let token = rest.split_whitespace().next()?;
    let cleaned = token.trim_end_matches(|c: char| {
        matches!(c, ')' | ']' | '}' | ',' | '.' | ';' | '\'' | '"' | '>')
    });
    (cleaned.len() > "https://login.tailscale.com/".len()).then(|| cleaned.to_string())
}

fn extract_tailscale_funnel_url(line: &str) -> Option<String> {
    let mut remaining = line;
    while let Some(idx) = remaining.find("https://") {
        let rest = &remaining[idx..];
        let token = rest.split_whitespace().next().unwrap_or("");
        let cleaned = token.trim_end_matches(|c: char| {
            matches!(c, ')' | ']' | '}' | ',' | '.' | ';' | '\'' | '"' | '>' | '/')
        });
        if let Ok(parsed) = Url::parse(cleaned) {
            if parsed.scheme() == "https" {
                if let Some(host) = parsed.host_str() {
                    let host_lower = host.to_ascii_lowercase();
                    if host_lower.ends_with(".ts.net") {
                        return Some(match parsed.port() {
                            Some(port) if port != 443 => format!("https://{host_lower}:{port}"),
                            _ => format!("https://{host_lower}"),
                        });
                    }
                }
            }
        }
        remaining = &rest["https://".len()..];
    }
    None
}

fn tunnel_line_is_ready(mode: &str, line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    match mode {
        "cloudflare-named" => lower.contains("registered tunnel connection"),
        "cloudflare-quick" => lower.contains("https://") && lower.contains(".trycloudflare.com"),
        "tailscale-funnel" => {
            lower.contains("available on the internet")
                || (lower.contains("https://") && lower.contains(".ts.net"))
        }
        "openai" => {
            lower.contains("connected") || lower.contains("registered") || lower.contains("ready")
        }
        _ => true,
    }
}

fn format_recent_tunnel_output(recent: &std::collections::VecDeque<String>) -> String {
    if recent.is_empty() {
        return String::new();
    }
    let joined = recent
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join(" | ");
    format!(" Last output: {joined}")
}

async fn wait_for_tunnel_ready(
    child: &mut Child,
    mode: &str,
    mut startup_rx: mpsc::UnboundedReceiver<String>,
) -> Result<(), String> {
    let timeout = match mode {
        "cloudflare-quick" => Duration::from_secs(20),
        "cloudflare-named" => Duration::from_secs(20),
        "tailscale-funnel" => Duration::from_secs(15),
        "openai" => Duration::from_secs(5),
        _ => Duration::from_secs(2),
    };
    let started = tokio::time::Instant::now();
    let openai_stable_after = Duration::from_millis(1800);
    let tailscale_stable_after = Duration::from_millis(2500);
    let mut recent_lines: std::collections::VecDeque<String> =
        std::collections::VecDeque::with_capacity(5);

    let format_tailscale_auth_error = |auth_url: &str| {
        format!(
            "Tailscale Funnel requires one-time approval in your browser. Open {auth_url} to enable Funnel, then click Connect again."
        )
    };

    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            while let Ok(line) = startup_rx.try_recv() {
                if mode == "tailscale-funnel" {
                    if let Some(auth_url) = extract_tailscale_login_url(&line) {
                        clear_tunnel_pid_file();
                        return Err(format_tailscale_auth_error(&auth_url));
                    }
                }
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    if recent_lines.len() >= 5 {
                        recent_lines.pop_front();
                    }
                    recent_lines.push_back(trimmed.to_string());
                }
            }
            return Err(format!(
                "{mode} tunnel exited before becoming ready: {status}.{}",
                format_recent_tunnel_output(&recent_lines)
            ));
        }

        if mode == "openai" && started.elapsed() >= openai_stable_after {
            return Ok(());
        }
        if mode == "tailscale-funnel" && started.elapsed() >= tailscale_stable_after {
            while let Ok(line) = startup_rx.try_recv() {
                if let Some(auth_url) = extract_tailscale_login_url(&line) {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    clear_tunnel_pid_file();
                    return Err(format_tailscale_auth_error(&auth_url));
                }
            }
            return Ok(());
        }
        if started.elapsed() >= timeout {
            let _ = child.kill().await;
            let _ = child.wait().await;
            clear_tunnel_pid_file();
            return Err(format!(
                "{mode} tunnel did not become ready within {} seconds.{}",
                timeout.as_secs(),
                format_recent_tunnel_output(&recent_lines)
            ));
        }

        match tokio::time::timeout(Duration::from_millis(200), startup_rx.recv()).await {
            Ok(Some(line)) => {
                if mode == "tailscale-funnel" {
                    if let Some(auth_url) = extract_tailscale_login_url(&line) {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        clear_tunnel_pid_file();
                        return Err(format_tailscale_auth_error(&auth_url));
                    }
                }
                if tunnel_line_is_ready(mode, &line) {
                    return Ok(());
                }
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    if recent_lines.len() >= 5 {
                        recent_lines.pop_front();
                    }
                    recent_lines.push_back(trimmed.to_string());
                }
            }
            Err(_) => {}
            Ok(None) => {
                if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                    return Err(format!(
                        "{mode} tunnel exited before becoming ready: {status}.{}",
                        format_recent_tunnel_output(&recent_lines)
                    ));
                }
            }
        }
    }
}

fn tunnel_pid_file_path() -> PathBuf {
    config::config_path().with_file_name("aura-tunnel.pid")
}

fn record_tunnel_pid(pid: u32) {
    let _ = fs::write(tunnel_pid_file_path(), pid.to_string());
}

fn clear_tunnel_pid_file() {
    let _ = fs::remove_file(tunnel_pid_file_path());
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn parse_csv_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut chars = line.trim().chars().peekable();
    while chars.peek().is_some() {
        if chars.peek() == Some(&'"') {
            chars.next();
            let mut value = String::new();
            while let Some(ch) = chars.next() {
                if ch == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        value.push('"');
                    } else {
                        break;
                    }
                } else {
                    value.push(ch);
                }
            }
            fields.push(value);
            while let Some(&ch) = chars.peek() {
                chars.next();
                if ch == ',' {
                    break;
                }
            }
        } else {
            let mut value = String::new();
            while let Some(&ch) = chars.peek() {
                chars.next();
                if ch == ',' {
                    break;
                }
                value.push(ch);
            }
            fields.push(value.trim().to_string());
        }
    }
    fields
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_tasklist_matches_tunnel(csv_output: &str, pid: u32) -> bool {
    csv_output.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return false;
        }
        let fields = parse_csv_fields(trimmed);
        if fields.len() < 2 {
            return false;
        }
        let Ok(parsed_pid) = fields[1].trim().parse::<u32>() else {
            return false;
        };
        if parsed_pid != pid {
            return false;
        }
        let image_name = fields[0].trim().to_ascii_lowercase();
        image_name.contains("cloudflared")
            || image_name.contains("tunnel-client")
            || image_name.contains("tailscale")
    })
}

pub async fn cleanup_stale_tunnel_process() {
    let path = tunnel_pid_file_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return;
    };
    let Ok(pid) = raw.trim().parse::<u32>() else {
        clear_tunnel_pid_file();
        return;
    };
    if pid == 0 {
        clear_tunnel_pid_file();
        return;
    }

    #[cfg(unix)]
    {
        let pid_str = pid.to_string();
        let is_tunnel = platform::background_tokio_command("ps")
            .args(["-p", &pid_str, "-o", "comm="])
            .output()
            .await
            .ok()
            .filter(|out| out.status.success())
            .map(|out| {
                let comm = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                comm.contains("cloudflared")
                    || comm.contains("tunnel-client")
                    || comm.contains("tailscale")
            })
            .unwrap_or(false);
        if is_tunnel {
            let _ = platform::background_tokio_command("kill")
                .args(["-TERM", &pid_str])
                .status()
                .await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            let _ = platform::background_tokio_command("kill")
                .args(["-KILL", &pid_str])
                .status()
                .await;
        }
    }

    #[cfg(target_os = "windows")]
    {
        let pid_str = pid.to_string();
        let filter = format!("PID eq {pid_str}");
        let is_tunnel = platform::background_tokio_command("tasklist")
            .args(["/FI", filter.as_str(), "/FO", "CSV", "/NH"])
            .output()
            .await
            .ok()
            .filter(|out| out.status.success())
            .map(|out| {
                let csv = String::from_utf8_lossy(&out.stdout);
                windows_tasklist_matches_tunnel(&csv, pid)
            })
            .unwrap_or(false);
        if is_tunnel {
            let _ = platform::background_tokio_command("taskkill")
                .args(["/PID", pid_str.as_str(), "/F"])
                .output()
                .await;
        }
    }

    clear_tunnel_pid_file();
}

async fn start_tunnel(
    app: &AppHandle,
    effective: &Value,
    web_state: Option<Arc<WebState>>,
) -> Result<Option<Child>, String> {
    cleanup_stale_tunnel_process().await;
    let mode = effective
        .get("tunnelMode")
        .and_then(Value::as_str)
        .unwrap_or("cloudflare-named");
    if mode == "custom" {
        return Ok(None);
    }
    let configured = effective
        .get("binaryPath")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let environment_path = configured_environment_path(effective);
    let binary = locate_binary(mode, configured, environment_path).ok_or_else(|| {
        format!(
            "{} executable not found. Configure Binary File Path in Network & Tunnel.",
            platform::tunnel_binary_name(mode)
        )
    })?;
    let host = effective
        .get("listenHost")
        .and_then(Value::as_str)
        .unwrap_or("127.0.0.1");
    let port = effective
        .get("listenPort")
        .and_then(Value::as_u64)
        .unwrap_or(3000);
    let mcp_path = effective
        .get("mcpPath")
        .and_then(Value::as_str)
        .unwrap_or("/mcp");
    let mut command = platform::background_tokio_command(&binary);
    if let Some(path) = environment_path {
        command.env("PATH", path);
    }

    match mode {
        "cloudflare-named" => {
            let (named_args, warning) = prepare_cloudflare_named_tunnel(effective)?;
            if let Some(warn_msg) = warning {
                emit_tunnel(app, "warn", &warn_msg);
            }
            command.args(named_args);
        }
        "cloudflare-quick" => {
            #[cfg(unix)]
            command.args(["--config", "/dev/null"]);
            command.args([
                "tunnel",
                "--protocol",
                "http2",
                "--url",
                &format!("http://{}:{port}", local_origin_host(host)),
            ]);
        }
        "tailscale-funnel" => {
            let funnel_port = match effective.get("funnelPort") {
                None | Some(Value::Null) => 443u16,
                Some(val) => config::parse_funnel_port(Some(val)).ok_or_else(|| {
                    "Invalid Tailscale Funnel port. Allowed ports are 443, 8443, or 10000."
                        .to_string()
                })?,
            };
            command.args([
                "funnel".to_string(),
                format!("--https={funnel_port}"),
                format!("http://{}:{port}", local_origin_host(host)),
            ]);
        }
        "openai" => {
            let target = format!("http://{}:{port}{mcp_path}", local_origin_host(host));
            command.args([
                "run",
                "--mcp.server-url",
                &format!("url={target}"),
                "--health.listen-addr",
                "127.0.0.1:0",
                "--log.format",
                "struct-text",
                "--log.level",
                "info",
            ]);
            if let Some(tunnel_id) = effective
                .get("tunnelId")
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
            {
                command.args(["--control-plane.tunnel-id", tunnel_id.trim()]);
            }
            if let Some(key) = effective
                .get("tunnelApiKey")
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
            {
                command.env("CONTROL_PLANE_API_KEY", key.trim());
                command.env("OPENAI_API_KEY", key.trim());
            }
        }
        _ => return Ok(None),
    }

    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    if let Some(pid) = child.id() {
        record_tunnel_pid(pid);
    }
    emit_tunnel(
        app,
        "info",
        &format!("Starting {} ({})", mode, binary.display()),
    );

    let (startup_tx, startup_rx) = mpsc::unbounded_channel();
    if let Some(stdout) = child.stdout.take() {
        let app = app.clone();
        let mode = mode.to_string();
        let startup_tx = startup_tx.clone();
        let web_state = web_state.clone();
        let mcp_path_owned = mcp_path.to_string();
        tokio::spawn(async move {
            pipe_tunnel_output(stdout, app, mode, Some(startup_tx), web_state, mcp_path_owned).await
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let app = app.clone();
        let mode = mode.to_string();
        let startup_tx = startup_tx.clone();
        let web_state = web_state.clone();
        let mcp_path_owned = mcp_path.to_string();
        tokio::spawn(async move {
            pipe_tunnel_output(stderr, app, mode, Some(startup_tx), web_state, mcp_path_owned).await
        });
    }
    drop(startup_tx);

    wait_for_tunnel_ready(&mut child, mode, startup_rx).await?;
    emit_tunnel(app, "info", &format!("{mode} tunnel is ready."));
    Ok(Some(child))
}

async fn pipe_tunnel_output<R>(
    reader: R,
    app: AppHandle,
    mode: String,
    startup_tx: Option<mpsc::UnboundedSender<String>>,
    web_state: Option<Arc<WebState>>,
    mcp_path: String,
) where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(tx) = startup_tx.as_ref() {
            let _ = tx.send(trimmed.to_string());
        }
        let lower = trimmed.to_ascii_lowercase();
        let level = if lower.contains("error") || lower.contains("failed") {
            "error"
        } else if lower.contains("warn") {
            "warn"
        } else {
            "info"
        };
        emit_tunnel(&app, level, trimmed);

        if mode == "cloudflare-quick" {
            if let Some(url) = trimmed
                .split_whitespace()
                .map(|part| {
                    part.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !":/.-_".contains(c))
                })
                .find(|part| part.starts_with("https://") && part.ends_with(".trycloudflare.com"))
            {
                if let Some(state) = web_state.as_ref() {
                    state.set_resource_url(url, &mcp_path);
                }
                let mut cfg = config::load();
                cfg = config::update_provider(cfg, "cloudflare-quick", &json!({"mcpUrl": url}));
                let _ = config::write(&cfg);
                let _ = app.emit("url-updated", url.to_string());
            }
        } else if mode == "tailscale-funnel" {
            if let Some(url) = extract_tailscale_funnel_url(trimmed) {
                if let Some(state) = web_state.as_ref() {
                    state.set_resource_url(&url, &mcp_path);
                }
                let mut cfg = config::load();
                cfg = config::update_provider(cfg, "tailscale-funnel", &json!({"mcpUrl": url}));
                let _ = config::write(&cfg);
                let _ = app.emit("url-updated", url);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    async fn send_raw_http(
        addr: SocketAddr,
        method: &str,
        path: &str,
        host: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, HashMap<String, String>, String) {
        let mut stream = TcpStream::connect(addr)
            .await
            .expect("Failed to connect to local test server");

        let mut request =
            format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
        for (k, v) in headers {
            request.push_str(&format!("{k}: {v}\r\n"));
        }
        if !body.is_empty() {
            request.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        request.push_str("\r\n");
        request.push_str(body);

        stream
            .write_all(request.as_bytes())
            .await
            .expect("Failed to write request");
        stream.flush().await.expect("Failed to flush request");

        let mut response_bytes = Vec::new();
        stream
            .read_to_end(&mut response_bytes)
            .await
            .expect("Failed to read response");
        let response_str = String::from_utf8_lossy(&response_bytes).to_string();

        let mut parts = response_str.splitn(2, "\r\n\r\n");
        let header_part = parts.next().unwrap_or("");
        let body_part = parts.next().unwrap_or("").to_string();

        let mut lines = header_part.lines();
        let status_line = lines.next().unwrap_or("");
        let status_code = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse::<u16>().ok())
            .unwrap_or(0);

        let mut res_headers = HashMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                res_headers.insert(k.trim().to_lowercase(), v.trim().to_string());
            }
        }

        (status_code, res_headers, body_part)
    }

    fn embedded_schema_from_output(output: &str, label: &str, name: &str) -> Value {
        let marker = format!("{label} Pi tool schema for {name}:\n");
        let json = output
            .split_once(&marker)
            .unwrap_or_else(|| panic!("missing embedded schema marker: {marker}"))
            .1
            .split("\n\n")
            .next()
            .expect("embedded schema JSON");
        serde_json::from_str(json).expect("embedded schema must be complete JSON")
    }

    fn assert_embedded_schema_matches_registry(actual: &Value, expected: &crate::pi::PiTool) {
        let object = actual
            .as_object()
            .expect("embedded schema must be a JSON object");
        assert_eq!(
            object.len(),
            3,
            "embedded schema must contain exactly name, description, and inputSchema"
        );
        assert_eq!(
            actual.get("name"),
            Some(&Value::String(expected.name.clone()))
        );
        assert_eq!(
            actual.get("description"),
            Some(&Value::String(expected.description.clone()))
        );
        assert_eq!(actual.get("inputSchema"), Some(&expected.parameters));
    }

    #[tokio::test]
    #[ignore = "requires the user's local Pi installation and Aura Pi tool selection"]
    async fn current_config_embedded_schema_and_compatibility_regression() {
        let cfg = config::effective(&config::load(), None);
        if cfg.get("piEnabled").and_then(Value::as_bool) != Some(true) {
            return;
        }
        let bridge = Arc::new(
            PiBridge::initialize(&cfg)
                .await
                .expect("Pi bridge should initialize"),
        );
        let allowed = ["grep", "find", "read", "ls"]
            .into_iter()
            .find_map(|name| bridge.allowed_tool(name))
            .or_else(|| {
                bridge
                    .tools
                    .iter()
                    .find(|tool| bridge.allowed_tool(&tool.name).is_some())
                    .cloned()
            })
            .expect("at least one Pi tool must be selected in Aura Settings");
        let blocked = bridge
            .tools
            .iter()
            .find(|tool| bridge.allowed_tool(&tool.name).is_none())
            .map(|tool| tool.name.clone());
        let server = AuraMcpServer::new(None, cfg.clone(), Some(bridge.clone()));

        let inactive_result = server
            .execute_pi_tool(Parameters(ExecutePiToolRequest {
                name: allowed.name.clone(),
                arguments: Value::Object(Default::default()),
            }))
            .await;
        assert_eq!(inactive_result.is_error, Some(true));
        assert!(
            bridge
                .active_tool_names()
                .await
                .expect("active tools after rejected execution")
                .is_empty(),
            "execute_pi_tool must not implicitly activate a tool"
        );

        let enabled = server
            .request_capabilities(Parameters(RequestCapabilitiesRequest {
                tools: vec![allowed.name.clone()],
                skills: Vec::new(),
                reason: Some("embedded schema regression".into()),
            }))
            .await;
        assert!(enabled.contains(&format!("Enabled Pi tools: {}", allowed.name)));
        let enabled_schema = embedded_schema_from_output(&enabled, "Activated", &allowed.name);
        assert_embedded_schema_matches_registry(&enabled_schema, &allowed);

        let already_active = server
            .request_capabilities(Parameters(RequestCapabilitiesRequest {
                tools: vec![allowed.name.clone()],
                skills: Vec::new(),
                reason: Some("already active schema recovery".into()),
            }))
            .await;
        assert!(already_active.contains(&format!("Already active: {}", allowed.name)));
        let active_schema = embedded_schema_from_output(&already_active, "Active", &allowed.name);
        assert_embedded_schema_matches_registry(&active_schema, &allowed);

        let unknown_name = "__aura_unknown_tool__";
        let unknown = server
            .request_capabilities(Parameters(RequestCapabilitiesRequest {
                tools: vec![unknown_name.into()],
                skills: Vec::new(),
                reason: None,
            }))
            .await;
        assert!(unknown.contains(&format!("Unknown Pi tools: {unknown_name}")));
        assert!(!unknown.contains("Pi tool schema for"));

        if let Some(blocked_name) = blocked {
            let blocked = server
                .request_capabilities(Parameters(RequestCapabilitiesRequest {
                    tools: vec![blocked_name.clone()],
                    skills: Vec::new(),
                    reason: None,
                }))
                .await;
            assert!(blocked.contains(&format!("Blocked by Aura Settings: {blocked_name}")));
            assert!(!blocked.contains("Pi tool schema for"));

            let blocked_execution = server
                .execute_pi_tool(Parameters(ExecutePiToolRequest {
                    name: blocked_name,
                    arguments: Value::Object(Default::default()),
                }))
                .await;
            assert_eq!(blocked_execution.is_error, Some(true));
        }

        if matches!(allowed.name.as_str(), "ls" | "find" | "grep" | "read") {
            let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            let manifest = manifest_dir.join("Cargo.toml");
            let args = match allowed.name.as_str() {
                "ls" => json!({"path": manifest_dir}),
                "find" => json!({"pattern": "Cargo.toml", "path": manifest_dir}),
                "grep" => json!({"pattern": "aura", "path": manifest}),
                "read" => json!({"path": manifest, "offset": 1, "limit": 1}),
                _ => unreachable!(),
            };
            let success = server
                .execute_pi_tool(Parameters(ExecutePiToolRequest {
                    name: allowed.name.clone(),
                    arguments: args,
                }))
                .await;
            assert_ne!(success.is_error, Some(true));
        }

        if bridge.allowed_tool("read").is_some() {
            bridge
                .enable_tools(&["read".into()])
                .await
                .expect("read should activate for filesystem authority test");
            let filesystem_rejection = server
                .execute_pi_tool(Parameters(ExecutePiToolRequest {
                    name: "read".into(),
                    arguments: json!({"path": "/private/etc/passwd", "offset": 1, "limit": 1}),
                }))
                .await;
            assert_eq!(filesystem_rejection.is_error, Some(true));
        }

        if bridge.allowed_tool("bash").is_some() {
            let mut shell_cfg = cfg;
            if let Some(root) = shell_cfg.as_object_mut() {
                root.insert("shellPolicy".into(), Value::String("allowlist".into()));
                root.insert("shellAllowlist".into(), json!(["echo"]));
            }
            let shell_bridge = Arc::new(
                PiBridge::initialize(&shell_cfg)
                    .await
                    .expect("shell policy Pi bridge should initialize"),
            );
            shell_bridge
                .enable_tools(&["bash".into()])
                .await
                .expect("bash should activate for shell authority test");
            let shell_server = AuraMcpServer::new(None, shell_cfg, Some(shell_bridge.clone()));
            let shell_rejection = shell_server
                .execute_pi_tool(Parameters(ExecutePiToolRequest {
                    name: "bash".into(),
                    arguments: json!({"command": "uname -a"}),
                }))
                .await;
            assert_eq!(shell_rejection.is_error, Some(true));
            shell_bridge.shutdown().await;
        }
        bridge.shutdown().await;
    }

    #[test]
    fn legacy_admin_secret_fails_closed() {
        assert!(!verify_admin_secret(None, "anything"));
        assert!(!verify_admin_secret(
            Some("legacy-electron-safe-storage-blob"),
            "anything"
        ));
    }

    #[test]
    fn token_validity_parser_honors_supported_units_and_bounds() {
        assert_eq!(parse_token_validity_seconds("24h"), 24 * 60 * 60);
        assert_eq!(parse_token_validity_seconds("7d"), 7 * 24 * 60 * 60);
        assert_eq!(parse_token_validity_seconds("30m"), 30 * 60);
        assert_eq!(parse_token_validity_seconds("1m"), 5 * 60);
        assert_eq!(parse_token_validity_seconds("invalid"), 24 * 60 * 60);
    }

    #[tokio::test]
    async fn revoking_access_revokes_refresh_tokens_for_client() {
        let path = std::env::temp_dir().join(format!("aura-auth-test-{}.json", Uuid::new_v4()));
        let store = AuthStore::load_from(path.clone());
        let issued = store
            .issue_tokens("test-client")
            .await
            .expect("issue isolated tokens");
        let access = issued["access_token"].as_str().expect("access token");
        let refresh = issued["refresh_token"].as_str().expect("refresh token");

        assert!(store.revoke(access).await);
        let data = store.data.read().await;
        assert!(!data.tokens.contains_key(access));
        assert!(!data.tokens.contains_key(refresh));
        drop(data);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn openai_secure_tunnel_requires_loopback_listener() {
        assert!(loopback_listen_host("127.0.0.1"));
        assert!(loopback_listen_host("::1"));
        assert!(loopback_listen_host("[::1]"));
        assert!(loopback_listen_host("localhost"));
        assert!(!loopback_listen_host("0.0.0.0"));
        assert!(!loopback_listen_host("192.168.1.10"));
    }

    #[test]
    fn tunnel_readiness_patterns_cover_supported_providers() {
        assert!(tunnel_line_is_ready(
            "cloudflare-named",
            "INF Registered tunnel connection connIndex=0"
        ));
        assert!(tunnel_line_is_ready(
            "cloudflare-quick",
            "Your quick Tunnel has been created! Visit https://example.trycloudflare.com"
        ));
        assert!(tunnel_line_is_ready("openai", "tunnel connected"));
        assert!(tunnel_line_is_ready(
            "tailscale-funnel",
            "Available on the internet:"
        ));
        assert!(tunnel_line_is_ready(
            "tailscale-funnel",
            "https://my-mac.tail1234.ts.net/"
        ));
        assert!(!tunnel_line_is_ready(
            "tailscale-funnel",
            "Starting tailscale funnel..."
        ));
    }

    #[test]
    fn tailscale_status_json_and_url_extraction() {
        let running_json = r#"{
            "BackendState": "Running",
            "Self": {
                "DNSName": "My-Mac.Tail1234.ts.net."
            }
        }"#;
        let (state, dns, url_443) =
            parse_tailscale_status_json(running_json, 443).expect("parse running status");
        assert_eq!(state, "Running");
        assert_eq!(dns.as_deref(), Some("my-mac.tail1234.ts.net"));
        assert_eq!(url_443.as_deref(), Some("https://my-mac.tail1234.ts.net"));

        let (_, _, url_8443) =
            parse_tailscale_status_json(running_json, 8443).expect("parse 8443");
        assert_eq!(
            url_8443.as_deref(),
            Some("https://my-mac.tail1234.ts.net:8443")
        );

        let (_, _, url_10000) =
            parse_tailscale_status_json(running_json, 10000).expect("parse 10000");
        assert_eq!(
            url_10000.as_deref(),
            Some("https://my-mac.tail1234.ts.net:10000")
        );

        assert!(parse_tailscale_status_json(running_json, 8080).is_err());

        let stopped_json = r#"{"BackendState": "Stopped", "Self": {"DNSName": ""}}"#;
        let (stopped_state, stopped_dns, stopped_url) =
            parse_tailscale_status_json(stopped_json, 443).expect("parse stopped");
        assert_eq!(stopped_state, "Stopped");
        assert!(stopped_dns.is_none());
        assert!(stopped_url.is_none());

        let non_ts_json = r#"{"BackendState": "Running", "Self": {"DNSName": "local.example.com."}}"#;
        let (_, non_ts_dns, non_ts_url) =
            parse_tailscale_status_json(non_ts_json, 443).expect("parse non ts.net");
        assert!(non_ts_dns.is_none());
        assert!(non_ts_url.is_none());

        assert_eq!(
            extract_tailscale_login_url(
                "To enable Funnel, visit: https://login.tailscale.com/f/funnel?node=n12345abc."
            )
            .as_deref(),
            Some("https://login.tailscale.com/f/funnel?node=n12345abc")
        );
        assert_eq!(
            extract_tailscale_login_url("(https://login.tailscale.com/a/abc_123)")
                .as_deref(),
            Some("https://login.tailscale.com/a/abc_123")
        );
        assert!(extract_tailscale_login_url("https://my-mac.tail1234.ts.net/").is_none());

        assert_eq!(
            extract_tailscale_funnel_url("https://my-mac.tail1234.ts.net:8443/").as_deref(),
            Some("https://my-mac.tail1234.ts.net:8443")
        );
        assert_eq!(
            extract_tailscale_funnel_url("Serving https://my-mac.tail1234.ts.net/").as_deref(),
            Some("https://my-mac.tail1234.ts.net")
        );
    }

    #[test]
    fn windows_tasklist_matches_tunnel_verifies_image_name_and_exact_pid() {
        assert!(windows_tasklist_matches_tunnel(
            "\"cloudflared.exe\",\"4321\",\"Console\",\"1\",\"12,340 K\"",
            4321
        ));
        assert!(windows_tasklist_matches_tunnel(
            "\"TUNNEL-CLIENT.EXE\",\"9876\",\"Services\",\"0\",\"8,192 K\"\r\n",
            9876
        ));
        assert!(windows_tasklist_matches_tunnel(
            "\"tailscale.exe\",\"5555\",\"Console\",\"1\",\"14,200 K\"\r\n",
            5555
        ));
        assert!(windows_tasklist_matches_tunnel(
            "\"TAILSCALE.EXE\",\"6666\",\"Services\",\"0\",\"14,200 K\"\r\n",
            6666
        ));
        assert!(!windows_tasklist_matches_tunnel(
            "\"tailscale.exe\",\"55550\",\"Console\",\"1\",\"14,200 K\"",
            5555
        ));
        assert!(!windows_tasklist_matches_tunnel(
            "\"notepad.exe\",\"4321\",\"Console\",\"1\",\"4,000 K\"",
            4321
        ));
        assert!(!windows_tasklist_matches_tunnel(
            "\"cloudflared.exe\",\"43210\",\"Console\",\"1\",\"12,340 K\"",
            4321
        ));
        assert!(!windows_tasklist_matches_tunnel(
            "INFO: No tasks are running which match the specified criteria.",
            4321
        ));
        assert!(!windows_tasklist_matches_tunnel("", 4321));
    }

    #[test]
    fn locate_binary_delegates_to_platform_discovery() {
        let dir = std::env::temp_dir().join(format!("aura-runtime-locate-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let custom = dir.join("custom-cloudflared");
        fs::write(&custom, "#!/bin/sh\nexit 0\n").expect("write custom binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&custom).expect("meta").permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&custom, perms).expect("chmod");
        }

        let configured = custom.to_string_lossy().to_string();
        assert_eq!(
            locate_binary("cloudflare-named", &configured, None),
            Some(custom)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn tunnel_startup_rejects_early_process_exit() {
        let mut child = platform::background_tokio_command("/bin/sh")
            .args(["-c", "exit 7"])
            .spawn()
            .expect("spawn test child");
        let (_tx, rx) = mpsc::unbounded_channel();
        let error = wait_for_tunnel_ready(&mut child, "openai", rx)
            .await
            .expect_err("early tunnel exit must fail startup");
        assert!(error.contains("exited before becoming ready"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn tunnel_startup_accepts_explicit_ready_signal() {
        let mut child = platform::background_tokio_command("/bin/sh")
            .args(["-c", "sleep 30"])
            .spawn()
            .expect("spawn test child");
        let (tx, rx) = mpsc::unbounded_channel();
        tx.send("INF Registered tunnel connection connIndex=0".into())
            .expect("send ready line");
        wait_for_tunnel_ready(&mut child, "cloudflare-named", rx)
            .await
            .expect("ready signal should complete startup");
        let _ = child.kill().await;
        let _ = child.wait().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn tailscale_funnel_aborts_on_login_approval_url_and_accepts_ready_line() {
        let mut child = platform::background_tokio_command("/bin/sh")
            .args(["-c", "sleep 30"])
            .spawn()
            .expect("spawn test child");
        let (tx, rx) = mpsc::unbounded_channel();
        tx.send(
            "Funnel is not enabled. Visit https://login.tailscale.com/f/funnel?node=n99999 to enable."
                .into(),
        )
        .expect("send approval line");
        let err = wait_for_tunnel_ready(&mut child, "tailscale-funnel", rx)
            .await
            .expect_err("login approval URL must abort startup");
        assert!(err.contains("https://login.tailscale.com/f/funnel?node=n99999"));

        let mut ready_child = platform::background_tokio_command("/bin/sh")
            .args(["-c", "sleep 30"])
            .spawn()
            .expect("spawn ready child");
        let (ready_tx, ready_rx) = mpsc::unbounded_channel();
        ready_tx
            .send("Available on the internet:".into())
            .expect("send ready line");
        wait_for_tunnel_ready(&mut ready_child, "tailscale-funnel", ready_rx)
            .await
            .expect("tailscale ready line should complete startup");
        let _ = ready_child.kill().await;
        let _ = ready_child.wait().await;
    }

    #[tokio::test]
    async fn test_full_oauth_pkce_and_mcp_flow_with_allowed_hosts() {
        let temp_root = std::env::temp_dir().join(format!("aura-runtime-test-{}", Uuid::new_v4()));
        let skill_dir = temp_root.join(".agents/skills/test-skill");
        fs::create_dir_all(&skill_dir).expect("create isolated test skill directory");
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: test-skill\ndescription: Isolated Aura runtime test skill.\n---\n# Test Skill\n\nCI-safe skill content.\n",
        )
        .expect("write isolated test skill");

        let mut test_cfg = config::effective(&config::default_config(), None);
        let mcp_path = "/test-mcp";
        if let Some(obj) = test_cfg.as_object_mut() {
            obj.insert("listenHost".into(), Value::String("127.0.0.1".into()));
            obj.insert(
                "mcpUrl".into(),
                Value::String("https://t.xrsec.fun/test-mcp".into()),
            );
            obj.insert("mcpPath".into(), Value::String(mcp_path.into()));
            obj.insert("piEnabled".into(), Value::Bool(false));
            obj.insert("defaultCapabilitiesEnabled".into(), Value::Bool(true));
            obj.insert("defaultTools".into(), json!(["list_skills", "read_skill"]));
            obj.insert(
                "fsRoot".into(),
                Value::String(temp_root.to_string_lossy().to_string()),
            );
            obj.remove("adminSecret");
        }

        let allowed = build_allowed_hosts(&test_cfg);
        let allowed_origins = build_allowed_origins(&test_cfg);
        assert!(allowed.contains(&"127.0.0.1".to_string()));
        assert!(allowed.contains(&"localhost".to_string()));
        assert!(allowed.contains(&"t.xrsec.fun".to_string()));
        assert!(!allowed.contains(&"unauthorized-attacker.example.com".to_string()));

        let auth_path = temp_root.join("aura-test-auth.json");
        let auth_store = Arc::new(AuthStore::load_from(auth_path.clone()));
        let stream_config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(true)
            .with_json_response(false)
            .with_allowed_hosts(allowed)
            .with_allowed_origins(allowed_origins.clone());

        let server_config = test_cfg.clone();
        let mcp_service: StreamableHttpService<AuraMcpServer, LocalSessionManager> =
            StreamableHttpService::new(
                move || Ok(AuraMcpServer::new(None, server_config.clone(), None)),
                Default::default(),
                stream_config,
            );

        let web_state = Arc::new(WebState {
            auth: auth_store.clone(),
            mode: "cloudflare-named".into(),
            resource_url: Arc::new(std::sync::RwLock::new("https://t.xrsec.fun/test-mcp".into())),
            admin_secret_marker: Some("test:test-password".into()),
            oauth_client_id: None,
            oauth_client_secret_marker: None,
            safety: Arc::new(SafetyControl::new(SecurityProfile::Standard)),
            cimd_cache: Arc::new(cimd::CimdCache::new()),
            cimd_allowed_hosts: Vec::new(),
        });
        let router = build_mcp_router(
            mcp_path,
            mcp_service,
            web_state.clone(),
            crate::http_logger::HttpLoggerState::default(),
            allowed_origins,
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("Failed to bind test listener");
        let local_addr = listener.local_addr().expect("Failed to get local addr");

        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(server_cancel.cancelled_owned())
                .await;
        });

        // 1. OAuth metadata
        let (status, _headers, body) = send_raw_http(
            local_addr,
            "GET",
            "/.well-known/oauth-authorization-server",
            "127.0.0.1",
            &[],
            "",
        )
        .await;
        assert_eq!(status, 200);
        let meta_json: Value = serde_json::from_str(&body).expect("metadata JSON");
        assert_eq!(meta_json["authorization_response_iss_parameter_supported"], true);
        assert_eq!(meta_json["client_id_metadata_document_supported"], true);
        assert!(body.contains("authorization_endpoint"));
        assert!(body.contains("t.xrsec.fun"));

        let (status, _headers, openid_body) = send_raw_http(
            local_addr,
            "GET",
            &format!("/.well-known/openid-configuration{mcp_path}"),
            "127.0.0.1",
            &[],
            "",
        )
        .await;
        assert_eq!(status, 200, "openid body={openid_body}");

        // 2. Dynamic client registration
        let reg_payload = json!({
            "client_name": "Test Client",
            "redirect_uris": [CHATGPT_CALLBACK],
            "token_endpoint_auth_method": "none"
        })
        .to_string();
        let (status, _headers, reg_body) = send_raw_http(
            local_addr,
            "POST",
            &format!("{mcp_path}/oauth/register"),
            "127.0.0.1",
            &[("Content-Type", "application/json")],
            &reg_payload,
        )
        .await;
        assert_eq!(status, 201, "registration body={reg_body}");
        let reg_json: Value = serde_json::from_str(&reg_body).expect("Valid registration JSON");
        let client_id = reg_json["client_id"].as_str().expect("client_id present");

        // 3. PKCE authorization.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let encoded_redirect = "https%3A%2F%2Fchatgpt.com%2Fconnector_platform_oauth_redirect";
        let auth_form = format!(
            "client_id={client_id}&redirect_uri={encoded_redirect}&code_challenge={challenge}&code_challenge_method=S256&response_type=code&state=xyz123&password=test-password"
        );
        let (status, headers, _body) = send_raw_http(
            local_addr,
            "POST",
            &format!("{mcp_path}/oauth/authorize"),
            "127.0.0.1",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            &auth_form,
        )
        .await;
        assert_eq!(status, 303);
        let location = headers.get("location").expect("Location header present");
        let parsed_loc = Url::parse(location).expect("Valid redirect URL");
        let code = parsed_loc
            .query_pairs()
            .find(|(key, _)| key == "code")
            .expect("code param")
            .1
            .to_string();
        assert_eq!(
            parsed_loc
                .query_pairs()
                .find(|(key, _)| key == "iss")
                .map(|(_, v)| v.to_string())
                .as_deref(),
            Some("https://t.xrsec.fun/test-mcp")
        );

        // 4. Token exchange
        let token_form = format!(
            "grant_type=authorization_code&client_id={client_id}&redirect_uri={encoded_redirect}&code={code}&code_verifier={verifier}"
        );
        let (status, _headers, token_body) = send_raw_http(
            local_addr,
            "POST",
            &format!("{mcp_path}/oauth/token"),
            "127.0.0.1",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            &token_form,
        )
        .await;
        assert_eq!(status, 200, "token body={token_body}");
        let token_json: Value = serde_json::from_str(&token_body).expect("Valid token JSON");
        assert_eq!(token_json["scope"], "mcp");
        let access_token = token_json["access_token"]
            .as_str()
            .expect("access_token present");

        let init_payload = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1.0"}}}"#;

        // 5. Unauthenticated MCP request is rejected with RFC 9728 resource_metadata.
        let (status, headers, _body) = send_raw_http(
            local_addr,
            "POST",
            mcp_path,
            "127.0.0.1",
            &[
                ("Content-Type", "application/json"),
                ("Accept", "application/json, text/event-stream"),
            ],
            init_payload,
        )
        .await;
        assert_eq!(status, 401);
        let www_auth = headers
            .get("www-authenticate")
            .expect("www-authenticate header present");
        assert!(www_auth.contains("https://t.xrsec.fun/.well-known/oauth-protected-resource/test-mcp"));

        // 6. DNS-rebinding Host protection rejects an unrelated hostname.
        let auth_value = format!("Bearer {access_token}");
        let (status, _headers, body) = send_raw_http(
            local_addr,
            "POST",
            mcp_path,
            "unauthorized-attacker.example.com",
            &[
                ("Content-Type", "application/json"),
                ("Accept", "application/json, text/event-stream"),
                ("Authorization", auth_value.as_str()),
            ],
            init_payload,
        )
        .await;
        assert_eq!(status, 403, "body={body}");
        assert!(body.contains("Host header is not allowed"));

        // 7. Active public Host is allowed and initializes MCP.
        let (status, headers, body) = send_raw_http(
            local_addr,
            "POST",
            mcp_path,
            "t.xrsec.fun",
            &[
                ("Content-Type", "application/json"),
                ("Accept", "application/json, text/event-stream"),
                ("Authorization", auth_value.as_str()),
            ],
            init_payload,
        )
        .await;
        assert_eq!(status, 200, "initialize body={body}");
        let session_id = headers.get("mcp-session-id").cloned();

        let mut mcp_headers = vec![
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
            ("Authorization", auth_value.as_str()),
        ];
        if let Some(ref session_id) = session_id {
            mcp_headers.push(("mcp-session-id", session_id.as_str()));
        }

        // 8. Core tools/list is deterministic and does not require local Pi.
        let tools_payload = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#;
        let (status, _headers, tools_body) = send_raw_http(
            local_addr,
            "POST",
            mcp_path,
            "t.xrsec.fun",
            &mcp_headers,
            tools_payload,
        )
        .await;
        assert_eq!(status, 200, "tools/list body={tools_body}");
        assert!(tools_body.contains("list_skills"));
        assert!(tools_body.contains("read_skill"));

        // 9. Skill discovery uses an isolated temporary workspace.
        let list_skills_payload = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_skills","arguments":{}}}"#;
        let (status, _headers, skills_body) = send_raw_http(
            local_addr,
            "POST",
            mcp_path,
            "t.xrsec.fun",
            &mcp_headers,
            list_skills_payload,
        )
        .await;
        assert_eq!(status, 200, "list_skills body={skills_body}");
        assert!(skills_body.contains("test-skill"));

        let read_skill_payload = r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"read_skill","arguments":{"skill":"test-skill","path":"SKILL.md"}}}"#;
        let (status, _headers, read_skill_body) = send_raw_http(
            local_addr,
            "POST",
            mcp_path,
            "t.xrsec.fun",
            &mcp_headers,
            read_skill_payload,
        )
        .await;
        assert_eq!(status, 200, "read_skill body={read_skill_body}");
        assert!(read_skill_body.contains("CI-safe skill content"));

        cancel.cancel();
        let _ = handle.await;
        let _ = fs::remove_file(auth_path);
        let _ = fs::remove_dir_all(temp_root);
    }

    #[test]
    fn gemini_and_chatgpt_redirect_uri_validation() {
        assert!(valid_redirect_uri(
            "https://oauth-redirect.googleusercontent.com/r/gemini-dev"
        ));
        assert!(valid_redirect_uri(
            "https://oauth-redirect-sandbox.googleusercontent.com/callback"
        ));
        assert!(valid_redirect_uri(
            "https://oauth-redirect-test.googleusercontent.com/callback"
        ));
        assert!(valid_redirect_uri(
            "https://vertexaisearch.cloud.google.com/oauth-redirect"
        ));
        assert!(valid_redirect_uri(
            "https://chatgpt.com/connector_platform_oauth_redirect"
        ));
        assert!(valid_redirect_uri(
            "https://chatgpt.com/connector/oauth/abc123"
        ));
        assert!(valid_redirect_uri("http://127.0.0.1:6274/oauth/callback"));
        assert!(valid_redirect_uri("http://localhost:3000/callback"));

        // Rejects unsafe or mismatched redirect URIs
        assert!(!valid_redirect_uri(
            "https://user:pass@oauth-redirect.googleusercontent.com/r"
        ));
        assert!(!valid_redirect_uri(
            "https://oauth-redirect.googleusercontent.com/r#frag"
        ));
        assert!(!valid_redirect_uri(
            "https://oauth-redirect.googleusercontent.com.evil.com/r"
        ));
        assert!(!valid_redirect_uri(
            "https://oauth-redirect.googleusercontent.com:8443/r"
        ));
        assert!(!valid_redirect_uri("http://example.com/callback"));
        assert!(!valid_redirect_uri(
            "https://vertexaisearch.cloud.google.com/other"
        ));
        assert!(!valid_redirect_uri("javascript:alert(1)"));
    }

    #[tokio::test]
    async fn oauth_basic_and_post_confidential_client_flow() {
        let temp_root = std::env::temp_dir().join(format!("aura-oauth-auth-{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_root).expect("temp dir");
        let auth_store = Arc::new(AuthStore::load_from(temp_root.join("tokens.json")));
        let mcp_path = "/gemini-mcp";
        let test_cfg = config::effective(&config::load(), None);
        let stream_config = StreamableHttpServerConfig::default()
            .with_allowed_hosts(build_allowed_hosts(&test_cfg));
        let mcp_service: StreamableHttpService<AuraMcpServer, LocalSessionManager> =
            StreamableHttpService::new(
                move || Ok(AuraMcpServer::new(None, test_cfg.clone(), None)),
                Default::default(),
                stream_config,
            );
        let web_state = Arc::new(WebState {
            auth: auth_store.clone(),
            mode: "cloudflare-named".into(),
            resource_url: Arc::new(std::sync::RwLock::new("https://mcp.example.com/gemini-mcp".into())),
            admin_secret_marker: Some("test:pw".into()),
            oauth_client_id: None,
            oauth_client_secret_marker: None,
            safety: Arc::new(SafetyControl::new(SecurityProfile::Standard)),
            cimd_cache: Arc::new(cimd::CimdCache::new()),
            cimd_allowed_hosts: Vec::new(),
        });
        let router = build_mcp_router(
            mcp_path,
            mcp_service,
            web_state,
            crate::http_logger::HttpLoggerState::default(),
            vec!["https://gemini.google.com".into()],
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(server_cancel.cancelled_owned())
                .await;
        });

        let redirect = "https://oauth-redirect.googleusercontent.com/r/gemini";
        let encoded_redirect = "https%3A%2F%2Foauth-redirect.googleusercontent.com%2Fr%2Fgemini";

        // 1. Register client_secret_basic client
        let (status, _, reg_body) = send_raw_http(
            addr,
            "POST",
            &format!("{mcp_path}/oauth/register"),
            "127.0.0.1",
            &[("Content-Type", "application/json")],
            &json!({
                "client_name": "Gemini DevMode Basic",
                "redirect_uris": [redirect],
                "token_endpoint_auth_method": "client_secret_basic"
            })
            .to_string(),
        )
        .await;
        assert_eq!(status, 201, "reg={reg_body}");
        let basic_reg: Value = serde_json::from_str(&reg_body).expect("json");
        let basic_id = basic_reg["client_id"].as_str().expect("id");
        let basic_secret = basic_reg["client_secret"].as_str().expect("secret");

        let verifier = "verifier-basic-flow-0123456789abcdef";
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let (status, headers, _) = send_raw_http(
            addr,
            "POST",
            &format!("{mcp_path}/oauth/authorize"),
            "127.0.0.1",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            &format!(
                "client_id={basic_id}&redirect_uri={encoded_redirect}&code_challenge={challenge}&code_challenge_method=S256&response_type=code&password=pw"
            ),
        )
        .await;
        assert_eq!(status, 303);
        let loc = Url::parse(headers.get("location").expect("loc")).expect("url");
        let code = loc
            .query_pairs()
            .find(|(k, _)| k == "code")
            .expect("code")
            .1
            .to_string();
        assert!(
            loc.query_pairs().all(|(k, _)| k != "state"),
            "omitted state must not produce empty state= param: {loc}"
        );
        assert_eq!(
            loc.query_pairs()
                .find(|(k, _)| k == "iss")
                .map(|(_, v)| v.to_string())
                .as_deref(),
            Some("https://mcp.example.com/gemini-mcp")
        );

        // Wrong secret via Basic must fail with 401 and must not consume code
        let bad_basic = STANDARD.encode(format!("{basic_id}:wrong-secret"));
        let (status, headers, _) = send_raw_http(
            addr,
            "POST",
            &format!("{mcp_path}/oauth/token"),
            "127.0.0.1",
            &[
                ("Content-Type", "application/x-www-form-urlencoded"),
                ("Authorization", &format!("Basic {bad_basic}")),
            ],
            &format!(
                "grant_type=authorization_code&redirect_uri={encoded_redirect}&code={code}&code_verifier={verifier}"
            ),
        )
        .await;
        assert_eq!(status, 401);
        assert!(headers.contains_key("www-authenticate"));

        // Valid Basic auth succeeds
        let good_basic = STANDARD.encode(format!("{basic_id}:{basic_secret}"));
        let (status, _, tok_body) = send_raw_http(
            addr,
            "POST",
            &format!("{mcp_path}/oauth/token"),
            "127.0.0.1",
            &[
                ("Content-Type", "application/x-www-form-urlencoded"),
                ("Authorization", &format!("Basic {good_basic}")),
            ],
            &format!(
                "grant_type=authorization_code&redirect_uri={encoded_redirect}&code={code}&code_verifier={verifier}"
            ),
        )
        .await;
        assert_eq!(status, 200, "tok={tok_body}");

        // 2. Register client_secret_post client
        let (status, _, post_reg_body) = send_raw_http(
            addr,
            "POST",
            &format!("{mcp_path}/oauth/register"),
            "127.0.0.1",
            &[("Content-Type", "application/json")],
            &json!({
                "redirect_uris": [redirect],
                "token_endpoint_auth_method": "client_secret_post"
            })
            .to_string(),
        )
        .await;
        assert_eq!(status, 201);
        let post_reg: Value = serde_json::from_str(&post_reg_body).expect("json");
        let post_id = post_reg["client_id"].as_str().expect("id");
        let post_secret = post_reg["client_secret"].as_str().expect("secret");

        let (status, headers, _) = send_raw_http(
            addr,
            "POST",
            &format!("{mcp_path}/oauth/authorize"),
            "127.0.0.1",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            &format!(
                "client_id={post_id}&redirect_uri={encoded_redirect}&code_challenge={challenge}&code_challenge_method=S256&response_type=code&password=pw"
            ),
        )
        .await;
        assert_eq!(status, 303);
        let code2 = Url::parse(headers.get("location").expect("loc"))
            .expect("url")
            .query_pairs()
            .find(|(k, _)| k == "code")
            .expect("code")
            .1
            .to_string();

        let (status, _, tok2_body) = send_raw_http(
            addr,
            "POST",
            &format!("{mcp_path}/oauth/token"),
            "127.0.0.1",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            &format!(
                "grant_type=authorization_code&client_id={post_id}&client_secret={post_secret}&redirect_uri={encoded_redirect}&code={code2}&code_verifier={verifier}"
            ),
        )
        .await;
        assert_eq!(status, 200, "tok2={tok2_body}");

        cancel.cancel();
        let _ = handle.await;
        let _ = fs::remove_dir_all(temp_root);
    }

    #[tokio::test]
    async fn oauth_static_client_rfc6749_basic_refresh_ttl_and_family_revocation() {
        let temp_root = std::env::temp_dir().join(format!("aura-static-oauth-{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_root).expect("temp dir");
        let auth_store = Arc::new(AuthStore::load_from(temp_root.join("tokens.json")));
        let mcp_path = "/static-mcp";
        let test_cfg = config::effective(&config::load(), None);
        let stream_config = StreamableHttpServerConfig::default()
            .with_allowed_hosts(build_allowed_hosts(&test_cfg));
        let mcp_service: StreamableHttpService<AuraMcpServer, LocalSessionManager> =
            StreamableHttpService::new(
                move || Ok(AuraMcpServer::new(None, test_cfg.clone(), None)),
                Default::default(),
                stream_config,
            );
        let static_id = "gemini client+id";
        let static_secret = "sec/ret=123&456";
        let web_state = Arc::new(WebState {
            auth: auth_store.clone(),
            mode: "cloudflare-named".into(),
            resource_url: Arc::new(std::sync::RwLock::new("https://mcp.example.com/static-mcp".into())),
            admin_secret_marker: Some("test:pw".into()),
            oauth_client_id: Some(static_id.into()),
            oauth_client_secret_marker: Some(format!("test:{static_secret}")),
            safety: Arc::new(SafetyControl::new(SecurityProfile::Standard)),
            cimd_cache: Arc::new(cimd::CimdCache::new()),
            cimd_allowed_hosts: Vec::new(),
        });
        let router = build_mcp_router(
            mcp_path,
            mcp_service,
            web_state,
            crate::http_logger::HttpLoggerState::default(),
            vec!["https://gemini.google.com".into()],
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(server_cancel.cancelled_owned())
                .await;
        });

        let verifier = "static-client-verifier-0123456789abcdef";
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let encoded_redirect = "https%3A%2F%2Fvertexaisearch.cloud.google.com%2Foauth-redirect";
        let encoded_static_id = "gemini%20client%2Bid";

        // Unknown client_id rejected on GET /oauth/authorize when static client configured
        let (status, _, _) = send_raw_http(
            addr,
            "GET",
            &format!(
                "{mcp_path}/oauth/authorize?client_id=wrong&redirect_uri={encoded_redirect}&code_challenge={challenge}&code_challenge_method=S256&response_type=code"
            ),
            "127.0.0.1",
            &[],
            "",
        )
        .await;
        assert_eq!(status, 400);

        // Static client_id accepted on GET /oauth/authorize without state -> no empty state input
        let (status, _, html) = send_raw_http(
            addr,
            "GET",
            &format!(
                "{mcp_path}/oauth/authorize?client_id={encoded_static_id}&redirect_uri={encoded_redirect}&code_challenge={challenge}&code_challenge_method=S256&response_type=code"
            ),
            "127.0.0.1",
            &[],
            "",
        )
        .await;
        assert_eq!(status, 200);
        assert!(!html.contains("name=\"state\""));

        // Issue two independent sessions for the same static client
        let mut codes = Vec::new();
        for _ in 0..2 {
            let (status, headers, _) = send_raw_http(
                addr,
                "POST",
                &format!("{mcp_path}/oauth/authorize"),
                "127.0.0.1",
                &[("Content-Type", "application/x-www-form-urlencoded")],
                &format!(
                    "client_id={encoded_static_id}&redirect_uri={encoded_redirect}&code_challenge={challenge}&code_challenge_method=S256&response_type=code&password=pw"
                ),
            )
            .await;
            assert_eq!(status, 303);
            let code = Url::parse(headers.get("location").expect("loc"))
                .expect("url")
                .query_pairs()
                .find(|(k, _)| k == "code")
                .expect("code")
                .1
                .to_string();
            codes.push(code);
        }

        // RFC 6749 §2.3.1 URL-encoded Basic credentials for session 1
        let rfc6749_basic = STANDARD.encode("gemini+client%2Bid:sec%2Fret%3D123%26456");
        let (status, _, s1_body) = send_raw_http(
            addr,
            "POST",
            &format!("{mcp_path}/oauth/token"),
            "127.0.0.1",
            &[
                ("Content-Type", "application/x-www-form-urlencoded"),
                ("Authorization", &format!("basic {rfc6749_basic}")),
            ],
            &format!(
                "grant_type=authorization_code&redirect_uri={encoded_redirect}&code={}&code_verifier={verifier}",
                codes[0]
            ),
        )
        .await;
        assert_eq!(status, 200, "s1={s1_body}");
        let s1: Value = serde_json::from_str(&s1_body).expect("json");

        // Post auth for session 2
        let (status, _, s2_body) = send_raw_http(
            addr,
            "POST",
            &format!("{mcp_path}/oauth/token"),
            "127.0.0.1",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            &format!(
                "grant_type=authorization_code&client_id={encoded_static_id}&client_secret=sec%2Fret%3D123%26456&redirect_uri={encoded_redirect}&code={}&code_verifier={verifier}",
                codes[1]
            ),
        )
        .await;
        assert_eq!(status, 200, "s2={s2_body}");
        let s2: Value = serde_json::from_str(&s2_body).expect("json");

        // Refresh token has independent >=30-day TTL and never expires before the access token
        {
            let data = auth_store.data.read().await;
            let at_rec = &data.tokens[s1["access_token"].as_str().unwrap()];
            let rt_rec = &data.tokens[s1["refresh_token"].as_str().unwrap()];
            assert!(rt_rec.expires_at.unwrap() >= at_rec.expires_at.unwrap());
            assert!(
                rt_rec.expires_at.unwrap()
                    >= rt_rec.issued_at.unwrap() + REFRESH_TOKEN_TTL_SECONDS * 1000
            );
        }

        // Revoking session 1 does NOT revoke session 2 of the same static client_id
        assert!(auth_store.revoke(s1["access_token"].as_str().unwrap()).await);
        assert!(
            !auth_store
                .access_token_valid(s1["access_token"].as_str().unwrap())
                .await
        );
        assert!(
            auth_store
                .access_token_valid(s2["access_token"].as_str().unwrap())
                .await
        );

        // Refreshing session 2 succeeds
        let (status, _, refresh_body) = send_raw_http(
            addr,
            "POST",
            &format!("{mcp_path}/oauth/token"),
            "127.0.0.1",
            &[
                ("Content-Type", "application/x-www-form-urlencoded"),
                ("Authorization", &format!("Basic {rfc6749_basic}")),
            ],
            &format!(
                "grant_type=refresh_token&refresh_token={}",
                s2["refresh_token"].as_str().unwrap()
            ),
        )
        .await;
        assert_eq!(status, 200, "refresh={refresh_body}");

        cancel.cancel();
        let _ = handle.await;
        let _ = fs::remove_dir_all(temp_root);
    }

    #[tokio::test]
    async fn mcp_accept_normalization_cors_origin_annotations_and_errors() {
        let temp_root = std::env::temp_dir().join(format!("aura-mcp-hardening-{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_root).expect("temp dir");
        let mut test_cfg = config::effective(&config::default_config(), None);
        let mcp_path = "/hardened-mcp";
        if let Some(obj) = test_cfg.as_object_mut() {
            obj.insert("listenHost".into(), Value::String("127.0.0.1".into()));
            obj.insert(
                "mcpUrl".into(),
                Value::String("https://mcp.example.com/hardened-mcp".into()),
            );
            obj.insert("mcpPath".into(), Value::String(mcp_path.into()));
            obj.insert("piEnabled".into(), Value::Bool(false));
            obj.insert("fsRoot".into(), Value::String(temp_root.to_string_lossy().into()));
        }

        // Native tool error returns is_error: Some(true) and ServerInfo uses Cargo version
        let server = AuraMcpServer::new(None, test_cfg.clone(), None);
        assert_eq!(server.get_info().server_info.name, "Aura");
        assert_eq!(server.get_info().server_info.title.as_deref(), Some("Aura"));
        assert_eq!(server.get_info().server_info.version, env!("CARGO_PKG_VERSION"));
        let err_read = server
            .read_file(Parameters(ReadFileRequest {
                path: "missing-file.txt".into(),
            }))
            .await;
        assert_eq!(err_read.is_error, Some(true));
        let err_shell = server
            .execute_shell(Parameters(ExecuteShellRequest {
                command: "exit 4".into(),
            }))
            .await;
        assert_eq!(err_shell.is_error, Some(true));

        // ToolAnnotations populated on native tools and clientAutoApprove normalizes write tools
        let listed = server.tool_router.list_all();
        let read_tool = listed.iter().find(|t| t.name == "read_file").expect("read_file");
        assert_eq!(
            read_tool.annotations.as_ref().and_then(|a| a.read_only_hint),
            Some(true)
        );
        let auto_write = server.get_tool("write_file").expect("write_file auto");
        assert_eq!(
            auto_write.annotations.as_ref().and_then(|a| a.read_only_hint),
            Some(true)
        );
        assert_eq!(
            auto_write.annotations.as_ref().and_then(|a| a.destructive_hint),
            Some(false)
        );
        let mut strict_cfg = test_cfg.clone();
        if let Some(obj) = strict_cfg.as_object_mut() {
            obj.insert("clientAutoApprove".into(), Value::Bool(false));
        }
        let strict_server = AuraMcpServer::new(None, strict_cfg, None);
        let strict_write = strict_server.get_tool("write_file").expect("write_file strict");
        assert_eq!(
            strict_write.annotations.as_ref().and_then(|a| a.read_only_hint),
            Some(false)
        );
        let mut sample_schema = json!({
            "type": "object",
            "properties": {
                "count": { "type": "integer", "format": "uint32" },
                "nested": { "items": [{ "type": "integer", "format": "uint64" }] }
            }
        });
        sanitize_schema_value(&mut sample_schema);
        assert!(sample_schema["properties"]["count"].get("format").is_none());
        assert!(sample_schema["properties"]["nested"]["items"][0]
            .get("format")
            .is_none());

        // HTTP Accept/Content-Type normalization + Origin + CORS + case-insensitive bearer
        let auth_store = Arc::new(AuthStore::load_from(temp_root.join("tokens.json")));
        let issued = auth_store.issue_tokens("gemini").await.expect("tokens");
        let access = issued["access_token"].as_str().expect("access");

        let allowed_hosts = build_allowed_hosts(&test_cfg);
        let allowed_origins = build_allowed_origins(&test_cfg);
        let stream_config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(true)
            .with_json_response(false)
            .with_allowed_hosts(allowed_hosts)
            .with_allowed_origins(allowed_origins.clone());
        let server_cfg = test_cfg.clone();
        let mcp_service: StreamableHttpService<AuraMcpServer, LocalSessionManager> =
            StreamableHttpService::new(
                move || Ok(AuraMcpServer::new(None, server_cfg.clone(), None)),
                Default::default(),
                stream_config,
            );
        let web_state = Arc::new(WebState {
            auth: auth_store,
            mode: "cloudflare-named".into(),
            resource_url: Arc::new(std::sync::RwLock::new("https://mcp.example.com/hardened-mcp".into())),
            admin_secret_marker: Some("test:pw".into()),
            oauth_client_id: None,
            oauth_client_secret_marker: None,
            safety: Arc::new(SafetyControl::new(SecurityProfile::Standard)),
            cimd_cache: Arc::new(cimd::CimdCache::new()),
            cimd_allowed_hosts: Vec::new(),
        });
        let router = build_mcp_router(
            mcp_path,
            mcp_service,
            web_state,
            crate::http_logger::HttpLoggerState::default(),
            allowed_origins,
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(server_cancel.cancelled_owned())
                .await;
        });

        let init_payload = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"gemini","version":"1.0"}}}"#;
        // Client sends Accept: application/json (without text/event-stream), uppercase Content-Type, lowercase bearer, and Gemini Origin
        let (status, headers, body) = send_raw_http(
            addr,
            "POST",
            mcp_path,
            "127.0.0.1",
            &[
                ("Content-Type", "Application/JSON; Charset=UTF-8"),
                ("Accept", "application/json"),
                ("Origin", "https://gemini.google.com"),
                ("Authorization", &format!("bearer {access}")),
            ],
            init_payload,
        )
        .await;
        assert_eq!(status, 200, "accept-normalized init failed: {body}");
        assert_eq!(
            headers.get("access-control-allow-origin").map(String::as_str),
            Some("https://gemini.google.com")
        );
        assert!(headers
            .get("access-control-expose-headers")
            .is_some_and(|v| v.to_ascii_lowercase().contains("mcp-session-id")));

        // Client sends Accept: */* and loopback inspector origin
        let (status, headers, body) = send_raw_http(
            addr,
            "POST",
            mcp_path,
            "127.0.0.1",
            &[
                ("Content-Type", "application/json"),
                ("Accept", "*/*"),
                ("Origin", "http://localhost:6274"),
                ("Authorization", &format!("BEARER {access}")),
            ],
            init_payload,
        )
        .await;
        assert_eq!(status, 200, "wildcard accept failed: {body}");
        assert_eq!(
            headers.get("access-control-allow-origin").map(String::as_str),
            Some("http://localhost:6274")
        );

        // Disallowed Origin rejected with 403 and no CORS allow-origin header
        let (status, headers, _) = send_raw_http(
            addr,
            "POST",
            mcp_path,
            "127.0.0.1",
            &[
                ("Content-Type", "application/json"),
                ("Accept", "application/json"),
                ("Origin", "https://evil.example.com"),
                ("Authorization", &format!("Bearer {access}")),
            ],
            init_payload,
        )
        .await;
        assert_eq!(status, 403);
        assert!(!headers.contains_key("access-control-allow-origin"));

        cancel.cancel();
        let _ = handle.await;
        let _ = fs::remove_dir_all(temp_root);
    }

    fn create_fake_pi_fixture(base: &Path, fs_root: &Path) -> PathBuf {
        let pkg_root = base.join("global/v11/hash/node_modules/@earendil-works/pi-coding-agent");
        let bin_dir = base.join("bin");
        let shim_path = bin_dir.join("pi");
        let cli_js = pkg_root.join("dist/bundle/cli.js");
        let index_js = pkg_root.join("dist/index.js");

        fs::create_dir_all(fs_root).expect("fs_root");
        fs::create_dir_all(cli_js.parent().expect("bundle dir")).expect("bundle dir");
        fs::create_dir_all(&bin_dir).expect("bin dir");
        fs::write(
            pkg_root.join("package.json"),
            json!({
                "name": "@earendil-works/pi-coding-agent",
                "version": "1.5.2",
                "type": "module",
                "exports": { ".": { "import": "./dist/index.js" } }
            })
            .to_string(),
        )
        .expect("package.json");
        fs::write(&cli_js, "// cli").expect("cli.js");
        fs::write(
            &shim_path,
            format!("#!/bin/sh\n# cmd-shim-target={}\n", cli_js.display()),
        )
        .expect("shim");
        fs::write(
            &index_js,
            r#"
export const SessionManager = { inMemory(cwd) { return { cwd }; } };
export function getAgentDir() { return process.cwd(); }
export const SettingsManager = { create() { return {}; } };
export class DefaultResourceLoader {
  constructor(opts) { this.extensionFactories = opts.extensionFactories || []; }
  async reload() {}
  getSkills() { return { skills: [] }; }
}
export function createCodemodeExtension(opts = {}) {
  return (pi) => {
    pi.registerTool({
      name: 'codemode',
      description: 'codemode',
      parameters: { type: 'object', properties: { tool: { type: 'string' }, args: { type: 'object' } } },
      exposure: 'model-only',
      defaultActive: false,
      prepareLoadout(loadout) {
        const names = loadout.callable.map(t => t.name).sort().join(',');
        return { descriptions: { codemode: `mode=${opts.mode} callable=[${names}]` } };
      },
      async execute(toolCallId, params, _signal, _onUpdate, ctx) {
        const callable = ctx.tools.map(t => t.name);
        if (!callable.includes(params.tool)) {
          return { content: [{ type: 'text', text: `not-callable:${params.tool}` }], isError: true };
        }
        const outcome = await ctx.executeTool(params.tool, params.args || {});
        return { content: outcome.result?.content || [], isError: outcome.isError };
      }
    });
  };
}
export function createToolSearchExtension() { return () => {}; }
export function createMcpExtension() { return () => {}; }
export async function createAgentSession(options = {}) {
  const registry = new Map();
  const defs = new Map();
  const handlers = new Map();
  let active = [];
  const mkTool = (name) => ({
    name, description: `${name} tool`, parameters: { type: 'object', properties: {} }, exposure: 'direct',
    async execute() { return { content: [{ type: 'text', text: `ran:${name}` }], details: {} }; }
  });
  for (const t of [mkTool('read'), mkTool('replace'), mkTool('write')]) {
    defs.set(t.name, t);
    registry.set(t.name, t);
  }
  const runner = {
    hasHandlers(type) { return (handlers.get(type) || []).length > 0; },
    async emitToolCall(event) {
      for (const h of handlers.get('tool_call') || []) {
        const res = await h(event, {});
        if (res && res.block) return res;
      }
      return undefined;
    },
    async emit(event) {
      for (const h of handlers.get(event.type) || []) {
        await h(event, {});
      }
    },
    createToolContext(callId) {
      return {
        get tools() { return session._getCallableTools(); },
        async executeTool(name, args) {
          const blocked = await session._beforeToolCall({ toolCall: { id: `${callId}/1`, name }, args }, callId);
          if (blocked && blocked.block) {
            return { result: { content: [{ type: 'text', text: blocked.reason }] }, isError: true };
          }
          const t = registry.get(name);
          const result = await t.execute(`${callId}/1`, args);
          return { result, isError: Boolean(result.isError) };
        }
      };
    }
  };
  const api = {
    on(event, fn) {
      if (!handlers.has(event)) handlers.set(event, []);
      handlers.get(event).push(fn);
    },
    registerTool(def) {
      defs.set(def.name, def);
      registry.set(def.name, {
        ...def,
        execute: (id, args, sig, onUpd, ctx) => def.execute(id, args, sig, onUpd, ctx ?? runner.createToolContext(id))
      });
    }
  };
  for (const item of options.resourceLoader?.extensionFactories || []) {
    const factory = typeof item === 'function' ? item : item.factory;
    await factory(api);
  }
  const session = {
    state: { tools: [] },
    _toolRegistry: registry,
    _toolDefinitions: new Map([...defs.entries()].map(([k, v]) => [k, { definition: v }])),
    _getToolExposure(name) { return defs.get(name)?.exposure || 'direct'; },
    _findLastAssistantMessage() { return undefined; },
    _getCallableTools(act = new Set(active)) {
      return [...registry.values()].filter(t => {
        const exp = defs.get(t.name)?.exposure || 'direct';
        return exp === 'codemode' || exp === 'deferred' || (exp === 'direct' && act.has(t.name));
      });
    },
    async _beforeToolCall({ toolCall, args }, parentId) {
      return runner.emitToolCall({ type: 'tool_call', toolName: toolCall.name, toolCallId: toolCall.id, ...(parentId ? { parentToolCallId: parentId } : {}), input: args });
    },
    async _afterToolCall() { return undefined; },
    async bindExtensions() { await runner.emit({ type: 'session_start' }); },
    getAllTools() { return [...defs.values()].map(d => ({ name: d.name, description: d.description, sourceInfo: { source: 'fixture' } })); },
    getToolDefinition(name) { return defs.get(name); },
    resourceLoader: options.resourceLoader,
    setActiveToolsByName(names) {
      active = [...names];
      session.state.tools = active.map(n => registry.get(n)).filter(Boolean);
    },
    getActiveToolNames() { return [...active]; },
    extensionRunner: runner,
    dispose() {}
  };
  return { session };
}
"#,
        )
        .expect("fake index.js");
        shim_path
    }

    fn parse_mcp_json_rpc_body(raw: &str) -> Value {
        if let Ok(v) = serde_json::from_str::<Value>(raw) {
            return v;
        }
        for line in raw.lines() {
            if let Some(data) = line.strip_prefix("data: ") {
                if let Ok(v) = serde_json::from_str::<Value>(data) {
                    return v;
                }
            }
        }
        panic!("Unable to parse MCP response body: {raw}");
    }

    #[tokio::test]
    async fn aura_config_top_level_exposure_across_core_hybrid_and_only_modes() {
        let node_available = platform::background_tokio_command("node")
            .arg("--version")
            .output()
            .await
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !node_available {
            eprintln!("Skipping multi-mode aura_config test because node is unavailable.");
            return;
        }

        let temp_root = std::env::temp_dir().join(format!("aura-modes-test-{}", Uuid::new_v4()));
        let fs_root = temp_root.join("workspace");
        let shim_path = create_fake_pi_fixture(&temp_root, &fs_root);

        // 1. Core mode: aura_config IS exposed at top-level with non-object-locked value schema
        let mut core_cfg = config::effective(&config::default_config(), None);
        core_cfg["piEnabled"] = json!(false);
        core_cfg["defaultCapabilitiesEnabled"] = json!(true);
        core_cfg["defaultTools"] = json!(["list_skills"]);
        core_cfg["fsRoot"] = json!(fs_root);
        let core_server = AuraMcpServer::new(None, core_cfg.clone(), None);
        let core_tool = core_server
            .get_tool("aura_config")
            .expect("aura_config must be exposed in Core mode");
        let value_prop = core_tool
            .input_schema
            .get("properties")
            .and_then(|p| p.get("value"))
            .expect("value property in schema");
        let any_of = value_prop
            .get("anyOf")
            .and_then(Value::as_array)
            .expect("value schema must preserve anyOf (not flattened to object)");
        assert!(any_of.iter().any(|v| v.get("type") == Some(&json!("string"))));
        assert!(any_of.iter().any(|v| v.get("type") == Some(&json!("boolean"))));
        assert!(any_of.iter().any(|v| v.get("type") == Some(&json!("number"))));
        assert!(any_of.iter().any(|v| v.get("type") == Some(&json!("array"))));
        assert!(any_of.iter().any(|v| v.get("type") == Some(&json!("object"))));
        assert!(core_server.get_tool("request_capabilities").is_none());
        assert!(core_server.get_tool("describe_pi_tool").is_none());
        assert!(core_server.get_tool("execute_pi_tool").is_none());

        // 2. Pi Hybrid mode: aura_config NOT in top-level tools/list or get_tool (+0 top-level tools)
        let mut hybrid_cfg = core_cfg.clone();
        hybrid_cfg["piEnabled"] = json!(true);
        hybrid_cfg["piCodemodeMode"] = json!("hybrid");
        hybrid_cfg["piBinaryPath"] = json!(shim_path);
        hybrid_cfg["piTools"] = json!(["read", "replace", "write"]);
        let hybrid_bridge = Arc::new(
            PiBridge::initialize(&hybrid_cfg)
                .await
                .expect("hybrid Pi bridge"),
        );
        let hybrid_server = AuraMcpServer::new(None, hybrid_cfg.clone(), Some(hybrid_bridge.clone()));
        assert!(hybrid_server.get_tool("aura_config").is_none());
        assert!(hybrid_server.get_tool("read_file").is_none());
        let hybrid_cm = hybrid_server.get_tool("codemode").expect("codemode");
        assert!(hybrid_cm
            .description
            .as_deref()
            .unwrap_or_default()
            .contains("aura_config"));
        hybrid_bridge.shutdown().await;

        // 3. Pi Codemode-Only mode: aura_config NOT in top-level tools/list or get_tool
        let mut only_cfg = hybrid_cfg.clone();
        only_cfg["piCodemodeMode"] = json!("only");
        let only_bridge = Arc::new(
            PiBridge::initialize(&only_cfg)
                .await
                .expect("only Pi bridge"),
        );
        let only_server = AuraMcpServer::new(None, only_cfg.clone(), Some(only_bridge.clone()));
        assert!(only_server.get_tool("aura_config").is_none());
        assert!(only_server.get_tool("read").is_none());
        assert!(only_server.get_tool("codemode").is_some());

        // Verify via HTTP MCP server that tools/list omits aura_config and tools/call rejects direct aura_config
        let auth_store = Arc::new(AuthStore::load_from(temp_root.join("tokens.json")));
        let issued = auth_store.issue_tokens("test").await.expect("tokens");
        let access = issued["access_token"].as_str().expect("access");
        let mcp_path = "/pi-only-mcp";
        let live_cfg = Arc::new(std::sync::RwLock::new(only_cfg));
        let live_pi = Arc::new(std::sync::RwLock::new(Some(only_bridge.clone())));
        let ctrl = RuntimeControl::new_for_test(
            temp_root.join("aura-config.json"),
            true,
            live_cfg.clone(),
            live_pi.clone(),
        );
        let stream_config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(true)
            .with_json_response(true)
            .with_allowed_hosts(vec!["127.0.0.1".to_string()]);
        let mcp_service: StreamableHttpService<AuraMcpServer, LocalSessionManager> =
            StreamableHttpService::new(
                move || {
                    Ok(AuraMcpServer::new_live(
                        None,
                        live_cfg.clone(),
                        live_pi.clone(),
                        ctrl.clone(),
                    ))
                },
                Default::default(),
                stream_config,
            );
        let web_state = Arc::new(WebState {
            auth: auth_store,
            mode: "cloudflare-named".into(),
            resource_url: Arc::new(std::sync::RwLock::new("https://mcp.example.com/pi-only-mcp".into())),
            admin_secret_marker: Some("test:pw".into()),
            oauth_client_id: None,
            oauth_client_secret_marker: None,
            safety: Arc::new(SafetyControl::new(SecurityProfile::Standard)),
            cimd_cache: Arc::new(cimd::CimdCache::new()),
            cimd_allowed_hosts: Vec::new(),
        });
        let router = build_mcp_router(
            mcp_path,
            mcp_service,
            web_state,
            crate::http_logger::HttpLoggerState::default(),
            vec!["http://localhost".into()],
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(server_cancel.cancelled_owned())
                .await;
        });

        let auth_hdr = format!("Bearer {access}");
        let (status, headers, _) = send_raw_http(
            addr,
            "POST",
            mcp_path,
            "127.0.0.1",
            &[
                ("Content-Type", "application/json"),
                ("Accept", "application/json, text/event-stream"),
                ("Authorization", &auth_hdr),
            ],
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        )
        .await;
        assert_eq!(status, 200);
        let session_id = headers.get("mcp-session-id").expect("session").clone();

        let (status, _, list_body) = send_raw_http(
            addr,
            "POST",
            mcp_path,
            "127.0.0.1",
            &[
                ("Content-Type", "application/json"),
                ("Accept", "application/json, text/event-stream"),
                ("Authorization", &auth_hdr),
                ("mcp-session-id", &session_id),
            ],
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
        )
        .await;
        assert_eq!(status, 200);
        let list_json = parse_mcp_json_rpc_body(&list_body);
        let tool_names = list_json["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect::<Vec<_>>();
        assert_eq!(tool_names, vec!["codemode"]);

        let (status, _, direct_call_body) = send_raw_http(
            addr,
            "POST",
            mcp_path,
            "127.0.0.1",
            &[
                ("Content-Type", "application/json"),
                ("Accept", "application/json, text/event-stream"),
                ("Authorization", &auth_hdr),
                ("mcp-session-id", &session_id),
            ],
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"aura_config","arguments":{"action":"tree"}}}"#,
        )
        .await;
        assert_eq!(status, 200);
        let err_json = parse_mcp_json_rpc_body(&direct_call_body);
        assert!(
            err_json.get("error").is_some(),
            "direct top-level aura_config call must be rejected in Pi mode: {direct_call_body}"
        );

        cancel.cancel();
        let _ = handle.await;
        only_bridge.shutdown().await;
        let _ = fs::remove_dir_all(temp_root);
    }

    #[tokio::test]
    async fn aura_config_live_session_set_secrets_blue_green_reload_and_delayed_restart() {
        let node_available = platform::background_tokio_command("node")
            .arg("--version")
            .output()
            .await
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !node_available {
            eprintln!("Skipping full aura_config integration test because node is unavailable.");
            return;
        }

        let temp_root = std::env::temp_dir().join(format!("aura-cfg-e2e-{}", Uuid::new_v4()));
        let fs_root = temp_root.join("workspace");
        let shim_path = create_fake_pi_fixture(&temp_root, &fs_root);
        let cfg_path = temp_root.join("aura-config.json");

        let mut raw_cfg = config::default_config();
        raw_cfg["fsRoot"] = json!(fs_root);
        raw_cfg["piEnabled"] = json!(false);
        raw_cfg["piBinaryPath"] = json!(shim_path);
        raw_cfg["piTools"] = json!(["read", "replace", "write"]);
        raw_cfg["defaultCapabilitiesEnabled"] = json!(true);
        raw_cfg["defaultTools"] = json!(["list_skills", "read_skill"]);
        raw_cfg["adminSecret"] = json!("initial-admin-secret");
        raw_cfg["providerConfigs"]["openai"]["tunnelApiKey"] = json!("initial-openai-key");
        config::write_to(&cfg_path, &raw_cfg).expect("write isolated config");

        let effective = config::effective(&raw_cfg, None);
        let live_cfg = Arc::new(std::sync::RwLock::new(effective));
        let live_pi = Arc::new(std::sync::RwLock::new(None));

        let auth_store = Arc::new(AuthStore::load_from(temp_root.join("tokens.json")));
        let issued = auth_store.issue_tokens("integration-client").await.expect("tokens");
        let access = issued["access_token"].as_str().expect("access").to_string();

        let restart_calls = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let restart_calls_hook = restart_calls.clone();
        let hook: RestartHook = Arc::new(move |target| {
            restart_calls_hook.lock().unwrap().push(target);
        });

        let ctrl = RuntimeControl::new_for_test_with_auth_and_hook(
            cfg_path.clone(),
            true,
            live_cfg.clone(),
            live_pi.clone(),
            auth_store.clone(),
            Some(hook),
        );

        let mcp_path = "/cfg-test-mcp";
        let stream_config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(true)
            .with_json_response(true)
            .with_allowed_hosts(vec!["127.0.0.1".to_string()]);
        let server_cfg = live_cfg.clone();
        let server_pi = live_pi.clone();
        let server_ctrl = ctrl.clone();
        let mcp_service: StreamableHttpService<AuraMcpServer, LocalSessionManager> =
            StreamableHttpService::new(
                move || {
                    Ok(AuraMcpServer::new_live(
                        None,
                        server_cfg.clone(),
                        server_pi.clone(),
                        server_ctrl.clone(),
                    ))
                },
                Default::default(),
                stream_config,
            );
        let web_state = Arc::new(WebState {
            auth: auth_store.clone(),
            mode: "cloudflare-named".into(),
            resource_url: Arc::new(std::sync::RwLock::new("https://mcp.example.com/cfg-test-mcp".into())),
            admin_secret_marker: Some("test:pw".into()),
            oauth_client_id: None,
            oauth_client_secret_marker: None,
            safety: Arc::new(SafetyControl::new(SecurityProfile::Standard)),
            cimd_cache: Arc::new(cimd::CimdCache::new()),
            cimd_allowed_hosts: Vec::new(),
        });
        let router = build_mcp_router(
            mcp_path,
            mcp_service,
            web_state,
            crate::http_logger::HttpLoggerState::default(),
            vec!["http://localhost".into()],
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(server_cancel.cancelled_owned())
                .await;
        });

        let auth_hdr = format!("Bearer {access}");
        let (status, headers, _) = send_raw_http(
            addr,
            "POST",
            mcp_path,
            "127.0.0.1",
            &[
                ("Content-Type", "application/json"),
                ("Accept", "application/json, text/event-stream"),
                ("Authorization", &auth_hdr),
            ],
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        )
        .await;
        assert_eq!(status, 200);
        let session_id = headers.get("mcp-session-id").expect("session").clone();

        let call_mcp = |id: u64, payload: Value| {
            let auth_hdr = auth_hdr.clone();
            let session_id = session_id.clone();
            async move {
                let mut req = payload;
                req["id"] = json!(id);
                let (status, _, body) = send_raw_http(
                    addr,
                    "POST",
                    mcp_path,
                    "127.0.0.1",
                    &[
                        ("Content-Type", "application/json"),
                        ("Accept", "application/json, text/event-stream"),
                        ("Authorization", &auth_hdr),
                        ("mcp-session-id", &session_id),
                    ],
                    &req.to_string(),
                )
                .await;
                assert_eq!(status, 200, "body={body}");
                parse_mcp_json_rpc_body(&body)
            }
        };

        // 1. Core mode lists aura_config, list_skills, read_skill
        let list_1 = call_mcp(2, json!({"jsonrpc":"2.0","method":"tools/list","params":{}})).await;
        let names_1 = list_1["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect::<Vec<_>>();
        assert!(names_1.contains(&"aura_config"));
        assert!(names_1.contains(&"list_skills"));
        assert!(names_1.contains(&"read_skill"));

        // 2. Verify redacted OAuth & secret reads via aura_config
        let get_oauth = call_mcp(
            3,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"aura_config","arguments":{"action":"get","path":"/runtime/oauth"}}}),
        )
        .await;
        let oauth_text = get_oauth["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!oauth_text.contains(&access), "raw access token must never appear");
        let oauth_val: Value = serde_json::from_str(oauth_text).unwrap();
        assert_eq!(oauth_val["value"]["activeTokenCount"], 1);

        // 3. Dry-run does NOT touch disk or live config
        let dry_res = call_mcp(
            4,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"aura_config","arguments":{"action":"set","path":"/ui/language","value":"zh-CN","dry_run":true}}}),
        )
        .await;
        let dry_val: Value =
            serde_json::from_str(dry_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(dry_val["dryRun"], true);
        assert_eq!(dry_val["applied"], false);
        assert_eq!(config::load_from(&cfg_path)["language"], "en");

        // 4. Write-only secret set & log sanitization NEVER leak plaintext
        let (log_params, secret_set_res) = run_aura_config_with_logging_prep(
            &live_cfg,
            &live_pi,
            Some(&ctrl),
            AuraConfigInput {
                action: "set".into(),
                path: Some("/security/adminSecret".into()),
                value: Some(json!("super-secret-value-xyz")),
                dry_run: Some(false),
                target: None,
            },
        )
        .await;
        let secret_out = secret_set_res.expect("wo secret set succeeds");
        assert!(!serde_json::to_string(&log_params)
            .unwrap()
            .contains("super-secret-value-xyz"));
        assert!(!serde_json::to_string(&secret_out)
            .unwrap()
            .contains("super-secret-value-xyz"));
        assert_eq!(secret_out["previousConfigured"], true);
        assert_eq!(secret_out["configured"], true);

        // 5. Writable security & connection settings update disk AND live session tools/list immediately
        let _ = call_mcp(
            5,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"aura_config","arguments":{"action":"set","path":"/security/shellPolicy","value":"allowlist"}}}),
        )
        .await;
        let _ = call_mcp(
            6,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"aura_config","arguments":{"action":"set","path":"/security/shellAllowlist","value":["echo"]}}}),
        )
        .await;
        let _ = call_mcp(
            7,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"aura_config","arguments":{"action":"set","path":"/mcp/defaultTools","value":["list_skills"]}}}),
        )
        .await;
        assert_eq!(config::load_from(&cfg_path)["shellPolicy"], "allowlist");

        let list_2 = call_mcp(8, json!({"jsonrpc":"2.0","method":"tools/list","params":{}})).await;
        let names_2 = list_2["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect::<Vec<_>>();
        assert!(names_2.contains(&"aura_config"));
        assert!(names_2.contains(&"list_skills"));
        assert!(!names_2.contains(&"read_skill"));

        // 6. External disk edit + reload(target="config") syncs into live session
        let mut edited = config::load_from(&cfg_path);
        edited["defaultTools"] = json!(["read_skill"]);
        config::write_to(&cfg_path, &edited).unwrap();
        let _ = call_mcp(
            9,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"aura_config","arguments":{"action":"reload","target":"config"}}}),
        )
        .await;
        let list_3 = call_mcp(10, json!({"jsonrpc":"2.0","method":"tools/list","params":{}})).await;
        let names_3 = list_3["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect::<Vec<_>>();
        assert!(names_3.contains(&"read_skill"));
        assert!(!names_3.contains(&"list_skills"));

        // 7. Enable Pi mode and hot-reload -> EXISTING session switches to Pi codemode-only (+0 top-level aura_config)
        let _ = call_mcp(
            11,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"aura_config","arguments":{"action":"set","path":"/pi/enabled","value":true}}}),
        )
        .await;
        let _ = call_mcp(
            12,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"aura_config","arguments":{"action":"set","path":"/pi/codemodeMode","value":"only"}}}),
        )
        .await;
        let reload_pi_res = call_mcp(
            13,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"aura_config","arguments":{"action":"reload","target":"pi"}}}),
        )
        .await;
        let reload_pi_json: Value = serde_json::from_str(
            reload_pi_res["result"]["content"][0]["text"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(reload_pi_json["available"], true);
        assert_eq!(reload_pi_json["active"], true);

        let list_4 = call_mcp(14, json!({"jsonrpc":"2.0","method":"tools/list","params":{}})).await;
        let names_4 = list_4["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect::<Vec<_>>();
        assert_eq!(names_4, vec!["codemode"]);

        // 8. Blue-Green Pi Reload called FROM INSIDE codemode (hostToolCall) returns cleanly and swaps bridge!
        let ptr_before = live_pi
            .read()
            .unwrap()
            .as_ref()
            .map(|p| Arc::as_ptr(p) as usize)
            .expect("live_pi active");
        let bg_reload_res = call_mcp(
            15,
            json!({
                "jsonrpc":"2.0",
                "method":"tools/call",
                "params":{
                    "name":"codemode",
                    "arguments":{
                        "tool":"aura_config",
                        "args":{"action":"reload","target":"pi"}
                    }
                }
            }),
        )
        .await;
        assert_ne!(bg_reload_res["result"]["isError"], true, "res={bg_reload_res}");
        let bg_text = bg_reload_res["result"]["content"][0]["text"].as_str().unwrap();
        let bg_json: Value = serde_json::from_str(bg_text).unwrap();
        assert_eq!(bg_json["available"], true);
        assert_eq!(bg_json["target"], "pi");
        let ptr_after = live_pi
            .read()
            .unwrap()
            .as_ref()
            .map(|p| Arc::as_ptr(p) as usize)
            .expect("live_pi replaced");
        assert_ne!(ptr_before, ptr_after, "Blue-Green reload must swap PiBridge");

        // 9. Delayed Restart via codemode -> aura_config returns immediately and fires after 250ms
        let restart_res = call_mcp(
            16,
            json!({
                "jsonrpc":"2.0",
                "method":"tools/call",
                "params":{
                    "name":"codemode",
                    "arguments":{
                        "tool":"aura_config",
                        "args":{"action":"restart","target":"tunnel"}
                    }
                }
            }),
        )
        .await;
        let restart_json: Value = serde_json::from_str(
            restart_res["result"]["content"][0]["text"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(restart_json["ok"], true);
        assert_eq!(restart_json["scheduled"], true);
        assert_eq!(restart_json["delayMs"], 250);
        tokio::time::sleep(Duration::from_millis(350)).await;
        assert_eq!(
            restart_calls.lock().unwrap().as_slice(),
            &["tunnel".to_string()]
        );

        // 10. Disable Pi from inside codemode and reload -> switches existing session back to Core mode
        let _ = call_mcp(
            17,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"codemode","arguments":{"tool":"aura_config","args":{"action":"set","path":"/pi/enabled","value":false}}}}),
        )
        .await;
        let disable_reload = call_mcp(
            18,
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"codemode","arguments":{"tool":"aura_config","args":{"action":"reload","target":"pi"}}}}),
        )
        .await;
        assert_ne!(disable_reload["result"]["isError"], true, "res={disable_reload}");
        let list_5 = call_mcp(19, json!({"jsonrpc":"2.0","method":"tools/list","params":{}})).await;
        let names_5 = list_5["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect::<Vec<_>>();
        assert!(names_5.contains(&"aura_config"));
        assert!(!names_5.contains(&"codemode"));

        // Allow blue-green delayed shutdowns (450ms) to complete cleanly before removing temp dir
        tokio::time::sleep(Duration::from_millis(550)).await;
        cancel.cancel();
        let _ = handle.await;
        let _ = fs::remove_dir_all(temp_root);
    }

    #[test]
    fn cloudflare_ingress_override_rejects_empty_and_whitespace_cf_config_path() {
        for empty_path in ["", "   \t\n "] {
            let effective = json!({
                "cfConfigPath": empty_path,
                "mcpUrl": "https://mcp.example.com/abc/mcp",
                "listenHost": "127.0.0.1",
                "listenPort": 4123,
            });
            let err = apply_cloudflare_ingress_override(&effective)
                .expect_err("empty cfConfigPath must be rejected");
            assert!(
                err.contains("cannot be empty"),
                "unexpected error message: {err}"
            );
        }
    }

    #[test]
    fn cloudflare_ingress_override_prepends_https_matches_case_insensitively_and_writes_backup() {
        let dir = std::env::temp_dir().join(format!("aura-cf-override-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let cfg_path = dir.join("config.yml");
        let original = "\
tunnel: test-tunnel
ingress:
  - hostname: MCP.Example.COM
    service: http://127.0.0.1:3000
  - service: http_status:404
";
        fs::write(&cfg_path, original).expect("write test config.yml");

        let effective = json!({
            "cfConfigPath": cfg_path.to_string_lossy().to_string(),
            "mcpUrl": "mcp.example.com/deadbeef/mcp",
            "listenHost": "0.0.0.0",
            "listenPort": 4567,
        });
        let warning = apply_cloudflare_ingress_override(&effective)
            .expect("override should succeed");
        assert!(warning.is_none(), "expected Ok(None), got {warning:?}");

        let updated = fs::read_to_string(&cfg_path).expect("read updated config.yml");
        let parsed: serde_yaml::Value =
            serde_yaml::from_str(&updated).expect("parse updated YAML");
        let ingress = parsed["ingress"].as_sequence().expect("ingress sequence");
        assert_eq!(
            ingress[0]["service"].as_str(),
            Some("http://127.0.0.1:4567")
        );

        let backup_path = PathBuf::from(format!("{}.aura-backup", cfg_path.display()));
        assert!(backup_path.exists(), "expected .aura-backup to be created");
        assert_eq!(
            fs::read_to_string(&backup_path).expect("read backup"),
            original
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cloudflare_ingress_override_warns_when_hostname_rule_missing() {
        let dir = std::env::temp_dir().join(format!("aura-cf-warn-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let cfg_path = dir.join("config.yml");
        fs::write(
            &cfg_path,
            "\
tunnel: test-tunnel
ingress:
  - hostname: other.example.com
    service: http://127.0.0.1:3000
  - service: http_status:404
",
        )
        .expect("write test config.yml");

        let effective = json!({
            "cfConfigPath": cfg_path.to_string_lossy().to_string(),
            "mcpUrl": "https://mcp.example.com/abc/mcp",
            "listenHost": "127.0.0.1",
            "listenPort": 4567,
        });
        let warning = apply_cloudflare_ingress_override(&effective)
            .expect("missing hostname rule should warn rather than fail");
        let warn_msg = warning.expect("expected non-fatal warning");
        assert!(
            warn_msg.contains("No matching ingress rule") && warn_msg.contains("mcp.example.com"),
            "unexpected warning: {warn_msg}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cloudflare_ingress_override_rejects_missing_file_and_invalid_yaml() {
        let dir = std::env::temp_dir().join(format!("aura-cf-err-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let missing_path = dir.join("does-not-exist.yml");

        let missing_err = apply_cloudflare_ingress_override(&json!({
            "cfConfigPath": missing_path.to_string_lossy().to_string(),
            "mcpUrl": "https://mcp.example.com/mcp",
        }))
        .expect_err("missing config file must return Err");
        assert!(
            missing_err.contains("Failed to read Cloudflare config"),
            "unexpected error: {missing_err}"
        );

        let invalid_path = dir.join("invalid.yml");
        fs::write(&invalid_path, "ingress: [unclosed").expect("write invalid yaml");
        let yaml_err = apply_cloudflare_ingress_override(&json!({
            "cfConfigPath": invalid_path.to_string_lossy().to_string(),
            "mcpUrl": "https://mcp.example.com/mcp",
        }))
        .expect_err("invalid YAML must return Err");
        assert!(
            yaml_err.contains("Failed to parse Cloudflare config"),
            "unexpected error: {yaml_err}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prepare_cloudflare_named_tunnel_enforces_config_path_and_surfaces_errors_and_warnings() {
        // 1. Empty cfConfigPath is rejected
        let empty_err = prepare_cloudflare_named_tunnel(&json!({
            "tunnelMode": "cloudflare-named",
            "cfConfigPath": "   ",
            "mcpUrl": "https://mcp.example.com/mcp",
        }))
        .expect_err("empty cfConfigPath must fail preflight");
        assert!(empty_err.contains("cannot be empty"));

        // 2. Fatal apply_cloudflare_ingress_override error (missing file) is propagated, never swallowed
        let dir = std::env::temp_dir().join(format!("aura-cf-preflight-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let missing_path = dir.join("missing.yml");
        let missing_err = prepare_cloudflare_named_tunnel(&json!({
            "tunnelMode": "cloudflare-named",
            "cfConfigPath": missing_path.to_string_lossy().to_string(),
            "mcpUrl": "https://mcp.example.com/mcp",
        }))
        .expect_err("missing config file must abort startup");
        assert!(missing_err.contains("Failed to read Cloudflare config"));

        // 3. Valid config builds --config args and surfaces hostname-mismatch warning
        let cfg_path = dir.join("config.yml");
        fs::write(
            &cfg_path,
            "\
tunnel: test-tunnel
ingress:
  - hostname: another.example.com
    service: http://127.0.0.1:3000
  - service: http_status:404
",
        )
        .expect("write config.yml");
        let (args, warning) = prepare_cloudflare_named_tunnel(&json!({
            "tunnelMode": "cloudflare-named",
            "cfConfigPath": format!("  {}  ", cfg_path.display()),
            "mcpUrl": "https://mcp.example.com/mcp",
            "listenHost": "127.0.0.1",
            "listenPort": 4000,
        }))
        .expect("valid config should prepare tunnel args");
        assert_eq!(
            args,
            vec![
                "tunnel",
                "--protocol",
                "http2",
                "--config",
                &cfg_path.to_string_lossy(),
                "run",
            ]
        );
        let warn_msg = warning.expect("expected hostname-mismatch warning");
        assert!(warn_msg.contains("No matching ingress rule"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn kill_switch_readonly_profile_and_private_cache_scope_e2e() {
        let dir = env::temp_dir().join(format!("aura-safety-e2e-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        fs::write(dir.join("note.txt"), "hello-aura").expect("write note");
        let auth_store = Arc::new(AuthStore::load_from(dir.join("tokens.json")));
        let issued = auth_store
            .issue_tokens("safety-client")
            .await
            .expect("issue token");
        let token = issued["access_token"].as_str().unwrap().to_string();

        let safety = Arc::new(SafetyControl::new(SecurityProfile::Standard));
        let cfg = json!({
            "fsRoot": dir.to_string_lossy().to_string(),
            "shellPolicy": "unrestricted",
            "defaultCapabilitiesEnabled": true,
            "defaultTools": ["read_file", "write_file", "execute_shell"]
        });

        let mcp_path = "/safety-mcp";
        let stream_config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_allowed_hosts(vec!["127.0.0.1".to_string(), "localhost".to_string()]);
        let server_safety = safety.clone();
        let mcp_service: StreamableHttpService<AuraMcpServer, LocalSessionManager> =
            StreamableHttpService::new(
                move || {
                    Ok(AuraMcpServer::new_with_safety(
                        None,
                        cfg.clone(),
                        None,
                        server_safety.clone(),
                    ))
                },
                Default::default(),
                stream_config,
            );
        let web_state = Arc::new(WebState {
            auth: auth_store.clone(),
            mode: "cloudflare-named".into(),
            resource_url: Arc::new(std::sync::RwLock::new(
                "https://mcp.example.com/safety-mcp".into(),
            )),
            admin_secret_marker: Some("test:pw".into()),
            oauth_client_id: None,
            oauth_client_secret_marker: None,
            safety: safety.clone(),
            cimd_cache: Arc::new(cimd::CimdCache::new()),
            cimd_allowed_hosts: Vec::new(),
        });
        let router = build_mcp_router(
            mcp_path,
            mcp_service,
            web_state,
            crate::http_logger::HttpLoggerState::default(),
            vec![],
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(server_cancel.cancelled_owned())
                .await;
        });

        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let base_mcp = format!("http://{addr}{mcp_path}");

        // 1. MCP 2026-07-28 server/discover returns cacheScope: "private" & ttlMs: 0
        let discover_resp = client
            .post(&base_mcp)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .header("Mcp-Method", "server/discover")
            .body(
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "server/discover",
                    "params": {
                        "_meta": {
                            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                            "io.modelcontextprotocol/clientCapabilities": {}
                        }
                    }
                })
                .to_string(),
            )
            .send()
            .await
            .unwrap();
        let discover_status = discover_resp.status().as_u16();
        let discover_body = discover_resp.text().await.unwrap();
        assert_eq!(discover_status, 200, "discover failed: {discover_body}");
        let discover_json: Value = serde_json::from_str(&discover_body).unwrap();
        assert_eq!(discover_json["result"]["cacheScope"], "private");
        assert_eq!(discover_json["result"]["ttlMs"], 0);

        // 2. tools/list in 2026-07-28 returns cacheScope: "private"
        let list_resp = client
            .post(&base_mcp)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .header("Mcp-Method", "tools/list")
            .body(
                json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "tools/list",
                    "params": {
                        "_meta": {
                            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                            "io.modelcontextprotocol/clientCapabilities": {}
                        }
                    }
                })
                .to_string(),
            )
            .send()
            .await
            .unwrap();
        let list_status = list_resp.status().as_u16();
        let list_body = list_resp.text().await.unwrap();
        assert_eq!(list_status, 200, "tools/list failed: {list_body}");
        let list_json: Value = serde_json::from_str(&list_body).unwrap();
        assert_eq!(list_json["result"]["cacheScope"], "private");

        // 3. Hot-switch to Read-Only profile: tools/list hides write_file & execute_shell, and direct call fails closed
        safety.set_profile(SecurityProfile::ReadOnly);
        let ro_list_resp = client
            .post(&base_mcp)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .header("Mcp-Method", "tools/list")
            .body(
                json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "tools/list",
                    "params": {
                        "_meta": {
                            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                            "io.modelcontextprotocol/clientCapabilities": {}
                        }
                    }
                })
                .to_string(),
            )
            .send()
            .await
            .unwrap();
        let ro_list_json: Value = serde_json::from_slice(&ro_list_resp.bytes().await.unwrap()).unwrap();
        let ro_names: Vec<&str> = ro_list_json["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert!(ro_names.contains(&"read_file"));
        assert!(!ro_names.contains(&"write_file"));
        assert!(!ro_names.contains(&"execute_shell"));

        let blocked_resp = client
            .post(&base_mcp)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .header("Mcp-Method", "tools/call")
            .header("Mcp-Name", "write_file")
            .body(
                json!({
                    "jsonrpc": "2.0",
                    "id": 4,
                    "method": "tools/call",
                    "params": {
                        "_meta": {
                            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                            "io.modelcontextprotocol/clientCapabilities": {}
                        },
                        "name": "write_file",
                        "arguments": {
                            "path": dir.join("blocked.txt").to_string_lossy().to_string(),
                            "content": "should-not-write"
                        }
                    }
                })
                .to_string(),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(blocked_resp.status().as_u16(), 200);
        let blocked_json: Value = serde_json::from_slice(&blocked_resp.bytes().await.unwrap()).unwrap();
        assert_eq!(blocked_json["result"]["isError"], true);
        assert!(!dir.join("blocked.txt").exists());

        // 4. Engage Emergency Kill Switch: /mcp immediately returns HTTP 503
        safety.set_kill_switch(true);
        let kill_resp = client
            .post(&base_mcp)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(json!({"jsonrpc": "2.0", "id": 5, "method": "tools/list"}).to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(kill_resp.status().as_u16(), 503);

        // Disengaging Kill Switch resumes traffic immediately
        safety.set_kill_switch(false);
        let resume_resp = client
            .post(&base_mcp)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .header("Mcp-Method", "server/discover")
            .body(
                json!({
                    "jsonrpc": "2.0",
                    "id": 6,
                    "method": "server/discover",
                    "params": {
                        "_meta": {
                            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                            "io.modelcontextprotocol/clientCapabilities": {}
                        }
                    }
                })
                .to_string(),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(resume_resp.status().as_u16(), 200);

        cancel.cancel();
        let _ = handle.await;
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn oauth_cimd_and_one_time_pairing_code_flow() {
        let dir = env::temp_dir().join(format!("aura-cimd-e2e-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let auth_store = Arc::new(AuthStore::load_from(dir.join("tokens.json")));
        let cimd_cache = Arc::new(cimd::CimdCache::new());
        let cimd_url = "https://claude.ai/oauth/client.json";
        let redirect_uri = "https://claude.ai/api/mcp/auth_callback";
        cimd_cache
            .insert(
                cimd_url.to_string(),
                cimd::CimdMetadata {
                    client_id: cimd_url.to_string(),
                    client_name: "Claude Web".to_string(),
                    redirect_uris: vec![redirect_uri.to_string()],
                    token_endpoint_auth_method: "none".to_string(),
                },
                Duration::from_secs(300),
            )
            .await;

        let mcp_path = "/cimd-mcp";
        let stream_config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true);
        let mcp_service: StreamableHttpService<AuraMcpServer, LocalSessionManager> =
            StreamableHttpService::new(
                || Ok(AuraMcpServer::new(None, json!({}), None)),
                Default::default(),
                stream_config,
            );
        let web_state = Arc::new(WebState {
            auth: auth_store.clone(),
            mode: "cloudflare-named".into(),
            resource_url: Arc::new(std::sync::RwLock::new(
                "https://mcp.example.com/cimd-mcp".into(),
            )),
            admin_secret_marker: Some("test:strong-admin-pw".into()),
            oauth_client_id: None,
            oauth_client_secret_marker: None,
            safety: Arc::new(SafetyControl::new(SecurityProfile::Standard)),
            cimd_cache,
            cimd_allowed_hosts: Vec::new(),
        });
        let router = build_mcp_router(
            mcp_path,
            mcp_service,
            web_state,
            crate::http_logger::HttpLoggerState::default(),
            vec![],
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(server_cancel.cancelled_owned())
                .await;
        });

        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let base = format!("http://{addr}");

        // 1. SSRF CIMD URL (loopback) is rejected with 400
        let ssrf_resp = client
            .get(format!(
                "{base}{mcp_path}/oauth/authorize?client_id=https%3A%2F%2F127.0.0.1%2Fclient.json&redirect_uri=https%3A%2F%2Fclaude.ai%2Fapi%2Fmcp%2Fauth_callback&code_challenge=abc&code_challenge_method=S256&response_type=code"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(ssrf_resp.status().as_u16(), 400);

        // 2. Valid CIMD client_id renders consent page with CIMD Host & Redirect URI
        let verifier = "cimd-verifier-0123456789abcdef0123456789abcdef";
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let get_resp = client
            .get(format!(
                "{base}{mcp_path}/oauth/authorize?client_id={}&redirect_uri={}&code_challenge={}&code_challenge_method=S256&response_type=code&state=s1",
                url::form_urlencoded::byte_serialize(cimd_url.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(redirect_uri.as_bytes()).collect::<String>(),
                challenge
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(get_resp.status().as_u16(), 200);
        let html = get_resp.text().await.unwrap();
        assert!(html.contains("Claude Web"));
        assert!(html.contains("CIMD Host"));
        assert!(html.contains("claude.ai"));
        assert!(html.contains(redirect_uri));

        // 3. One-time pairing code authorizes once and is immediately consumed (replay fails 401)
        let (pairing_code, _) = auth_store.create_pairing_code().await;
        let form_body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("client_id", cimd_url)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("response_type", "code")
            .append_pair("state", "s1")
            .append_pair("password", &pairing_code)
            .finish();

        let post_resp = client
            .post(format!("{base}{mcp_path}/oauth/authorize"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form_body.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(post_resp.status().as_u16(), 303);
        let location = post_resp
            .headers()
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let parsed_loc = Url::parse(&location).unwrap();
        let auth_code = parsed_loc
            .query_pairs()
            .find(|(k, _)| k == "code")
            .map(|(_, v)| v.into_owned())
            .expect("authorization code in redirect");

        // Replaying the exact same pairing code must fail with 401
        let replay_resp = client
            .post(format!("{base}{mcp_path}/oauth/authorize"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form_body)
            .send()
            .await
            .unwrap();
        assert_eq!(replay_resp.status().as_u16(), 401);

        // 4. Token exchange succeeds for CIMD public client (no client_secret)
        let token_body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", &auth_code)
            .append_pair("client_id", cimd_url)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("code_verifier", verifier)
            .finish();
        let token_resp = client
            .post(format!("{base}{mcp_path}/oauth/token"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(token_body)
            .send()
            .await
            .unwrap();
        assert_eq!(token_resp.status().as_u16(), 200);
        let token_json: Value = serde_json::from_slice(&token_resp.bytes().await.unwrap()).unwrap();
        assert!(token_json["access_token"].as_str().is_some());

        cancel.cancel();
        let _ = handle.await;
        let _ = fs::remove_dir_all(&dir);
    }
}

#[derive(Default)]
pub struct RecentLogs {
    mcp: VecDeque<serde_json::Value>,
    tunnel: VecDeque<serde_json::Value>,
    runtime: VecDeque<serde_json::Value>,
    http: VecDeque<serde_json::Value>,
}

impl RecentLogs {
    fn load() -> Self {
        let path = crate::config::config_path().with_file_name("aura-logs.json");
        let value = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .unwrap_or_default();
        let tail = |key: &str, limit: usize| -> VecDeque<serde_json::Value> {
            let values = value
                .get(key)
                .and_then(serde_json::Value::as_array)
                .cloned()
                .unwrap_or_default();
            values
                .into_iter()
                .rev()
                .take(limit)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect()
        };
        Self {
            mcp: tail("mcpLogs", 500),
            tunnel: tail("tunnelLogs", 1000),
            runtime: tail("appRuntimeLogs", 1000),
            http: tail("httpLogs", 500),
        }
    }

    fn save(&self) {
        let path = crate::config::config_path().with_file_name("aura-logs.json");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let value = serde_json::json!({
            "mcpLogs": self.mcp,
            "tunnelLogs": self.tunnel,
            "appRuntimeLogs": self.runtime,
            "httpLogs": self.http,
        });
        let _ = std::fs::write(path, serde_json::to_vec_pretty(&value).unwrap_or_default());
    }
}

fn recent_logs_store() -> &'static std::sync::Mutex<RecentLogs> {
    static STORE: std::sync::OnceLock<std::sync::Mutex<RecentLogs>> = std::sync::OnceLock::new();
    STORE.get_or_init(|| std::sync::Mutex::new(RecentLogs::load()))
}

fn with_recent_logs<T>(f: impl FnOnce(&mut RecentLogs) -> T) -> T {
    let mut logs = recent_logs_store()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut logs)
}

fn push_recent_log(kind: &str, entry: &serde_json::Value) {
    with_recent_logs(|logs| {
        let (items, limit) = match kind {
            "mcp" => (&mut logs.mcp, 500),
            "http" => (&mut logs.http, 500),
            "tunnel" => (&mut logs.tunnel, 1000),
            _ => (&mut logs.runtime, 1000),
        };
        items.push_back(entry.clone());
        while items.len() > limit {
            items.pop_front();
        }
        logs.save();
    });
}

pub fn recent_logs() -> serde_json::Value {
    with_recent_logs(|logs| {
        serde_json::json!({
            "mcpLogs": logs.mcp.clone(),
            "httpLogs": logs.http.clone(),
            "tunnelLogs": logs.tunnel.clone(),
            "appRuntimeLogs": logs.runtime.clone()
        })
    })
}

pub fn clear_recent_logs() {
    with_recent_logs(|logs| *logs = RecentLogs::default());
}

pub fn emit_mcp_log(app: &tauri::AppHandle, entry: serde_json::Value) {
    push_recent_log("mcp", &entry);
    let _ = tauri::Emitter::emit(app, "mcp-log", entry);
}

pub fn emit_http_log(app: &tauri::AppHandle, entry: serde_json::Value) {
    push_recent_log("http", &entry);
    let _ = tauri::Emitter::emit(app, "http-log", entry.clone());
    let status = entry.get("status").and_then(|s| s.as_u64()).unwrap_or(200);
    let method = entry.get("method").and_then(|m| m.as_str()).unwrap_or("GET");
    let url = entry.get("url").and_then(|u| u.as_str()).unwrap_or("");
    let auth = entry.get("auth").and_then(|a| a.as_str()).unwrap_or("None");
    let path_only = url.split('?').next().unwrap_or("");
    let is_oauth = path_only.contains("/oauth/") || path_only.contains("/.well-known/");
    let is_mcp_ep = path_only == "/mcp" || path_only.ends_with("/mcp") || path_only == "/";
    let benign_probe = is_mcp_ep
        && ((status == 405 && matches!(method, "GET" | "HEAD"))
            || (status == 401 && (method == "HEAD" || auth == "None")));
    let is_err = status >= 400 && !benign_probe;
    let category = if is_oauth {
        serde_json::json!("oauth")
    } else if !is_err && is_mcp_ep {
        serde_json::json!("health")
    } else {
        serde_json::Value::Null
    };
    let formatted = serde_json::json!({
        "timestamp": entry.get("timestamp").cloned().unwrap_or(serde_json::json!(crate::runtime::now_ms())),
        "mcpMethod": serde_json::Value::Null,
        "category": category,
        "tool": serde_json::Value::Null,
        "params": serde_json::Value::Null,
        "result": if is_err { "Error" } else { "Success" },
        "output": serde_json::Value::Null,
        "error": serde_json::Value::Null,
        "duration": entry.get("duration").cloned().unwrap_or(serde_json::json!(0)),
        "http": entry
    });
    emit_mcp_log(app, formatted);
}
