use axum::{
    body::Body,
    extract::{Request, State},
    middleware::Next,
    response::Response,
};
use serde_json::{json, Map, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};
use tauri::AppHandle;
use uuid::Uuid;

#[derive(Clone, Default)]
pub struct HttpLoggerState {
    pub app: Option<AppHandle>,
    pub debug_mode: Arc<AtomicBool>,
}

#[derive(Clone)]
struct HttpRequestContext {
    method: String,
    url: String,
    ip: String,
    auth: String,
    request_id: String,
    user_agent: String,
    query: Option<String>,
    headers: Option<Value>,
}

impl HttpRequestContext {
    fn to_json(&self) -> Value {
        json!({
            "method": self.method,
            "url": self.url,
            "ip": self.ip,
            "auth": self.auth,
            "requestId": self.request_id,
            "userAgent": self.user_agent,
            "query": self.query,
            "headers": self.headers,
        })
    }
}

#[derive(Default)]
struct McpLogCollectorInner {
    pending: Vec<Value>,
    request_context: Option<Value>,
    completed_http: Option<Value>,
}

#[derive(Clone, Default)]
pub struct McpLogCollector(Arc<Mutex<McpLogCollectorInner>>);

impl McpLogCollector {
    fn with_context(context: Value) -> Self {
        Self(Arc::new(Mutex::new(McpLogCollectorInner {
            pending: Vec::new(),
            request_context: Some(context),
            completed_http: None,
        })))
    }

    fn push(&self, entry: Value) -> bool {
        let Ok(mut inner) = self.0.lock() else {
            return false;
        };
        if inner.completed_http.is_some() {
            return false;
        }
        inner.pending.push(entry);
        true
    }

    fn complete(&self, http_entry: Value) -> Vec<Value> {
        let Ok(mut inner) = self.0.lock() else {
            return Vec::new();
        };
        inner.completed_http = Some(http_entry);
        std::mem::take(&mut inner.pending)
    }

    fn http_context(&self) -> Option<Value> {
        self.0.lock().ok().and_then(|inner| {
            inner
                .completed_http
                .clone()
                .or_else(|| inner.request_context.clone())
        })
    }

    #[cfg(test)]
    fn drain(&self) -> Vec<Value> {
        self.0
            .lock()
            .map(|mut inner| std::mem::take(&mut inner.pending))
            .unwrap_or_default()
    }
}

tokio::task_local! {
    static HTTP_REQUEST_CONTEXT: HttpRequestContext;
    static MCP_LOG_COLLECTOR: McpLogCollector;
}

fn sensitive_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-api-key"
            | "api-key"
            | "x-auth-token"
            | "cf-access-jwt-assertion"
    ) || name.contains("token")
        || name.contains("secret")
        || name.contains("password")
}

fn redact_sk_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;

    while idx < bytes.len() {
        if bytes[idx..].starts_with(b"sk-") {
            let valid_boundary = idx == 0 || {
                let prev = bytes[idx - 1];
                !prev.is_ascii_alphanumeric() && prev != b'_' && prev != b'-'
            };
            if valid_boundary {
                let mut end = idx + 3;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'-' || bytes[end] == b'_')
                {
                    end += 1;
                }
                if end - (idx + 3) >= 6 {
                    out.push_str("[REDACTED]");
                    idx = end;
                    continue;
                }
            }
        }
        let ch = input[idx..].chars().next().unwrap();
        out.push(ch);
        idx += ch.len_utf8();
    }
    out
}

