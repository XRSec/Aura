mod checkpoint;
mod cimd;
mod config;
mod config_tree;
mod doctor;
mod http_logger;
mod pi;
mod platform;
mod runtime;
mod safety;
mod security;
mod skills;

use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
};
use tauri::Manager;

#[derive(Serialize)]
struct ListenAddress {
    name: String,
    address: String,
    family: &'static str,
    internal: bool,
}

#[derive(Serialize)]
struct BinaryPathOption {
    path: String,
    detected: bool,
}

#[cfg(target_os = "macos")]
fn interface_display_names() -> HashMap<String, String> {
    let output = match platform::background_std_command("/usr/sbin/networksetup")
        .arg("-listallhardwareports")
        .output()
    {
        Ok(output) if output.status.success() => output,
        _ => return HashMap::new(),
    };

    let mut names = HashMap::new();
    let mut hardware_port = None;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some(value) = line.strip_prefix("Hardware Port: ") {
            hardware_port = Some(value.trim().to_string());
        } else if let Some(device) = line.strip_prefix("Device: ") {
            if let Some(port) = hardware_port.take() {
                names.insert(device.trim().to_string(), port);
            }
        }
    }
    names
}

#[cfg(not(target_os = "macos"))]
fn interface_display_names() -> HashMap<String, String> {
    HashMap::new()
}

fn valid_hostname(hostname: &str) -> bool {
    if hostname.len() > 253 || !hostname.contains('.') {
        return false;
    }
    hostname.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn inspect_cloudflare_config(custom_path: &str) -> Value {
    let path = if custom_path.trim().is_empty() {
        platform::home_dir().join(".cloudflared").join("config.yml")
    } else {
        platform::expand_home(custom_path)
    };
    let display_path = path.to_string_lossy().to_string();
    let metadata = match fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) => {
            let missing = matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            );
            return json!({
                "path": display_path,
                "exists": !missing,
                "hostnames": [],
                "error": if custom_path.trim().is_empty() && missing { Value::Null } else { Value::String("The selected Cloudflare config cannot be read.".into()) }
            });
        }
    };
    if !metadata.is_file() {
        return json!({"path": display_path, "exists": true, "hostnames": [], "error": "Cloudflare config is not a file."});
    }
    if metadata.len() > 1024 * 1024 {
        return json!({"path": display_path, "exists": true, "hostnames": [], "error": "Cloudflare config is larger than 1 MiB."});
    }
    let source = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(_) => {
            return json!({"path": display_path, "exists": true, "hostnames": [], "error": "The selected Cloudflare config cannot be read."})
        }
    };
    let yaml: serde_yaml::Value = match serde_yaml::from_str(&source) {
        Ok(value) => value,
        Err(error) => {
            return json!({"path": display_path, "exists": true, "hostnames": [], "error": error.to_string()})
        }
    };
    let value = match serde_json::to_value(yaml) {
        Ok(value) => value,
        Err(error) => {
            return json!({"path": display_path, "exists": true, "hostnames": [], "error": error.to_string()})
        }
    };
    if value
        .get("tunnel")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .is_none()
    {
        return json!({"path": display_path, "exists": true, "hostnames": [], "error": "Cloudflare config has no tunnel id or name."});
    }
    let Some(ingress) = value.get("ingress").and_then(Value::as_array) else {
        return json!({"path": display_path, "exists": true, "hostnames": [], "error": "Cloudflare config has no valid ingress rules."});
    };
    let mut seen = HashSet::new();
    let mut hostnames = Vec::new();
    for rule in ingress {
        if rule.get("path").is_some() {
            continue;
        }
        let Some(hostname) = rule.get("hostname").and_then(Value::as_str) else {
            continue;
        };
        let hostname = hostname.trim().to_ascii_lowercase();
        if valid_hostname(&hostname) && seen.insert(hostname.clone()) {
            hostnames.push(hostname);
        }
    }
    let error = if hostnames.is_empty() {
        Some("Cloudflare config has no exact hostname ingress rule without a path.")
    } else {
        None
    };
    json!({"path": display_path, "exists": true, "hostnames": hostnames, "error": error})
}

