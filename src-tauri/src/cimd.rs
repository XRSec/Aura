use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, RwLock};
use url::Url;
use uuid::Uuid;

const MAX_CIMD_URL_BYTES: usize = 512;
const MAX_CIMD_BODY_BYTES: usize = 64 * 1024;
const CIMD_TIMEOUT_SECS: u64 = 5;
const MIN_CACHE_TTL_SECS: u64 = 60;
const MAX_CACHE_TTL_SECS: u64 = 24 * 60 * 60;
const DEFAULT_CACHE_TTL_SECS: u64 = 15 * 60;
pub const PAIRING_CODE_TTL_MS: u64 = 2 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CimdMetadata {
    pub client_id: String,
    pub client_name: String,
    pub redirect_uris: Vec<String>,
    pub token_endpoint_auth_method: String,
}

#[derive(Clone)]
struct CachedCimd {
    metadata: CimdMetadata,
    expires_at: Instant,
}

#[derive(Default)]
pub struct CimdCache {
    entries: RwLock<HashMap<String, CachedCimd>>,
    inflight: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl CimdCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn get_cached(&self, url: &str) -> Option<CimdMetadata> {
        let now = Instant::now();
        let guard = self.entries.read().await;
        guard
            .get(url)
            .filter(|entry| entry.expires_at > now)
            .map(|entry| entry.metadata.clone())
    }

    pub async fn insert(&self, url: String, metadata: CimdMetadata, ttl: Duration) {
        let clamped = clamp_cache_ttl(ttl);
        let mut guard = self.entries.write().await;
        let now = Instant::now();
        guard.retain(|_, entry| entry.expires_at > now);
        guard.insert(
            url,
            CachedCimd {
                metadata,
                expires_at: now + clamped,
            },
        );
    }

    async fn lock_for(&self, url: &str) -> Arc<Mutex<()>> {
        let mut map = self.inflight.lock().await;
        map.entry(url.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }
}

pub fn is_cimd_client_id(client_id: &str) -> bool {
    client_id.trim().starts_with("https://")
}

/// Validates a CIMD `client_id` URL according to SEP-991 and strict SSRF hygiene.
pub fn validate_cimd_url(raw: &str, allowed_hosts: &[String]) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_CIMD_URL_BYTES {
        return Err("CIMD client_id URL exceeds 512 bytes or is empty.".into());
    }
    if trimmed.contains('#') {
        return Err("CIMD client_id URL must not contain a fragment.".into());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "CIMD client_id is not a valid URL.".to_string())?;
    if parsed.scheme() != "https" {
        return Err("CIMD client_id URL must use https.".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("CIMD client_id URL must not contain userinfo.".into());
    }
    let host = parsed
        .host_str()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "CIMD client_id URL must contain a valid host.".to_string())?;
    if host.parse::<IpAddr>().is_ok()
        || (host.starts_with('[') && host.ends_with(']'))
        || host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
    {
        return Err("CIMD client_id URL must use a public DNS hostname, not an IP or localhost.".into());
    }
    let path = parsed.path();
    if path.is_empty() || path == "/" {
        return Err("CIMD client_id URL must contain a non-root path.".into());
    }
    if trimmed
        .split('?')
        .next()
        .unwrap_or(trimmed)
        .split('/')
        .any(|seg| seg == "." || seg == "..")
    {
        return Err("CIMD client_id URL must not contain dot path segments.".into());
    }
    if !allowed_hosts.is_empty() {
        let host_lower = host.to_ascii_lowercase();
        let permitted = allowed_hosts.iter().any(|entry| {
            let pattern = entry.trim().to_ascii_lowercase();
            if pattern.is_empty() {
                return false;
            }
            if let Some(suffix) = pattern.strip_prefix("*.") {
                host_lower == suffix || host_lower.ends_with(&format!(".{suffix}"))
            } else {
                host_lower == pattern
            }
        });
        if !permitted {
            return Err(format!(
                "CIMD host '{host}' is not permitted by cimdAllowedHosts."
            ));
        }
    }
    Ok(parsed)
}