fn redact_kv_key(input: &str, key: &str) -> String {
    let mut result = input.to_string();
    let mut search_from = 0;

    loop {
        let lower = result.to_ascii_lowercase();
        let Some(rel_pos) = lower[search_from..].find(key) else {
            break;
        };
        let pos = search_from + rel_pos;
        let boundary_ok = pos == 0 || {
            let prev = result.as_bytes()[pos - 1];
            !prev.is_ascii_alphanumeric() && prev != b'_'
        };
        let after_key = pos + key.len();
        if !boundary_ok {
            search_from = after_key;
            continue;
        }

        let rest = &result[after_key..];
        let trimmed_ws = rest.trim_start_matches([' ', '\t']);
        if let Some(after_eq) = trimmed_ws.strip_prefix('=') {
            let val_start = result.len() - after_eq.len();
            let val_end = result[val_start..]
                .find(|c: char| matches!(c, '&' | ' ' | '\t' | '\r' | '\n' | '"' | '\''))
                .map(|offset| val_start + offset)
                .unwrap_or(result.len());
            result.replace_range(val_start..val_end, "[REDACTED]");
            search_from = val_start + "[REDACTED]".len();
            continue;
        }

        // JSON form: `"client_secret": "value"` or unquoted header `authorization: value`
        let after_quote = rest.strip_prefix('"').unwrap_or(rest).trim_start_matches([' ', '\t']);
        if let Some(after_colon) = after_quote.strip_prefix(':') {
            let after_colon_ws = after_colon.trim_start_matches([' ', '\t']);
            if let Some(after_open_quote) = after_colon_ws.strip_prefix('"') {
                let val_start = result.len() - after_open_quote.len();
                if let Some(rel_end) = result[val_start..].find('"') {
                    let val_end = val_start + rel_end;
                    result.replace_range(val_start..val_end, "[REDACTED]");
                    search_from = val_start + "[REDACTED]".len();
                    continue;
                }
            } else {
                let val_start = result.len() - after_colon_ws.len();
                let val_end = result[val_start..]
                    .find(|c: char| matches!(c, '\r' | '\n'))
                    .map(|offset| val_start + offset)
                    .unwrap_or(result.len());
                if val_end > val_start {
                    result.replace_range(val_start..val_end, "[REDACTED]");
                    search_from = val_start + "[REDACTED]".len();
                    continue;
                }
            }
        }

        search_from = after_key;
    }

    result
}

fn is_mcp_boundary(rest: &str) -> bool {
    rest.is_empty()
        || matches!(
            rest.as_bytes()[0],
            b'/' | b'?' | b'#' | b'&' | b' ' | b'"' | b'\'' | b'\r' | b'\n' | b')'
        )
}

pub fn strip_mcp_secret_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'/' {
            let hex_start = idx + 1;
            let mut hex_end = hex_start;
            while hex_end < bytes.len() && bytes[hex_end].is_ascii_hexdigit() {
                hex_end += 1;
            }
            let hex_len = hex_end - hex_start;
            if (8..=64).contains(&hex_len) && input[hex_end..].starts_with("/mcp") {
                let after_mcp = &input[hex_end + 4..];
                if is_mcp_boundary(after_mcp) {
                    idx = hex_end;
                    continue;
                }
            }
        }
        if bytes[idx] == b'%'
            && idx + 3 <= bytes.len()
            && bytes[idx + 1] == b'2'
            && matches!(bytes[idx + 2], b'f' | b'F')
        {
            let hex_start = idx + 3;
            let mut hex_end = hex_start;
            while hex_end < bytes.len() && bytes[hex_end].is_ascii_hexdigit() {
                hex_end += 1;
            }
            let hex_len = hex_end - hex_start;
            if (8..=64).contains(&hex_len) && hex_end + 7 <= bytes.len() {
                let tail = &input[hex_end..];
                if (tail.starts_with("%2fmcp") || tail.starts_with("%2Fmcp"))
                    && (tail.len() == 6
                        || tail[6..].starts_with('%')
                        || is_mcp_boundary(&tail[6..]))
                {
                    idx = hex_end;
                    continue;
                }
            }
        }
        let ch = input[idx..].chars().next().unwrap();
        out.push(ch);
        idx += ch.len_utf8();
    }
    out
}

pub fn redact_sensitive_text(input: &str) -> String {
    let mut redacted = strip_mcp_secret_path(&redact_sk_tokens(input));
    for key in [
        "client_secret",
        "authorization",
        "cookie",
        "set-cookie",
        "password",
        "access_token",
        "refresh_token",
    ] {
        redacted = redact_kv_key(&redacted, key);
    }
    redacted
}

fn sensitive_json_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "client_secret"
            | "clientsecret"
            | "password"
            | "adminsecret"
            | "oauthclientsecret"
            | "tunnelapikey"
            | "access_token"
            | "refresh_token"
            | "x-api-key"
            | "api-key"
            | "api_key"
            | "apikey"
    ) || lower.ends_with("_secret")
        || lower.ends_with("secret")
}

pub fn redact_sensitive_json(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut output = Map::with_capacity(map.len());
            for (k, v) in map {
                if sensitive_json_key(&k) && !v.is_null() && !v.is_boolean() {
                    output.insert(k, Value::String("[REDACTED]".into()));
                } else {
                    output.insert(k, redact_sensitive_json(v));
                }
            }
            Value::Object(output)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(redact_sensitive_json).collect()),
        Value::String(text) => Value::String(redact_sensitive_text(&text)),
        other => other,
    }
}