fn discover_cloudflare_configs_impl() -> Vec<String> {
    let dot_folder = platform::home_dir().join(".cloudflared");
    let mut candidates = vec![
        dot_folder.join("config.yml"),
        dot_folder.join("config.yaml"),
    ];
    #[cfg(target_os = "windows")]
    {
        candidates.push(PathBuf::from(r"C:\ProgramData\cloudflared\config.yml"));
        candidates.push(PathBuf::from(r"C:\ProgramData\cloudflared\config.yaml"));
    }
    #[cfg(not(target_os = "windows"))]
    {
        candidates.push(PathBuf::from("/etc/cloudflared/config.yml"));
        candidates.push(PathBuf::from("/etc/cloudflared/config.yaml"));
    }
    if let Ok(entries) = fs::read_dir(&dot_folder) {
        for entry in entries.flatten() {
            let path = entry.path();
            if matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("yml" | "yaml")
            ) && !candidates.contains(&path)
            {
                candidates.push(path);
            }
        }
    }
    candidates
        .into_iter()
        .filter(|path| path.is_file())
        .map(|path| path.to_string_lossy().to_string())
        .collect()
}

fn discover_tunnel_binaries_impl(mode: &str) -> Vec<BinaryPathOption> {
    let name = platform::tunnel_binary_name(mode);
    let configured_path = config::load()
        .get("environmentPath")
        .and_then(Value::as_str)
        .filter(|path| !path.trim().is_empty())
        .map(ToOwned::to_owned);

    let mut seen = HashSet::new();
    let mut options = Vec::new();
    for candidate in platform::default_tunnel_binary_paths(mode, configured_path.as_deref()) {
        if platform::is_executable_file(&candidate) {
            let path = candidate.to_string_lossy().to_string();
            if seen.insert(path.clone()) {
                options.push(BinaryPathOption {
                    path,
                    detected: true,
                });
            }
        }
    }
    for dir in platform::common_tunnel_binary_dirs(mode) {
        let candidate = dir.join(name);
        let path = candidate.to_string_lossy().to_string();
        if seen.insert(path.clone()) {
            options.push(BinaryPathOption {
                detected: platform::is_executable_file(&candidate),
                path,
            });
        }
    }
    for candidate in platform::extra_tunnel_binary_paths(mode) {
        let path = candidate.to_string_lossy().to_string();
        if seen.insert(path.clone()) {
            options.push(BinaryPathOption {
                detected: platform::is_executable_file(&candidate),
                path,
            });
        }
    }
    options
}

fn config_for_frontend(config: &Value, mode: Option<&str>) -> Value {
    let marker = config
        .get("adminSecret")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let oauth_marker = config
        .get("oauthClientSecret")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let mut result = config::effective(config, mode);
    if let Some(root) = result.as_object_mut() {
        let admin_configured = marker.is_some() && marker != Some("keyring");
        if admin_configured {
            if let Some(secret) = marker {
                root.insert("adminSecret".into(), Value::String(secret.to_string()));
            }
        } else {
            root.remove("adminSecret");
        }
        root.insert("adminSecretConfigured".into(), Value::Bool(admin_configured));
        root.insert(
            "adminSecretNeedsReset".into(),
            Value::Bool(marker == Some("keyring")),
        );
        let oauth_configured = oauth_marker.is_some() && oauth_marker != Some("keyring");
        if oauth_configured {
            if let Some(secret) = oauth_marker {
                root.insert("oauthClientSecret".into(), Value::String(secret.to_string()));
            }
        } else {
            root.remove("oauthClientSecret");
        }
        root.remove("clearOauthClientSecret");
        root.insert(
            "oauthClientSecretConfigured".into(),
            Value::Bool(oauth_configured),
        );
        root.insert("platform".into(), Value::String(std::env::consts::OS.into()));
    }
    result
}

fn apply_oauth_client_secret_update(updated: &mut Value, payload: &Value) {
    let clear_requested = payload
        .get("clearOauthClientSecret")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if clear_requested {
        if let Some(root) = updated.as_object_mut() {
            root.remove("oauthClientSecret");
        }
    } else if let Some(secret) = payload.get("oauthClientSecret").and_then(Value::as_str) {
        let trimmed = secret.trim();
        if !trimmed.is_empty() && trimmed != "keyring" {
            if let Some(root) = updated.as_object_mut() {
                root.insert("oauthClientSecret".into(), Value::String(secret.to_string()));
            }
        }
    }

    if let Some(root) = updated.as_object_mut() {
        root.remove("clearOauthClientSecret");
        if root.get("oauthClientSecret").and_then(Value::as_str) == Some("keyring") {
            root.remove("oauthClientSecret");
        }
    }
}