/// Returns `true` only if `ip` is globally routable (blocks loopback, private,
/// link-local / cloud metadata, CGNAT, ULA, unspecified, multicast, broadcast,
/// and IPv4-mapped IPv6 equivalents).
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_ipv4(v4),
        IpAddr::V6(v6) => is_public_ipv6(v6),
    }
}

fn is_public_ipv4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    let is_cgnat = o[0] == 100 && (o[1] & 0b1100_0000) == 64; // 100.64.0.0/10
    let is_benchmark = o[0] == 198 && (o[1] == 18 || o[1] == 19); // 198.18.0.0/15
    let is_doc = (o[0] == 192 && o[1] == 0 && o[2] == 2)
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113);
    let is_reserved = o[0] >= 240 || o[0] == 0;
    !(v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_multicast()
        || v4.is_unspecified()
        || is_cgnat
        || is_benchmark
        || is_doc
        || is_reserved)
}

fn is_public_ipv6(v6: Ipv6Addr) -> bool {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_public_ipv4(mapped);
    }
    let segs = v6.segments();
    let is_ula = (segs[0] & 0xfe00) == 0xfc00; // fc00::/7
    let is_link_local = (segs[0] & 0xffc0) == 0xfe80; // fe80::/10
    let is_doc = segs[0] == 0x2001 && segs[1] == 0x0db8; // 2001:db8::/32
    !(v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || is_ula
        || is_link_local
        || is_doc)
}

pub fn clamp_cache_ttl(ttl: Duration) -> Duration {
    Duration::from_secs(ttl.as_secs().clamp(MIN_CACHE_TTL_SECS, MAX_CACHE_TTL_SECS))
}

pub fn parse_cache_control_max_age(header_value: Option<&str>) -> Duration {
    let Some(raw) = header_value else {
        return Duration::from_secs(DEFAULT_CACHE_TTL_SECS);
    };
    for part in raw.split(',') {
        let trimmed = part.trim().to_ascii_lowercase();
        if trimmed == "no-store" || trimmed == "no-cache" {
            return Duration::from_secs(MIN_CACHE_TTL_SECS);
        }
        if let Some(secs) = trimmed.strip_prefix("max-age=") {
            if let Ok(parsed) = secs.trim_matches('"').parse::<u64>() {
                return clamp_cache_ttl(Duration::from_secs(parsed));
            }
        }
    }
    Duration::from_secs(DEFAULT_CACHE_TTL_SECS)
}

/// Validates parsed CIMD JSON against SEP-991 semantic rules.
pub fn parse_and_validate_cimd_document(
    expected_client_id: &str,
    body: &[u8],
    redirect_uri_validator: impl Fn(&str) -> bool,
) -> Result<CimdMetadata, String> {
    if body.len() > MAX_CIMD_BODY_BYTES {
        return Err("CIMD metadata document exceeds 64 KiB limit.".into());
    }
    let doc: Value = serde_json::from_slice(body)
        .map_err(|_| "CIMD metadata response is not valid JSON.".to_string())?;
    let Some(obj) = doc.as_object() else {
        return Err("CIMD metadata document must be a JSON object.".into());
    };
    if obj.contains_key("client_secret") {
        return Err("CIMD metadata document must not contain client_secret.".into());
    }
    let doc_client_id = obj
        .get("client_id")
        .and_then(Value::as_str)
        .ok_or_else(|| "CIMD metadata document is missing client_id.".to_string())?;
    if doc_client_id != expected_client_id {
        return Err("CIMD metadata client_id does not exactly match its URL.".into());
    }
    let auth_method = match obj.get("token_endpoint_auth_method") {
        None | Some(Value::Null) => "none",
        Some(Value::String(m)) if m == "none" => "none",
        _ => {
            return Err(
                "CIMD clients must use token_endpoint_auth_method \"none\".".into(),
            )
        }
    };
    let redirect_uris = obj
        .get("redirect_uris")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if redirect_uris.is_empty() || !redirect_uris.iter().all(|u| redirect_uri_validator(u)) {
        return Err("CIMD metadata document contains missing or invalid redirect_uris.".into());
    }
    let client_name = obj
        .get("client_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            Url::parse(expected_client_id)
                .ok()
                .and_then(|u| u.host_str().map(ToOwned::to_owned))
                .unwrap_or_else(|| "CIMD Client".to_string())
        });
    Ok(CimdMetadata {
        client_id: expected_client_id.to_string(),
        client_name,
        redirect_uris,
        token_endpoint_auth_method: auth_method.to_string(),
    })
}