fn headers_for_log(headers: &axum::http::HeaderMap) -> Value {
    let mut output = Map::new();
    for name in headers.keys() {
        let values = headers
            .get_all(name)
            .iter()
            .map(|value| {
                if sensitive_header(name.as_str()) {
                    Value::String("[REDACTED]".into())
                } else {
                    Value::String(
                        value
                            .to_str()
                            .map(redact_sensitive_text)
                            .unwrap_or_else(|_| "[NON-UTF8]".into()),
                    )
                }
            })
            .collect::<Vec<_>>();
        let value = if values.len() == 1 {
            values.into_iter().next().unwrap_or(Value::Null)
        } else {
            Value::Array(values)
        };
        output.insert(name.as_str().to_string(), value);
    }
    Value::Object(output)
}

pub fn current_http_context() -> Option<Value> {
    HTTP_REQUEST_CONTEXT
        .try_with(HttpRequestContext::to_json)
        .ok()
        .or_else(|| {
            MCP_LOG_COLLECTOR
                .try_with(|collector| collector.http_context())
                .ok()
                .flatten()
        })
}

pub fn defer_mcp_log(entry: Value) -> bool {
    MCP_LOG_COLLECTOR
        .try_with(|collector| collector.push(entry))
        .unwrap_or(false)
}

pub async fn scope_mcp_log_collector<F>(collector: Option<McpLogCollector>, future: F) -> F::Output
where
    F: std::future::Future,
{
    if let Some(collector) = collector {
        MCP_LOG_COLLECTOR.scope(collector, future).await
    } else {
        future.await
    }
}

fn summarize_authorization(header_value: &str) -> String {
    let trimmed = header_value.trim();
    if let Some((scheme, token)) = trimmed.split_once(char::is_whitespace) {
        if scheme.eq_ignore_ascii_case("bearer") {
            let token = token.trim();
            if token.starts_with("sk-") || token.is_empty() {
                return "Bearer [REDACTED]".to_string();
            }
            let prefix: String = token.chars().take(8).collect();
            return format!("Bearer {prefix}...");
        }
        if scheme.eq_ignore_ascii_case("basic") {
            return "Basic [REDACTED]".to_string();
        }
    }
    "Present".to_string()
}