#[tauri::command]
fn get_config(mode: Option<String>) -> Value {
    let config = config::load();
    config_for_frontend(&config, mode.as_deref())
}

#[tauri::command]
async fn save_config(
    app: tauri::AppHandle,
    cfg: Value,
    runtime: tauri::State<'_, runtime::RuntimeManager>,
) -> Result<Value, String> {
    let mut updated = config::update(config::load(), &cfg);
    apply_oauth_client_secret_update(&mut updated, &cfg);
    config::write(&updated).map_err(|error| error.to_string())?;
    runtime.set_debug_mode(
        updated
            .get("debugMode")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    );
    runtime.sync_live_config(&updated).await;
    sync_tray_safety_items(&app, &runtime.safety_state());
    Ok(config_for_frontend(
        &updated,
        cfg.get("tunnelMode").and_then(Value::as_str),
    ))
}

#[tauri::command]
fn save_provider_config(mode: String, updates: Value) -> Result<bool, String> {
    let updated = config::update_provider(config::load(), &mode, &updates);
    config::write(&updated).map_err(|error| error.to_string())?;
    Ok(true)
}

#[tauri::command]
async fn regenerate_mcp_path(
    mode: Option<String>,
    app: tauri::AppHandle,
    runtime: tauri::State<'_, runtime::RuntimeManager>,
) -> Result<Value, String> {
    let loaded = config::load();
    let target_mode = mode
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            loaded
                .get("tunnelMode")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| "cloudflare-named".into());

    let new_path = config::create_mcp_path();
    let updated = config::update_provider(loaded, &target_mode, &json!({ "mcpPath": new_path }));
    config::write(&updated).map_err(|error| error.to_string())?;

    if runtime.is_running().await {
        let _ = runtime.stop(&app).await;
        runtime.start(&app).await?;
    }

    Ok(config_for_frontend(&updated, Some(&target_mode)))
}

#[tauri::command]
async fn get_pi_capabilities(
    runtime: tauri::State<'_, runtime::RuntimeManager>,
) -> Result<Value, String> {
    Ok(runtime.pi_capabilities().await)
}

#[tauri::command]
async fn reload_pi_worker(
    app: tauri::AppHandle,
    runtime: tauri::State<'_, runtime::RuntimeManager>,
) -> Result<Value, String> {
    runtime.reload_pi(&app).await
}

#[tauri::command]
async fn get_cf_hostnames(custom_path: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || inspect_cloudflare_config(&custom_path))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn discover_cf_configs() -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(discover_cloudflare_configs_impl)
        .await
        .map_err(|error| error.to_string())
}

fn get_listen_addresses_impl() -> Vec<ListenAddress> {
    let mut addresses = vec![
        ListenAddress {
            name: "Loopback only".into(),
            address: "127.0.0.1".into(),
            family: "IPv4",
            internal: true,
        },
        ListenAddress {
            name: "All network interfaces".into(),
            address: "0.0.0.0".into(),
            family: "IPv4",
            internal: false,
        },
    ];
    let mut seen = HashSet::from(["127.0.0.1".to_string(), "0.0.0.0".to_string()]);

    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        let display_names = interface_display_names();
        let mut detected = interfaces
            .into_iter()
            .filter_map(|interface| match interface.addr {
                if_addrs::IfAddr::V4(ipv4) if !ipv4.ip.is_loopback() => {
                    let address = ipv4.ip.to_string();
                    if seen.insert(address.clone()) {
                        let name = display_names
                            .get(&interface.name)
                            .map(|friendly| format!("{friendly} ({})", interface.name))
                            .unwrap_or(interface.name);
                        Some(ListenAddress {
                            name,
                            address,
                            family: "IPv4",
                            internal: false,
                        })
                    } else {
                        None
                    }
                }
                _ => None,
            })
            .collect::<Vec<_>>();

        detected.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.address.cmp(&b.address)));
        addresses.extend(detected);
    }

    addresses
}

