use serde::Serialize;
use serde_json::Value;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DoctorCheck {
    pub id: String,
    pub title: String,
    pub status: &'static str,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    pub generated_at: u64,
    pub overall_status: &'static str,
    pub checks: Vec<DoctorCheck>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn probe_host(listen_host: &str) -> &str {
    match listen_host.trim() {
        "" | "0.0.0.0" | "::" => "127.0.0.1",
        other => other,
    }
}

pub async fn run_doctor(
    effective_cfg: &Value,
    running: bool,
    safety: &Value,
    pi_summary: &Value,
) -> DoctorReport {
    let mut checks = Vec::new();

    // 1. Local MCP listener & /.well-known/oauth-protected-resource probe
    let listen_host = effective_cfg
        .get("listenHost")
        .and_then(Value::as_str)
        .unwrap_or("127.0.0.1");
    let listen_port = effective_cfg
        .get("listenPort")
        .and_then(Value::as_u64)
        .unwrap_or(3000);
    let tunnel_mode = effective_cfg
        .get("tunnelMode")
        .and_then(Value::as_str)
        .unwrap_or("cloudflare-named");
    let mcp_url = effective_cfg
        .get("mcpUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    if !running {
        checks.push(DoctorCheck {
            id: "listener".into(),
            title: "Local MCP Server".into(),
            status: "warn",
            detail: format!("Bridge is stopped (configured {listen_host}:{listen_port})."),
            hint: Some("Click Connect in the top bar to start Aura.".into()),
        });
    } else {
        let url = format!(
            "http://{}:{listen_port}/.well-known/oauth-protected-resource",
            probe_host(listen_host)
        );
        let started = Instant::now();
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(2))
            .build();
        match client {
            Ok(client) => match client.get(&url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let latency = started.elapsed().as_millis();
                    let body = resp
                        .bytes()
                        .await
                        .ok()
                        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
                    let resource = body
                        .as_ref()
                        .and_then(|v| v.get("resource"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let mismatch = tunnel_mode != "openai"
                        && !mcp_url.is_empty()
                        && !resource.is_empty()
                        && !resource.starts_with(mcp_url.trim_end_matches('/'));
                    if mismatch {
                        checks.push(DoctorCheck {
                            id: "listener".into(),
                            title: "Local MCP Server & RFC 9728 Metadata".into(),
                            status: "warn",
                            detail: format!(
                                "Listening on {listen_host}:{listen_port} ({latency} ms), but advertised resource ({resource}) differs from configured URL ({mcp_url})."
                            ),
                            hint: Some("Restart tunnel or save config to align OAuth resource metadata.".into()),
                        });
                    } else {
                        checks.push(DoctorCheck {
                            id: "listener".into(),
                            title: "Local MCP Server & RFC 9728 Metadata".into(),
                            status: "ok",
                            detail: format!(
                                "Listening on {listen_host}:{listen_port} ({latency} ms · HTTP 200 OK)."
                            ),
                            hint: None,
                        });
                    }
                }
                Ok(resp) => {
                    checks.push(DoctorCheck {
                        id: "listener".into(),
                        title: "Local MCP Server".into(),
                        status: "error",
                        detail: format!("Local probe returned HTTP {}.", resp.status().as_u16()),
                        hint: Some("Check App Runtime logs for port conflict or startup errors.".into()),
                    });
                }
                Err(error) => {
                    checks.push(DoctorCheck {
                        id: "listener".into(),
                        title: "Local MCP Server".into(),
                        status: "error",
                        detail: format!("Failed to reach {url}: {error}"),
                        hint: Some("Verify no firewall blocks loopback or reconnect the bridge.".into()),
                    });
                }
            },
            Err(error) => {
                checks.push(DoctorCheck {
                    id: "listener".into(),
                    title: "Local MCP Server".into(),
                    status: "warn",
                    detail: format!("Could not initialize HTTP probe client: {error}"),
                    hint: None,
                });
            }
        }
    }

    // 2. Safety profile & Kill Switch
    let kill_switch = safety
        .get("killSwitch")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let profile = safety
        .get("securityProfile")
        .and_then(Value::as_str)
        .unwrap_or("standard");
    let shell_policy = effective_cfg
        .get("shellPolicy")
        .and_then(Value::as_str)
        .unwrap_or("unrestricted");
    if kill_switch {
        checks.push(DoctorCheck {
            id: "safety".into(),
            title: "Safety Profile & Kill Switch".into(),
            status: "error",
            detail: "Emergency Kill Switch is ENGAGED — all /mcp requests return HTTP 503.".into(),
            hint: Some("Turn off Kill Switch in Connect or the System Tray to resume.".into()),
        });
    } else {
        let mode_desc = match profile {
            "power" => "Power (Lazy · all shell commands & local paths unrestricted)".to_string(),
            "readonly" => "Read-Only (writes, shell, and external sub-MCPs blocked)".to_string(),
            _ => format!("Standard (shell policy: {shell_policy})"),
        };
        checks.push(DoctorCheck {
            id: "safety".into(),
            title: "Safety Profile & Kill Switch".into(),
            status: "ok",
            detail: mode_desc,
            hint: None,
        });
    }

    // 3. Filesystem Root & Mounted Folders
    let scope = crate::security::FsScope::from_config(effective_cfg, profile == "power");
    let mut missing_folders = Vec::new();
    if !scope.primary_root.is_dir() {
        missing_folders.push(scope.primary_root.to_string_lossy().to_string());
    }
    for mount in &scope.extra_mounts {
        if !mount.path.is_dir() {
            missing_folders.push(mount.path.to_string_lossy().to_string());
        }
    }
    if missing_folders.is_empty() {
        let extra_count = scope.extra_mounts.len();
        let guard_label = if profile == "power" {
            "bypassed in Power (Lazy) mode"
        } else if scope.protect_sensitive {
            "sensitive path guard ON"
        } else {
            "sensitive path guard OFF"
        };
        checks.push(DoctorCheck {
            id: "folders".into(),
            title: "Filesystem Root & Mounted Folders".into(),
            status: "ok",
            detail: format!(
                "Primary root '{}' + {} extra folder(s) verified ({guard_label}).",
                scope.primary_root.display(),
                extra_count
            ),
            hint: None,
        });
    } else {
        checks.push(DoctorCheck {
            id: "folders".into(),
            title: "Filesystem Root & Mounted Folders".into(),
            status: "warn",
            detail: format!("Unavailable folder path(s): {}", missing_folders.join(", ")),
            hint: Some("Update or remove invalid paths in Capabilities -> Local Tool Sandbox.".into()),
        });
    }

    // 4. Public Endpoint & OAuth Readiness
    if tunnel_mode == "openai" {
        let has_id = effective_cfg
            .get("tunnelId")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        let has_key = effective_cfg
            .get("tunnelApiKey")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        checks.push(DoctorCheck {
            id: "oauth".into(),
            title: "OpenAI Secure Tunnel".into(),
            status: if has_id && has_key { "ok" } else { "warn" },
            detail: if has_id && has_key {
                "Tunnel ID and API Key configured (OAuth not required).".into()
            } else {
                "Tunnel ID or API Key is missing.".into()
            },
            hint: if has_id && has_key {
                None
            } else {
                Some("Configure Tunnel ID and API Key in the Tunnel tab.".into())
            },
        });
    } else {
        let has_admin = effective_cfg
            .get("adminSecret")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty() && s.trim() != "keyring");
        let parsed_url = url::Url::parse(mcp_url).ok();
        let non_443 = parsed_url
            .as_ref()
            .and_then(|u| u.port())
            .is_some_and(|p| p != 443);
        if !has_admin {
            checks.push(DoctorCheck {
                id: "oauth".into(),
                title: "OAuth 2.1 & Public URL".into(),
                status: "warn",
                detail: "Admin Password is not set (one-time pairing codes still work).".into(),
                hint: Some("Set an Admin Password or generate a 2-minute pairing code in Connect.".into()),
            });
        } else if non_443 {
            checks.push(DoctorCheck {
                id: "oauth".into(),
                title: "OAuth 2.1 & Public URL".into(),
                status: "warn",
                detail: format!("Public URL uses a non-443 port ({mcp_url})."),
                hint: Some("Claude Web may reject custom ports; prefer port 443 for maximum host compatibility.".into()),
            });
        } else {
            checks.push(DoctorCheck {
                id: "oauth".into(),
                title: "OAuth 2.1 & Public URL".into(),
                status: "ok",
                detail: format!("Mode '{tunnel_mode}' ready (CIMD + DCR + PKCE + Admin Password configured)."),
                hint: None,
            });
        }
    }

    // 5. Tunnel binary / Cloudflare config
    if matches!(tunnel_mode, "cloudflare-named" | "cloudflare-quick" | "tailscale-funnel") {
        let env_path = effective_cfg
            .get("environmentPath")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let configured_bin = effective_cfg
            .get("binaryPath")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let bin_ok = configured_bin
            .map(|p| crate::platform::is_executable_file(&crate::platform::expand_home(p)))
            .unwrap_or_else(|| {
                crate::platform::default_tunnel_binary_paths(tunnel_mode, env_path)
                    .into_iter()
                    .any(|p| crate::platform::is_executable_file(&p))
            });
        let cf_cfg_missing = tunnel_mode == "cloudflare-named"
            && effective_cfg
                .get("cfConfigPath")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|p| !crate::platform::expand_home(p).is_file())
                .unwrap_or(true);

        if !bin_ok {
            checks.push(DoctorCheck {
                id: "tunnel".into(),
                title: "Tunnel Binary".into(),
                status: "error",
                detail: format!("Tunnel binary for '{tunnel_mode}' was not found."),
                hint: Some("Install cloudflared / tailscale or set Binary Path in the Tunnel tab.".into()),
            });
        } else if cf_cfg_missing {
            checks.push(DoctorCheck {
                id: "tunnel".into(),
                title: "Cloudflare Config".into(),
                status: "warn",
                detail: "Cloudflare Named Tunnel config.yml path is empty or unreadable.".into(),
                hint: Some("Select or create ~/.cloudflared/config.yml in the Tunnel tab.".into()),
            });
        } else {
            checks.push(DoctorCheck {
                id: "tunnel".into(),
                title: "Tunnel Binary & Config".into(),
                status: "ok",
                detail: format!("Tunnel binary for '{tunnel_mode}' detected and ready."),
                hint: None,
            });
        }
    }

    // 6. Pi Capabilities Engine (when enabled)
    let pi_enabled = effective_cfg
        .get("piEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if pi_enabled {
        let active = pi_summary
            .get("active")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let version = pi_summary
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let tool_count = pi_summary
            .get("toolCount")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if active {
            checks.push(DoctorCheck {
                id: "pi".into(),
                title: "Pi Codemode Engine".into(),
                status: "ok",
                detail: format!("Pi {version} active ({tool_count} tools discovered)."),
                hint: None,
            });
        } else {
            checks.push(DoctorCheck {
                id: "pi".into(),
                title: "Pi Codemode Engine".into(),
                status: if running { "warn" } else { "ok" },
                detail: if running {
                    "Pi is enabled but worker is inactive.".into()
                } else {
                    "Pi is enabled and will start on Connect.".into()
                },
                hint: if running {
                    Some("Click Reload in Capabilities or verify Node.js >= 22.19.".into())
                } else {
                    None
                },
            });
        }
    }

    // 7. Silent Edit Checkpoints
    let cp_count = crate::checkpoint::list_checkpoints().len();
    checks.push(DoctorCheck {
        id: "checkpoints".into(),
        title: "Automatic Edit Checkpoints".into(),
        status: "ok",
        detail: format!("{cp_count} recoverable file snapshot(s) stored locally."),
        hint: None,
    });

    let overall_status = if checks.iter().any(|c| c.status == "error") {
        "error"
    } else if checks.iter().any(|c| c.status == "warn") {
        "warn"
    } else {
        "ok"
    };

    DoctorReport {
        generated_at: now_ms(),
        overall_status,
        checks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn doctor_reports_kill_switch_and_missing_folder() {
        let cfg = json!({
            "tunnelMode": "custom",
            "listenHost": "127.0.0.1",
            "listenPort": 3999,
            "mcpUrl": "https://example.com",
            "adminSecret": "secret",
            "fsRoot": "/path/that/definitely/does/not/exist/aura-doctor",
            "mountedFolders": [],
            "protectSensitivePaths": false,
            "shellPolicy": "unrestricted",
            "piEnabled": false
        });
        let safety = json!({"killSwitch": true, "securityProfile": "standard"});
        let report = run_doctor(&cfg, false, &safety, &json!({})).await;
        assert_eq!(report.overall_status, "error");
        assert!(report
            .checks
            .iter()
            .any(|c| c.id == "safety" && c.status == "error"));
        assert!(report
            .checks
            .iter()
            .any(|c| c.id == "folders" && c.status == "warn"));
    }
}