pub async fn log_http_request(
    State(state): State<HttpLoggerState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    let started = Instant::now();
    let method = request.method().as_str().to_string();
    let path = request.uri().path().to_string();
    let url = redact_sensitive_text(
        &request
            .uri()
            .path_and_query()
            .map(|value| value.as_str().to_string())
            .unwrap_or_else(|| path.clone()),
    );

    let ip = request
        .headers()
        .get("cf-connecting-ip")
        .or_else(|| request.headers().get("x-forwarded-for"))
        .and_then(|value| value.to_str().ok())
        .unwrap_or("127.0.0.1")
        .to_string();

    let auth = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(summarize_authorization)
        .unwrap_or_else(|| "None".to_string());

    let request_id = Uuid::new_v4().to_string();
    let user_agent = request
        .headers()
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(redact_sensitive_text)
        .unwrap_or_default();
    let query = request.uri().query().map(redact_sensitive_text);
    let debug_mode = state.debug_mode.load(Ordering::Relaxed);
    let headers = debug_mode.then(|| headers_for_log(request.headers()));
    let context = HttpRequestContext {
        method: method.clone(),
        url: url.clone(),
        ip: ip.clone(),
        auth: auth.clone(),
        request_id: request_id.clone(),
        user_agent: user_agent.clone(),
        query: query.clone(),
        headers: headers.clone(),
    };
    let mcp_logs = McpLogCollector::with_context(context.to_json());
    request.extensions_mut().insert(mcp_logs.clone());

    let response = HTTP_REQUEST_CONTEXT.scope(context, next.run(request)).await;
    let status = response.status().as_u16();
    let duration = started.elapsed().as_millis() as u64;
    let response_headers = debug_mode.then(|| headers_for_log(response.headers()));

    let http_entry = json!({
        "timestamp": crate::runtime::now_ms(),
        "method": method,
        "url": url,
        "ip": ip,
        "auth": auth,
        "requestId": request_id,
        "status": status,
        "duration": duration,
        "userAgent": user_agent,
        "query": query,
        "headers": headers,
        "responseHeaders": response_headers,
    });
    let pending_mcp = mcp_logs.complete(http_entry.clone());

    if let Some(app) = state.app {
        if pending_mcp.is_empty() {
            let is_key_auth = url.contains("/oauth/authorize")
                || url.contains("/oauth/token")
                || url.contains("/oauth/register");
            let is_mcp_endpoint = path.ends_with("/mcp") || path == "/";
            if debug_mode || status >= 400 || is_key_auth || is_mcp_endpoint {
                crate::runtime::emit_http_log(&app, http_entry);
            }
        } else {
            for mut entry in pending_mcp {
                if let Some(object) = entry.as_object_mut() {
                    object.insert("http".into(), http_entry.clone());
                }
                crate::runtime::emit_mcp_log(&app, entry);
            }
        }
    }

    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, HeaderValue};

    #[test]
    fn debug_headers_keep_structure_and_redact_secrets() {
        let mut headers = HeaderMap::new();
        headers.insert("content-type", HeaderValue::from_static("application/json"));
        headers.insert(
            "authorization",
            HeaderValue::from_static("Bearer secret-token"),
        );
        headers.insert("x-api-key", HeaderValue::from_static("top-secret"));
        let logged = headers_for_log(&headers);
        assert_eq!(logged["content-type"], "application/json");
        assert_eq!(logged["authorization"], "[REDACTED]");
        assert_eq!(logged["x-api-key"], "[REDACTED]");
    }

    #[tokio::test]
    async fn request_context_is_available_inside_scope() {
        let context = HttpRequestContext {
            method: "POST".into(),
            url: "/mcp".into(),
            ip: "127.0.0.1".into(),
            auth: "Bearer abcdefgh...".into(),
            request_id: "req-1".into(),
            user_agent: "test-agent".into(),
            query: None,
            headers: Some(json!({"content-type":"application/json"})),
        };
        HTTP_REQUEST_CONTEXT
            .scope(context, async {
                let value = current_http_context().expect("request context");
                assert_eq!(value["method"], "POST");
                assert_eq!(value["headers"]["content-type"], "application/json");
            })
            .await;
    }
    #[tokio::test]
    async fn mcp_log_is_deferred_inside_collector_scope() {
        let collector = McpLogCollector::default();
        scope_mcp_log_collector(Some(collector.clone()), async {
            assert!(defer_mcp_log(json!({"tool":"bash"})));
        })
        .await;
        assert_eq!(collector.drain().len(), 1);
    }

    #[tokio::test]
    async fn completed_http_collector_emits_directly_with_http_context() {
        let collector = McpLogCollector::with_context(json!({
            "method": "POST",
            "url": "/mcp"
        }));
        let pending = collector.complete(json!({
            "method": "POST",
            "url": "/mcp",
            "status": 200,
            "requestId": "req-sse-1"
        }));
        assert!(pending.is_empty());

        scope_mcp_log_collector(Some(collector), async {
            let ctx = current_http_context().expect("fallback http context from collector");
            assert_eq!(ctx["status"], 200);
            assert_eq!(ctx["requestId"], "req-sse-1");
            assert!(!defer_mcp_log(json!({"tool":"read_file"})));
        })
        .await;
    }

    #[test]
    fn redacts_sk_tokens_authorization_cookies_and_client_secret() {
        let text = "key=sk-proj-1234567890abcdef&client_secret=super-secret&note=disk-usage";
        let redacted = redact_sensitive_text(text);
        assert!(!redacted.contains("sk-proj-1234567890abcdef"));
        assert!(!redacted.contains("super-secret"));
        assert!(redacted.contains("disk-usage"));

        let payload = redact_sensitive_json(json!({
            "authorization": "Bearer secret-jwt",
            "cookie": "session=abc123",
            "client_secret": "cs-xyz",
            "nested": { "apiKey": "sk-1234567890abcdef" },
            "path": "/tmp/file.txt"
        }));
        assert_eq!(payload["authorization"], "[REDACTED]");
        assert_eq!(payload["cookie"], "[REDACTED]");
        assert_eq!(payload["client_secret"], "[REDACTED]");
        assert_eq!(payload["nested"]["apiKey"], "[REDACTED]");
        assert_eq!(payload["path"], "/tmp/file.txt");

        assert_eq!(summarize_authorization("bearer abcdefghijklmnop"), "Bearer abcdefgh...");
        assert_eq!(summarize_authorization("Bearer sk-1234567890abcdef"), "Bearer [REDACTED]");
        assert_eq!(summarize_authorization("Basic dXNlcjpwYXNz"), "Basic [REDACTED]");

        assert_eq!(redact_sensitive_text("/a1b2c3d4/mcp"), "/mcp");
        assert_eq!(
            redact_sensitive_text("/.well-known/oauth-protected-resource/a1b2c3d4/mcp"),
            "/.well-known/oauth-protected-resource/mcp"
        );
        assert_eq!(
            redact_sensitive_text("/a1b2c3d4/mcp/oauth/token"),
            "/mcp/oauth/token"
        );
        assert_eq!(
            redact_sensitive_text("Starting Aura MCP on 127.0.0.1:53453/a1b2c3d4/mcp"),
            "Starting Aura MCP on 127.0.0.1:53453/mcp"
        );
    }
}