#[tauri::command]
async fn get_listen_addresses() -> Result<Vec<ListenAddress>, String> {
    tokio::task::spawn_blocking(get_listen_addresses_impl)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn get_service_state(
    runtime: tauri::State<'_, runtime::RuntimeManager>,
) -> Result<bool, String> {
    Ok(runtime.is_running().await)
}

#[tauri::command]
async fn toggle_service_state(
    connect: bool,
    runtime: tauri::State<'_, runtime::RuntimeManager>,
    app: tauri::AppHandle,
) -> Result<bool, String> {
    if connect {
        runtime.start(&app).await
    } else {
        runtime.stop(&app).await
    }
}

#[tauri::command]
async fn restart_tunnel(
    mode: Option<String>,
    runtime: tauri::State<'_, runtime::RuntimeManager>,
    app: tauri::AppHandle,
) -> Result<bool, String> {
    if let Some(mode) = mode {
        let updated = config::update(config::load(), &json!({"tunnelMode": mode}));
        config::write(&updated).map_err(|error| error.to_string())?;
    }
    runtime.restart(&app).await
}

#[tauri::command]
async fn get_tokens(
    runtime: tauri::State<'_, runtime::RuntimeManager>,
) -> Result<Vec<Value>, String> {
    Ok(runtime.auth.active_tokens().await)
}

#[tauri::command]
fn get_app_version(app: tauri::AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
fn get_platform() -> &'static str {
    std::env::consts::OS
}

#[tauri::command]
fn log_runtime(app: tauri::AppHandle, level: String, message: String) {
    runtime::emit_runtime(&app, &level, &message);
}

fn logs_path() -> PathBuf {
    config::config_path().with_file_name("aura-logs.json")
}

#[tauri::command]
fn get_recent_logs() -> Value {
    runtime::recent_logs()
}

#[tauri::command]
fn clear_recent_logs() -> Result<Value, String> {
    runtime::clear_recent_logs();
    let empty = json!({"mcpLogs": [], "tunnelLogs": [], "appRuntimeLogs": [], "httpLogs": []});
    if let Some(parent) = logs_path().parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(
        logs_path(),
        serde_json::to_vec_pretty(&empty).map_err(|error| error.to_string())?,
    );
    Ok(json!({"ok": true}))
}

#[tauri::command]
async fn revoke_token(
    token: String,
    runtime: tauri::State<'_, runtime::RuntimeManager>,
) -> Result<bool, String> {
    Ok(runtime.auth.revoke(&token).await)
}

#[tauri::command]
fn save_secret(secret: String) -> Result<bool, String> {
    runtime::save_admin_secret(&secret)?;
    Ok(true)
}

#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only http:// and https:// URLs can be opened externally.".into());
    }
    open::that(url).map_err(|error| error.to_string())
}

#[tauri::command]
fn pick_cf_config() -> Option<Value> {
    let path = rfd::FileDialog::new()
        .set_title("Select Cloudflare Config File")
        .add_filter("YAML Config", &["yml", "yaml", "json"])
        .pick_file()?;
    Some(inspect_cloudflare_config(path.to_string_lossy().as_ref()))
}

#[tauri::command]
async fn discover_tunnel_binaries(mode: String) -> Result<Vec<BinaryPathOption>, String> {
    tokio::task::spawn_blocking(move || discover_tunnel_binaries_impl(&mode))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn inspect_tailscale_status(
    binary_path: Option<String>,
    funnel_port: Option<u16>,
) -> Result<Value, String> {
    let loaded = config::load();
    let env_path = loaded
        .get("environmentPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let effective_binary = match binary_path {
        Some(path) => path,
        None => loaded
            .pointer("/providerConfigs/tailscale-funnel/binaryPath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    };
    let snapshot = runtime::inspect_tailscale_status_impl(
        Some(effective_binary.as_str()),
        funnel_port,
        env_path.as_deref(),
    )
    .await;
    serde_json::to_value(snapshot).map_err(|error| error.to_string())
}

#[tauri::command]
fn discover_acme_certs() -> Vec<Value> {
    Vec::new()
}

#[tauri::command]
fn pick_cert_file() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("Select SSL Certificate File")
        .add_filter("Certificates", &["cer", "crt", "pem"])
        .pick_file()
        .map(|path| path.to_string_lossy().to_string())
}

#[tauri::command]
fn pick_key_file() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("Select SSL Private Key File")
        .add_filter("Private Keys", &["key", "pem"])
        .pick_file()
        .map(|path| path.to_string_lossy().to_string())
}

#[tauri::command]
fn pick_folder() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("Select Folder to Mount")
        .pick_folder()
        .map(|path| path.to_string_lossy().to_string())
}