/// Fetches and validates a CIMD document with single-flight deduplication,
/// pre-connect DNS SSRF filtering, zero redirects, 5s timeout, and 64 KiB cap.
pub async fn resolve_cimd_metadata(
    cache: &CimdCache,
    client_id: &str,
    allowed_hosts: &[String],
    redirect_uri_validator: impl Fn(&str) -> bool,
) -> Result<CimdMetadata, String> {
    let parsed_url = validate_cimd_url(client_id, allowed_hosts)?;
    let canonical = parsed_url.as_str();
    if let Some(hit) = cache.get_cached(canonical).await {
        return Ok(hit);
    }

    let flight_lock = cache.lock_for(canonical).await;
    let _guard = flight_lock.lock().await;
    if let Some(hit) = cache.get_cached(canonical).await {
        return Ok(hit);
    }

    let host = parsed_url
        .host_str()
        .ok_or_else(|| "CIMD URL missing host.".to_string())?;
    let port = parsed_url.port_or_known_default().unwrap_or(443);

    let resolved: Vec<SocketAddr> = tokio::time::timeout(
        Duration::from_secs(CIMD_TIMEOUT_SECS),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .map_err(|_| "CIMD DNS lookup timed out.".to_string())?
    .map_err(|e| format!("CIMD DNS lookup failed: {e}"))?
    .collect();

    if resolved.is_empty() {
        return Err("CIMD host resolved to no IP addresses.".into());
    }
    if resolved.iter().any(|addr| !is_public_ip(addr.ip())) {
        return Err("CIMD host resolved to a non-public IP address (blocked by SSRF guard).".into());
    }

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(CIMD_TIMEOUT_SECS))
        .user_agent(concat!("Aura/", env!("CARGO_PKG_VERSION")))
        .resolve_to_addrs(host, &resolved)
        .build()
        .map_err(|e| format!("Failed to initialize CIMD HTTP client: {e}"))?;

    let mut response = client
        .get(canonical)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|e| format!("CIMD metadata fetch failed: {e}"))?;

    if !response.status().is_success() {
        return Err(format!(
            "CIMD metadata endpoint returned HTTP {}.",
            response.status().as_u16()
        ));
    }

    let ttl = parse_cache_control_max_age(
        response
            .headers()
            .get(reqwest::header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
    );

    let mut buf = Vec::with_capacity(4096);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("Failed reading CIMD metadata body: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > MAX_CIMD_BODY_BYTES {
            return Err("CIMD metadata response exceeded 64 KiB limit.".into());
        }
        buf.extend_from_slice(&chunk);
    }

    let metadata = parse_and_validate_cimd_document(client_id.trim(), &buf, redirect_uri_validator)?;
    cache
        .insert(canonical.to_string(), metadata.clone(), ttl)
        .await;
    Ok(metadata)
}

/// Generates a human-readable 2-minute one-time pairing code (`XXXX-XXXX`)
/// using an unambiguous Crockford-style alphabet (no O/0/I/1/L).
pub fn generate_one_time_pairing_code() -> String {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
    let bytes = *Uuid::new_v4().as_bytes();
    let mut chars = [0u8; 8];
    for (idx, slot) in chars.iter_mut().enumerate() {
        let mixed = bytes[idx] ^ bytes[idx + 8];
        *slot = ALPHABET[(mixed as usize) % ALPHABET.len()];
    }
    format!(
        "{}-{}",
        std::str::from_utf8(&chars[..4]).unwrap_or("AURA"),
        std::str::from_utf8(&chars[4..]).unwrap_or("CODE")
    )
}

pub fn normalize_pairing_code(raw: &str) -> String {
    raw.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_uppercase())
        .collect()
}

pub fn hash_pairing_code(raw: &str) -> String {
    let normalized = normalize_pairing_code(raw);
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_cimd_url_rules_and_rejects_ssrf_vectors() {
        assert!(validate_cimd_url("https://chatgpt.com/.well-known/oauth-client.json", &[]).is_ok());
        assert!(validate_cimd_url("http://chatgpt.com/client.json", &[]).is_err());
        assert!(validate_cimd_url("https://chatgpt.com/", &[]).is_err());
        assert!(validate_cimd_url("https://chatgpt.com", &[]).is_err());
        assert!(validate_cimd_url("https://chatgpt.com/a/../client.json", &[]).is_err());
        assert!(validate_cimd_url("https://chatgpt.com/client.json#frag", &[]).is_err());
        assert!(validate_cimd_url("https://user@chatgpt.com/client.json", &[]).is_err());
        assert!(validate_cimd_url("https://127.0.0.1/client.json", &[]).is_err());
        assert!(validate_cimd_url("https://localhost/client.json", &[]).is_err());
        assert!(validate_cimd_url("https://169.254.169.254/latest/meta-data", &[]).is_err());

        let allowed = vec!["*.openai.com".to_string(), "claude.ai".to_string()];
        assert!(validate_cimd_url("https://claude.ai/oauth/client.json", &allowed).is_ok());
        assert!(validate_cimd_url("https://mcp.openai.com/client.json", &allowed).is_ok());
        assert!(validate_cimd_url("https://evil.example/client.json", &allowed).is_err());
    }

    #[test]
    fn blocks_non_public_ipv4_and_ipv6_addresses() {
        assert!(is_public_ip("8.8.8.8".parse().unwrap()));
        assert!(is_public_ip("2606:4700:4700::1111".parse().unwrap()));

        for blocked in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.5",
            "192.168.1.10",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
        ] {
            assert!(
                !is_public_ip(blocked.parse().unwrap()),
                "expected {blocked} to be blocked"
            );
        }
    }

    #[test]
    fn parses_and_validates_cimd_document_semantics() {
        let url = "https://claude.ai/oauth/client.json";
        let valid = br#"{
            "client_id": "https://claude.ai/oauth/client.json",
            "client_name": "Claude",
            "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"],
            "token_endpoint_auth_method": "none"
        }"#;
        let parsed = parse_and_validate_cimd_document(url, valid, |u| u.starts_with("https://"))
            .expect("valid cimd doc");
        assert_eq!(parsed.client_name, "Claude");
        assert_eq!(parsed.redirect_uris.len(), 1);

        // Mismatched client_id rejected
        let mismatched = br#"{
            "client_id": "https://other.example/client.json",
            "redirect_uris": ["https://claude.ai/cb"]
        }"#;
        assert!(parse_and_validate_cimd_document(url, mismatched, |_| true).is_err());

        // client_secret forbidden
        let with_secret = br#"{
            "client_id": "https://claude.ai/oauth/client.json",
            "client_secret": "nope",
            "redirect_uris": ["https://claude.ai/cb"]
        }"#;
        assert!(parse_and_validate_cimd_document(url, with_secret, |_| true).is_err());
    }

    #[test]
    fn pairing_code_format_and_normalization_work() {
        let code = generate_one_time_pairing_code();
        assert_eq!(code.len(), 9);
        assert_eq!(&code[4..5], "-");
        assert_eq!(
            hash_pairing_code(&code),
            hash_pairing_code(&code.to_lowercase().replace('-', " "))
        );
    }
}