#[tauri::command]
fn list_checkpoints() -> Vec<checkpoint::CheckpointEntry> {
    checkpoint::list_checkpoints()
}

#[tauri::command]
fn restore_checkpoint(id: String) -> Result<checkpoint::CheckpointEntry, String> {
    checkpoint::restore_checkpoint(&id)
}

#[tauri::command]
fn clear_checkpoints() -> Result<bool, String> {
    checkpoint::clear_checkpoints()?;
    Ok(true)
}

#[tauri::command]
async fn run_doctor(
    runtime: tauri::State<'_, runtime::RuntimeManager>,
) -> Result<doctor::DoctorReport, String> {
    let raw = config::load();
    let effective = config::effective(&raw, None);
    let running = runtime.is_running().await;
    let safety = runtime.safety_state();
    let pi_summary = runtime.pi_capabilities().await;
    Ok(doctor::run_doctor(&effective, running, &safety, &pi_summary).await)
}

fn validate_ssl_files_impl(cert_path: &str, key_path: &str) -> Value {
    let cert_path = platform::expand_home(cert_path);
    let key_path = platform::expand_home(key_path);
    let cert = match fs::read_to_string(&cert_path) {
        Ok(value) => value,
        Err(_) => return json!({"valid": false, "error": "SSL Certificate file does not exist"}),
    };
    let key = match fs::read_to_string(&key_path) {
        Ok(value) => value,
        Err(_) => return json!({"valid": false, "error": "SSL Private Key file does not exist"}),
    };
    if !cert.contains("CERTIFICATE") {
        return json!({"valid": false, "error": "SSL Certificate file is missing standard header (CERTIFICATE)"});
    }
    if !(key.contains("PRIVATE KEY") || key.contains("KEY")) {
        return json!({"valid": false, "error": "SSL Private Key file is missing standard header (PRIVATE KEY)"});
    }
    json!({"valid": true})
}

#[tauri::command]
async fn validate_ssl_files(cert_path: String, key_path: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || validate_ssl_files_impl(&cert_path, &key_path))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn get_safety_state(runtime: tauri::State<'_, runtime::RuntimeManager>) -> Result<Value, String> {
    Ok(runtime.safety_state())
}

#[tauri::command]
async fn set_kill_switch(
    app: tauri::AppHandle,
    runtime: tauri::State<'_, runtime::RuntimeManager>,
    engaged: bool,
) -> Result<Value, String> {
    let snapshot = runtime.set_kill_switch(&app, engaged);
    sync_tray_safety_items(&app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
async fn set_security_profile(
    app: tauri::AppHandle,
    runtime: tauri::State<'_, runtime::RuntimeManager>,
    profile: String,
) -> Result<Value, String> {
    let snapshot = runtime.set_security_profile(&app, &profile).await?;
    sync_tray_safety_items(&app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
async fn generate_pairing_code(
    runtime: tauri::State<'_, runtime::RuntimeManager>,
) -> Result<Value, String> {
    let (code, expires_at) = runtime.auth.create_pairing_code().await;
    Ok(json!({
        "code": code,
        "expiresAt": expires_at,
        "ttlSeconds": cimd::PAIRING_CODE_TTL_MS / 1000
    }))
}

struct TraySafetyItems {
    kill_switch: tauri::menu::CheckMenuItem<tauri::Wry>,
    profile_readonly: tauri::menu::CheckMenuItem<tauri::Wry>,
    profile_standard: tauri::menu::CheckMenuItem<tauri::Wry>,
    profile_power: tauri::menu::CheckMenuItem<tauri::Wry>,
}

fn sync_tray_safety_items(app: &tauri::AppHandle, snapshot: &Value) {
    let Some(items) = app.try_state::<TraySafetyItems>() else {
        return;
    };
    let kill = snapshot
        .get("killSwitch")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let profile = snapshot
        .get("securityProfile")
        .and_then(Value::as_str)
        .unwrap_or("standard");
    let _ = items.kill_switch.set_checked(kill);
    let _ = items.profile_readonly.set_checked(profile == "readonly");
    let _ = items.profile_standard.set_checked(profile == "standard");
    let _ = items.profile_power.set_checked(profile == "power");
}

struct QuitState(std::sync::atomic::AtomicBool);

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .manage(runtime::RuntimeManager::new())
        .setup(|app| {
            app.manage(QuitState(std::sync::atomic::AtomicBool::new(false)));
            app.state::<runtime::RuntimeManager>()
                .set_app_handle(app.handle().clone());

            if let Some(window_config) = app.config().app.windows.first() {
                let win_builder =
                    tauri::WebviewWindowBuilder::from_config(app.handle(), window_config)?;
                #[cfg(target_os = "macos")]
                let win_builder = win_builder
                    .title_bar_style(tauri::TitleBarStyle::Overlay)
                    .hidden_title(true);
                win_builder.build()?;
            }

            // 1. Setup Application Menu (Top Bar)
            let reload_i =
                tauri::menu::MenuItem::with_id(app, "reload", "Reload", true, Some("CmdOrCtrl+R"))?;

            #[cfg(target_os = "macos")]
            let app_menu = {
                let aura = tauri::menu::Submenu::with_items(
                    app,
                    "Aura",
                    true,
                    &[
                        &tauri::menu::PredefinedMenuItem::about(app, None, None)?,
                        &tauri::menu::PredefinedMenuItem::separator(app)?,
                        &tauri::menu::PredefinedMenuItem::close_window(app, Some("Close Aura"))?,
                        &tauri::menu::PredefinedMenuItem::separator(app)?,
                        &tauri::menu::PredefinedMenuItem::services(app, None)?,
                        &tauri::menu::PredefinedMenuItem::separator(app)?,
                        &tauri::menu::PredefinedMenuItem::quit(app, None)?,
                    ],
                )?;
                let view = tauri::menu::Submenu::with_items(
                    app,
                    "View",
                    true,
                    &[
                        &reload_i,
                        &tauri::menu::PredefinedMenuItem::separator(app)?,
                        &tauri::menu::PredefinedMenuItem::fullscreen(app, None)?,
                        &tauri::menu::PredefinedMenuItem::separator(app)?,
                        &tauri::menu::PredefinedMenuItem::minimize(app, None)?,
                        &tauri::menu::PredefinedMenuItem::separator(app)?,
                        &tauri::menu::PredefinedMenuItem::hide(app, None)?,
                        &tauri::menu::PredefinedMenuItem::hide_others(app, None)?,
                        &tauri::menu::PredefinedMenuItem::show_all(app, None)?,
                    ],
                )?;
                let edit = tauri::menu::Submenu::with_items(
                    app,
                    "Edit",
                    true,
                    &[
                        &tauri::menu::PredefinedMenuItem::undo(app, None)?,
                        &tauri::menu::PredefinedMenuItem::redo(app, None)?,
                        &tauri::menu::PredefinedMenuItem::separator(app)?,
                        &tauri::menu::PredefinedMenuItem::cut(app, None)?,
                        &tauri::menu::PredefinedMenuItem::copy(app, None)?,
                        &tauri::menu::PredefinedMenuItem::paste(app, None)?,
                        &tauri::menu::PredefinedMenuItem::select_all(app, None)?,
                    ],
                )?;
                tauri::menu::Menu::with_items(app, &[&aura, &edit, &view])?
            };

            #[cfg(not(target_os = "macos"))]
            let app_menu = {
                let view = tauri::menu::Submenu::with_items(app, "View", true, &[&reload_i])?;
                tauri::menu::Menu::with_items(app, &[&view])?
            };

            let _ = app.set_menu(app_menu);

            // 2. Setup Tray Icon Menu with Emergency Kill Switch & Security Profile hot-switching
            let initial_safety = app.state::<runtime::RuntimeManager>().safety_state();
            let init_kill = initial_safety
                .get("killSwitch")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let init_profile = initial_safety
                .get("securityProfile")
                .and_then(Value::as_str)
                .unwrap_or("standard");

            let tray_kill_i = tauri::menu::CheckMenuItem::with_id(
                app,
                "tray_kill_switch",
                "Emergency Kill Switch (Pause MCP)",
                true,
                init_kill,
                None::<&str>,
            )?;
            let tray_sep_1 = tauri::menu::PredefinedMenuItem::separator(app)?;
            let tray_profile_ro_i = tauri::menu::CheckMenuItem::with_id(
                app,
                "tray_profile_readonly",
                "Safety Profile: Read-Only (Fuse)",
                true,
                init_profile == "readonly",
                None::<&str>,
            )?;
            let tray_profile_std_i = tauri::menu::CheckMenuItem::with_id(
                app,
                "tray_profile_standard",
                "Safety Profile: Standard",
                true,
                init_profile == "standard",
                None::<&str>,
            )?;
            let tray_profile_pwr_i = tauri::menu::CheckMenuItem::with_id(
                app,
                "tray_profile_power",
                "Safety Profile: Power (Lazy · Full Access)",
                true,
                init_profile == "power",
                None::<&str>,
            )?;
            let tray_sep_2 = tauri::menu::PredefinedMenuItem::separator(app)?;
            let tray_show_i =
                tauri::menu::MenuItem::with_id(app, "tray_show", "Show Aura", true, None::<&str>)?;
            let tray_quit_i =
                tauri::menu::MenuItem::with_id(app, "tray_quit", "Quit", true, None::<&str>)?;

            app.manage(TraySafetyItems {
                kill_switch: tray_kill_i.clone(),
                profile_readonly: tray_profile_ro_i.clone(),
                profile_standard: tray_profile_std_i.clone(),
                profile_power: tray_profile_pwr_i.clone(),
            });

            let tray_menu = tauri::menu::Menu::with_items(
                app,
                &[
                    &tray_kill_i,
                    &tray_sep_1,
                    &tray_profile_ro_i,
                    &tray_profile_std_i,
                    &tray_profile_pwr_i,
                    &tray_sep_2,
                    &tray_show_i,
                    &tray_quit_i,
                ],
            )?;

            let mut tray = tauri::tray::TrayIconBuilder::with_id("aura-tray")
                .menu(&tray_menu)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "tray_kill_switch" => {
                        let runtime = app.state::<runtime::RuntimeManager>();
                        let current = runtime
                            .safety_state()
                            .get("killSwitch")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let next = runtime.set_kill_switch(app, !current);
                        sync_tray_safety_items(app, &next);
                    }
                    "tray_profile_readonly"
                    | "tray_profile_standard"
                    | "tray_profile_power" => {
                        let target = match event.id().as_ref() {
                            "tray_profile_readonly" => "readonly",
                            "tray_profile_power" => "power",
                            _ => "standard",
                        }
                        .to_string();
                        let handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let runtime = handle.state::<runtime::RuntimeManager>();
                            if let Ok(snapshot) = runtime.set_security_profile(&handle, &target).await
                            {
                                sync_tray_safety_items(&handle, &snapshot);
                            }
                        });
                    }
                    "tray_quit" => {
                        app.state::<QuitState>()
                            .0
                            .store(true, std::sync::atomic::Ordering::SeqCst);
                        app.exit(0);
                    }
                    "tray_show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                            #[cfg(target_os = "macos")]
                            let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
                        }
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let tauri::tray::TrayIconEvent::Click {
                        button: tauri::tray::MouseButton::Left,
                        ..
                    } = event
                    {
                        if let Some(window) = tray.app_handle().get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                            #[cfg(target_os = "macos")]
                            let _ = tray
                                .app_handle()
                                .set_activation_policy(tauri::ActivationPolicy::Regular);
                        }
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            // 3. Signal handlers (SIGINT/SIGTERM) to clean up child tunnel/Pi processes on dev reload or kill
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    #[cfg(unix)]
                    {
                        use tokio::signal::unix::{signal, SignalKind};
                        let mut sigterm = signal(SignalKind::terminate()).ok();
                        tokio::select! {
                            _ = tokio::signal::ctrl_c() => {}
                            _ = async {
                                if let Some(stream) = sigterm.as_mut() {
                                    stream.recv().await;
                                } else {
                                    std::future::pending::<()>().await;
                                }
                            } => {}
                        }
                    }
                    #[cfg(not(unix))]
                    {
                        let _ = tokio::signal::ctrl_c().await;
                    }
                    let quit_state = handle.state::<QuitState>();
                    quit_state.0.store(true, std::sync::atomic::Ordering::SeqCst);
                    let runtime = handle.state::<runtime::RuntimeManager>();
                    let _ = runtime.stop(&handle).await;
                    handle.exit(0);
                });
            }

            // 4. Auto connect tunnel
            if config::load()
                .get("autoConnect")
                .and_then(Value::as_bool)
                .unwrap_or(true)
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let runtime = handle.state::<runtime::RuntimeManager>();
                    if let Err(error) = runtime.start(&handle).await {
                        eprintln!("Aura auto-connect failed: {error}");
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.app_handle().state::<QuitState>();
                if !state.0.load(std::sync::atomic::Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.hide();
                    #[cfg(target_os = "macos")]
                    let _ = window
                        .app_handle()
                        .set_activation_policy(tauri::ActivationPolicy::Accessory);
                }
            }
        })
        .on_menu_event(|app, event| {
            if event.id().as_ref() == "reload" {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.reload();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            save_provider_config,
            regenerate_mcp_path,
            get_pi_capabilities,
            reload_pi_worker,
            get_cf_hostnames,
            discover_cf_configs,
            get_listen_addresses,
            get_service_state,
            toggle_service_state,
            restart_tunnel,
            get_tokens,
            get_app_version,
            get_platform,
            log_runtime,
            get_recent_logs,
            clear_recent_logs,
            revoke_token,
            save_secret,
            open_external,
            pick_cf_config,
            discover_tunnel_binaries,
            inspect_tailscale_status,
            discover_acme_certs,
            pick_cert_file,
            pick_key_file,
            pick_folder,
            validate_ssl_files,
            get_safety_state,
            set_kill_switch,
            set_security_profile,
            generate_pairing_code,
            list_checkpoints,
            restore_checkpoint,
            clear_checkpoints,
            run_doctor
        ]);

    let app = builder
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| match event {
        tauri::RunEvent::ExitRequested { .. } => {
            let state = app_handle.state::<QuitState>();
            state.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        tauri::RunEvent::Exit => {
            let runtime = app_handle.state::<runtime::RuntimeManager>();
            let _ = tauri::async_runtime::block_on(runtime.stop(app_handle));
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_listen_addresses_enumeration() {
        let addresses = get_listen_addresses()
            .await
            .expect("listen addresses enumeration");
        println!("Enumerated listen addresses ({}):", addresses.len());
        for addr in &addresses {
            println!(
                "  - {} · {} ({}) internal={}",
                addr.address, addr.name, addr.family, addr.internal
            );
        }
        assert!(addresses.iter().any(|a| a.address == "127.0.0.1"));
        assert!(addresses.iter().any(|a| a.address == "0.0.0.0"));
    }

    #[test]
    fn oauth_client_secret_config_storage_and_frontend_stripping() {
        let mut cfg = json!({
            "tunnelMode": "cloudflare-named",
            "oauthClientId": "gemini-client",
            "providerConfigs": {}
        });

        apply_oauth_client_secret_update(&mut cfg, &json!({"oauthClientSecret": "super-secret"}));
        assert_eq!(
            cfg.get("oauthClientSecret").and_then(Value::as_str),
            Some("super-secret")
        );

        let frontend = config_for_frontend(&cfg, None);
        assert_eq!(
            frontend.get("oauthClientSecret").and_then(Value::as_str),
            Some("super-secret")
        );
        assert_eq!(frontend["oauthClientSecretConfigured"], Value::Bool(true));

        // Empty update preserves existing stored secret
        apply_oauth_client_secret_update(&mut cfg, &json!({"oauthClientSecret": ""}));
        assert_eq!(
            cfg.get("oauthClientSecret").and_then(Value::as_str),
            Some("super-secret")
        );

        // Explicit clear removes secret from config
        apply_oauth_client_secret_update(&mut cfg, &json!({"clearOauthClientSecret": true}));
        assert!(cfg.get("oauthClientSecret").is_none());
        let frontend_after_clear = config_for_frontend(&cfg, None);
        assert_eq!(
            frontend_after_clear["oauthClientSecretConfigured"],
            Value::Bool(false)
        );
    }
}
