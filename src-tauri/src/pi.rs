use crate::{config, platform, security};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    process::Stdio,
    sync::Arc,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin},
    sync::{oneshot, Mutex},
};
use uuid::Uuid;

const WORKER_SOURCE: &str = include_str!("../pi-worker.cjs");
const PI_PACKAGE_NAMES: [&str; 2] = [
    "@earendil-works/pi-coding-agent",
    "@mariozechner/pi-coding-agent",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "empty_schema")]
    pub parameters: Value,
    #[serde(default)]
    pub source_info: Option<Value>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub uses_pi_default_model: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiSkill {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub base_dir: String,
    #[serde(default)]
    pub source_info: Option<Value>,
    #[serde(default)]
    pub disable_model_invocation: bool,
}

fn default_mcp_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiMcpServerSummary {
    pub namespace: String,
    pub server: String,
    pub tool_count: usize,
    #[serde(default = "default_mcp_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Default)]
pub struct PiToolActivation {
    pub enabled: Vec<String>,
    pub already_active: Vec<String>,
    pub blocked: Vec<String>,
    pub unknown: Vec<String>,
}

fn empty_schema() -> Value {
    json!({"type":"object","properties":{}})
}

fn is_ignorable_schema_format_warning(line: &str) -> bool {
    let line = line.trim();
    (line.starts_with("unknown format \"uint32\" ignored in schema at path \"")
        || line.starts_with("unknown format \"uint64\" ignored in schema at path \""))
        && line.ends_with('"')
}

pub type HostToolHandler =
    Arc<dyn Fn(String, Value) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> + Send + Sync>;

#[derive(Clone)]
struct AuthorityPolicy {
    allowed_tools: HashSet<String>,
    merge_sub_mcps: bool,
    disabled_mcp_servers: HashSet<String>,
    core_tools: HashSet<String>,
    allow_skill_tools: bool,
    bridge_aura_config: bool,
    allowed_mcp_prefixes: HashSet<String>,
    allow_model_tools: bool,
    fs_root: PathBuf,
    mounted_folders: Vec<security::MountedFolder>,
    protect_sensitive_paths: bool,
    shell_policy: String,
    shell_allowlist: HashSet<String>,
    shell_denylist: HashSet<String>,
    safety: Arc<crate::safety::SafetyControl>,
}

impl AuthorityPolicy {
    fn fs_scope(&self) -> security::FsScope {
        security::FsScope {
            primary_root: self.fs_root.clone(),
            extra_mounts: self.mounted_folders.clone(),
            protect_sensitive: self.protect_sensitive_paths,
            unrestricted: self.safety.is_unrestricted_power(),
        }
    }
}

struct WorkerInner {
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    pending: Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>,
    policy: std::sync::RwLock<AuthorityPolicy>,
    host_tool_handler: Option<HostToolHandler>,
}

#[derive(Clone)]
pub struct PiBridge {
    inner: Arc<std::sync::RwLock<Arc<WorkerInner>>>,
    respawn_lock: Arc<Mutex<()>>,
    active_cache: Arc<Mutex<HashSet<String>>>,
    init_config: Arc<Value>,
    host_tool_handler: Option<HostToolHandler>,
    pub version: String,
    pub node_version: String,
    pub tools: Arc<Vec<PiTool>>,
    pub skills: Arc<Vec<PiSkill>>,
    pub mcp_servers: Arc<Vec<PiMcpServerSummary>>,
    allowed_tools: Arc<HashSet<String>>,
    merge_sub_mcps: bool,
    disabled_mcp_servers: Arc<HashSet<String>>,
    core_tools: Arc<HashSet<String>>,
    allow_skill_tools: bool,
    allowed_mcp_prefixes: Arc<HashSet<String>>,
    codemode_mode: String,
    safety: Arc<crate::safety::SafetyControl>,
}

struct PiLocation {
    version: String,
    package_entry: PathBuf,
    node_path: PathBuf,
    node_version: String,
}

#[derive(Clone)]
struct PackageCandidate {
    root: PathBuf,
    bin_dir: Option<PathBuf>,
}

fn configured_environment_path(config: &Value) -> Option<&str> {
    config
        .get("environmentPath")
        .and_then(Value::as_str)
        .filter(|path| !path.trim().is_empty())
}

fn parse_codemode_mode(config: &Value) -> String {
    match config.get("piCodemodeMode").and_then(Value::as_str) {
        Some("only") => "only".to_string(),
        _ => "hybrid".to_string(),
    }
}

fn uses_pi_default_model(name: &str) -> bool {
    name == "subagent"
}

fn package_manifest(root: &Path) -> Option<Value> {
    fs::read_to_string(root.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

fn package_entry(root: &Path, manifest: &Value) -> Option<PathBuf> {
    let export = manifest
        .pointer("/exports/./import")
        .and_then(Value::as_str)
        .or_else(|| manifest.pointer("/exports/.").and_then(Value::as_str))
        .or_else(|| manifest.get("module").and_then(Value::as_str))
        .or_else(|| manifest.get("main").and_then(Value::as_str))?;
    Some(root.join(export))
}

fn push_node_modules_roots(roots: &mut Vec<PathBuf>, node_modules: &Path) {
    for name in PI_PACKAGE_NAMES {
        roots.push(node_modules.join(name));
    }
    roots.push(
        node_modules
            .join("@agegr/pi-web/node_modules")
            .join(PI_PACKAGE_NAMES[0]),
    );
}

fn collect_pnpm_global_roots(pnpm_base: &Path, roots: &mut Vec<PathBuf>) {
    let global_dir = pnpm_base.join("global");
    let Ok(versions) = fs::read_dir(&global_dir) else {
        return;
    };
    for ver_entry in versions.flatten() {
        let ver_path = ver_entry.path();
        if !ver_path.is_dir() {
            continue;
        }
        push_node_modules_roots(roots, &ver_path.join("node_modules"));
        let Ok(hashes) = fs::read_dir(&ver_path) else {
            continue;
        };
        for hash_entry in hashes.flatten() {
            let hash_name = hash_entry.file_name();
            let hash_name = hash_name.to_string_lossy();
            if hash_name == "node_modules" || hash_name.starts_with('.') {
                continue;
            }
            let hash_path = hash_entry.path();
            if hash_path.is_dir() {
                push_node_modules_roots(roots, &hash_path.join("node_modules"));
            }
        }
    }
}

fn pnpm_base_dirs() -> Vec<PathBuf> {
    let home = platform::home_dir();
    let mut dirs = Vec::new();
    if let Some(pnpm_home) = env::var_os("PNPM_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(pnpm_home));
    }
    dirs.push(home.join("Library/pnpm"));
    dirs.push(home.join(".local/share/pnpm"));
    if let Some(xdg) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(xdg).join("pnpm"));
    }
    #[cfg(target_os = "windows")]
    if let Some(local) = env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(local).join("pnpm"));
    }
    dirs
}

fn walk_up_for_pi_package(start: &Path) -> Option<PathBuf> {
    let mut current = Some(start);
    while let Some(path) = current {
        let directory = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        if directory.join("package.json").is_file() {
            if let Some(manifest) = package_manifest(directory) {
                let name = manifest
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if PI_PACKAGE_NAMES.contains(&name) {
                    return Some(directory.to_path_buf());
                }
            }
        }
        current = directory.parent();
    }
    None
}

fn resolve_shim_target_path(raw: &str, base_dirs: &[&Path]) -> Vec<PathBuf> {
    let trimmed = raw
        .trim()
        .trim_matches(|ch| ch == '\'' || ch == '"')
        .replace("$basedir_abs/", "")
        .replace("$basedir_win/", "")
        .replace("$basedir/", "")
        .replace("$basedir\\", "")
        .replace("%dp0%\\", "")
        .replace("%~dp0\\", "")
        .replace("%~dp0/", "")
        .replace("%~dp0", "");
    let trimmed = trimmed.trim_start_matches(|ch| ch == '\'' || ch == '"');
    let trimmed = trimmed.trim_end_matches(|ch| ch == '\'' || ch == '"');
    if trimmed.is_empty() {
        return Vec::new();
    }
    let candidate = PathBuf::from(trimmed);
    if candidate.is_absolute() {
        return vec![candidate];
    }
    base_dirs
        .iter()
        .map(|base| base.join(&candidate))
        .collect()
}

fn extract_shim_targets(bin_path: &Path, canon_path: &Path) -> Vec<PathBuf> {
    let Ok(metadata) = fs::metadata(canon_path) else {
        return Vec::new();
    };
    if !metadata.is_file() || metadata.len() > 131_072 {
        return Vec::new();
    }
    let Ok(content) = fs::read_to_string(canon_path) else {
        return Vec::new();
    };
    let mut base_dirs = Vec::new();
    if let Some(dir) = canon_path.parent() {
        base_dirs.push(dir);
    }
    if let Some(dir) = bin_path.parent() {
        if !base_dirs.contains(&dir) {
            base_dirs.push(dir);
        }
    }

    let mut targets = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(target) = trimmed.strip_prefix("# cmd-shim-target=") {
            targets.extend(resolve_shim_target_path(target, &base_dirs));
            continue;
        }
        if !(trimmed.contains("cli.js")
            || trimmed.contains("index.js")
            || trimmed.contains("pi-coding-agent"))
        {
            continue;
        }
        for segment in trimmed.split(['\'', '"']) {
            let segment = segment.trim();
            if segment.is_empty() {
                continue;
            }
            if segment.contains("cli.js")
                || segment.contains("index.js")
                || segment.contains("pi-coding-agent")
            {
                targets.extend(resolve_shim_target_path(segment, &base_dirs));
            }
        }
        for token in trimmed.split_whitespace() {
            if token.contains("cli.js")
                || token.contains("index.js")
                || token.contains("pi-coding-agent")
            {
                targets.extend(resolve_shim_target_path(token, &base_dirs));
            }
        }
    }
    targets
}

fn resolve_pi_binary(bin_path: &Path) -> Vec<PackageCandidate> {
    let Ok(canon) = fs::canonicalize(bin_path) else {
        return Vec::new();
    };
    let bin_dir = bin_path
        .parent()
        .map(Path::to_path_buf)
        .or_else(|| canon.parent().map(Path::to_path_buf));

    let mut results = Vec::new();
    if let Some(pkg) = walk_up_for_pi_package(&canon) {
        results.push(PackageCandidate {
            root: pkg,
            bin_dir: bin_dir.clone(),
        });
    }
    for target in extract_shim_targets(bin_path, &canon) {
        let resolved = fs::canonicalize(&target).unwrap_or(target);
        if let Some(pkg) = walk_up_for_pi_package(&resolved) {
            results.push(PackageCandidate {
                root: pkg,
                bin_dir: bin_dir.clone(),
            });
        }
    }
    results
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn env_var_lookup(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn env_dir(env_lookup: &impl Fn(&str) -> Option<String>, key: &str) -> Option<PathBuf> {
    env_lookup(key)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn push_unique_path(paths: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, candidate: PathBuf) {
    if !candidate.as_os_str().is_empty() && seen.insert(candidate.clone()) {
        paths.push(candidate);
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn sorted_subdirectories_desc(base: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(base) else {
        return Vec::new();
    };
    let mut dirs = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    dirs.sort();
    dirs.reverse();
    dirs
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_pi_binary_dirs(
    home: &Path,
    env_lookup: &impl Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let appdata = env_dir(env_lookup, "APPDATA")
        .unwrap_or_else(|| home.join("AppData").join("Roaming"));
    let local_app_data = env_dir(env_lookup, "LOCALAPPDATA")
        .unwrap_or_else(|| home.join("AppData").join("Local"));
    let user_profile = env_dir(env_lookup, "USERPROFILE").unwrap_or_else(|| home.to_path_buf());
    let program_files =
        env_dir(env_lookup, "ProgramFiles").unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let program_files_x86 = env_dir(env_lookup, "ProgramFiles(x86)")
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));

    let mut dirs = Vec::new();
    let mut seen = HashSet::new();

    push_unique_path(&mut dirs, &mut seen, program_files.join("nodejs"));
    push_unique_path(&mut dirs, &mut seen, program_files_x86.join("nodejs"));
    push_unique_path(
        &mut dirs,
        &mut seen,
        local_app_data.join("Programs").join("nodejs"),
    );
    if let Some(nvm_symlink) = env_dir(env_lookup, "NVM_SYMLINK") {
        push_unique_path(&mut dirs, &mut seen, nvm_symlink);
    }
    if let Some(volta_home) = env_dir(env_lookup, "VOLTA_HOME") {
        push_unique_path(&mut dirs, &mut seen, volta_home.join("bin"));
    }
    push_unique_path(
        &mut dirs,
        &mut seen,
        local_app_data.join("Volta").join("bin"),
    );
    if let Some(pnpm_home) = env_dir(env_lookup, "PNPM_HOME") {
        push_unique_path(&mut dirs, &mut seen, pnpm_home.clone());
        push_unique_path(&mut dirs, &mut seen, pnpm_home.join("bin"));
    }
    push_unique_path(&mut dirs, &mut seen, local_app_data.join("pnpm"));
    push_unique_path(
        &mut dirs,
        &mut seen,
        user_profile.join("scoop").join("shims"),
    );
    push_unique_path(
        &mut dirs,
        &mut seen,
        user_profile
            .join("scoop")
            .join("apps")
            .join("nodejs")
            .join("current"),
    );
    push_unique_path(
        &mut dirs,
        &mut seen,
        user_profile
            .join("scoop")
            .join("apps")
            .join("nodejs-lts")
            .join("current"),
    );
    push_unique_path(&mut dirs, &mut seen, appdata.join("npm"));

    let mut fnm_bases = Vec::new();
    if let Some(fnm_dir) = env_dir(env_lookup, "FNM_DIR") {
        fnm_bases.push(fnm_dir.join("node-versions"));
    }
    fnm_bases.push(appdata.join("fnm").join("node-versions"));
    fnm_bases.push(local_app_data.join("fnm").join("node-versions"));
    for fnm_base in fnm_bases {
        for version_dir in sorted_subdirectories_desc(&fnm_base) {
            push_unique_path(&mut dirs, &mut seen, version_dir.join("installation"));
        }
    }

    let mut nvm_bases = Vec::new();
    if let Some(nvm_home) = env_dir(env_lookup, "NVM_HOME") {
        nvm_bases.push(nvm_home);
    }
    nvm_bases.push(appdata.join("nvm"));
    for nvm_base in nvm_bases {
        for version_dir in sorted_subdirectories_desc(&nvm_base) {
            push_unique_path(&mut dirs, &mut seen, version_dir);
        }
    }

    let mut mise_bases = Vec::new();
    if let Some(mise_dir) = env_dir(env_lookup, "MISE_DATA_DIR") {
        mise_bases.push(mise_dir.join("installs").join("node"));
    }
    mise_bases.push(local_app_data.join("mise").join("installs").join("node"));
    for mise_base in mise_bases {
        for version_dir in sorted_subdirectories_desc(&mise_base) {
            push_unique_path(&mut dirs, &mut seen, version_dir.clone());
            push_unique_path(&mut dirs, &mut seen, version_dir.join("bin"));
        }
    }

    dirs
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_pi_binary_candidates(
    home: &Path,
    env_lookup: impl Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let mut bins = Vec::new();
    let mut seen = HashSet::new();
    for dir in windows_pi_binary_dirs(home, &env_lookup) {
        for name in ["pi.cmd", "pi.exe", "pi.ps1", "pi"] {
            push_unique_path(&mut bins, &mut seen, dir.join(name));
        }
    }
    bins
}

fn pi_binary_candidates(config: &Value) -> Vec<PathBuf> {
    let home = platform::home_dir();
    let mut bins = Vec::new();
    let bin_names: &[&str] = if cfg!(target_os = "windows") {
        &["pi.cmd", "pi.exe", "pi.ps1", "pi"]
    } else {
        &["pi"]
    };

    let push_bin_dir = |bins: &mut Vec<PathBuf>, dir: &Path| {
        for name in bin_names {
            bins.push(dir.join(name));
        }
    };

    if let Some(path) = configured_environment_path(config) {
        for dir in env::split_paths(path) {
            push_bin_dir(&mut bins, &dir);
        }
    }
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            push_bin_dir(&mut bins, &dir);
        }
    }

    for pnpm_dir in pnpm_base_dirs() {
        push_bin_dir(&mut bins, &pnpm_dir);
        push_bin_dir(&mut bins, &pnpm_dir.join("bin"));
    }

    push_bin_dir(&mut bins, &home.join(".local/bin"));
    push_bin_dir(&mut bins, &PathBuf::from("/opt/homebrew/bin"));
    push_bin_dir(&mut bins, &PathBuf::from("/usr/local/bin"));
    push_bin_dir(&mut bins, &home.join(".bun/bin"));
    if let Some(bun_install) = env::var_os("BUN_INSTALL").filter(|v| !v.is_empty()) {
        push_bin_dir(&mut bins, &PathBuf::from(bun_install).join("bin"));
    }
    push_bin_dir(&mut bins, &home.join(".volta/bin"));
    if let Some(volta_home) = env::var_os("VOLTA_HOME").filter(|v| !v.is_empty()) {
        push_bin_dir(&mut bins, &PathBuf::from(volta_home).join("bin"));
    }
    push_bin_dir(&mut bins, &home.join(".npm-global/bin"));
    #[cfg(target_os = "windows")]
    bins.extend(windows_pi_binary_candidates(&home, env_var_lookup));

    bins
}

async fn which_pi_binaries(config: &Value) -> Vec<PathBuf> {
    let tool = if cfg!(target_os = "windows") {
        "where"
    } else {
        "which"
    };
    let mut command = platform::background_tokio_command(tool);
    command.arg("pi");
    if let Some(path) = configured_environment_path(config) {
        command.env("PATH", path);
    }
    let Ok(output) = command.output().await else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect()
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_package_candidates(
    home: &Path,
    env_lookup: impl Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let appdata = env_dir(&env_lookup, "APPDATA")
        .unwrap_or_else(|| home.join("AppData").join("Roaming"));
    let local_app_data = env_dir(&env_lookup, "LOCALAPPDATA")
        .unwrap_or_else(|| home.join("AppData").join("Local"));
    let user_profile = env_dir(&env_lookup, "USERPROFILE").unwrap_or_else(|| home.to_path_buf());
    let program_files =
        env_dir(&env_lookup, "ProgramFiles").unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let program_files_x86 = env_dir(&env_lookup, "ProgramFiles(x86)")
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));

    let mut roots = Vec::new();

    push_node_modules_roots(&mut roots, &appdata.join("npm").join("node_modules"));
    push_node_modules_roots(&mut roots, &program_files.join("nodejs").join("node_modules"));
    push_node_modules_roots(
        &mut roots,
        &program_files_x86.join("nodejs").join("node_modules"),
    );
    push_node_modules_roots(
        &mut roots,
        &local_app_data
            .join("Programs")
            .join("nodejs")
            .join("node_modules"),
    );
    if let Some(nvm_symlink) = env_dir(&env_lookup, "NVM_SYMLINK") {
        push_node_modules_roots(&mut roots, &nvm_symlink.join("node_modules"));
    }

    let mut nvm_bases = Vec::new();
    if let Some(nvm_home) = env_dir(&env_lookup, "NVM_HOME") {
        nvm_bases.push(nvm_home);
    }
    nvm_bases.push(appdata.join("nvm"));
    for nvm_base in nvm_bases {
        for version_dir in sorted_subdirectories_desc(&nvm_base) {
            push_node_modules_roots(&mut roots, &version_dir.join("node_modules"));
        }
    }

    let mut fnm_bases = Vec::new();
    if let Some(fnm_dir) = env_dir(&env_lookup, "FNM_DIR") {
        fnm_bases.push(fnm_dir.join("node-versions"));
    }
    fnm_bases.push(appdata.join("fnm").join("node-versions"));
    fnm_bases.push(local_app_data.join("fnm").join("node-versions"));
    for fnm_base in fnm_bases {
        for version_dir in sorted_subdirectories_desc(&fnm_base) {
            push_node_modules_roots(
                &mut roots,
                &version_dir.join("installation").join("node_modules"),
            );
        }
    }

    let mut volta_bases = Vec::new();
    if let Some(volta_home) = env_dir(&env_lookup, "VOLTA_HOME") {
        volta_bases.push(volta_home);
    }
    volta_bases.push(local_app_data.join("Volta"));
    for volta in volta_bases {
        let packages_dir = volta.join("tools").join("image").join("packages");
        push_node_modules_roots(&mut roots, &packages_dir);
        for pkg_dir in sorted_subdirectories_desc(&packages_dir) {
            push_node_modules_roots(&mut roots, &pkg_dir.join("node_modules"));
            push_node_modules_roots(&mut roots, &pkg_dir.join("lib").join("node_modules"));
            if pkg_dir
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with('@'))
            {
                for scoped_dir in sorted_subdirectories_desc(&pkg_dir) {
                    push_node_modules_roots(&mut roots, &scoped_dir.join("node_modules"));
                    push_node_modules_roots(
                        &mut roots,
                        &scoped_dir.join("lib").join("node_modules"),
                    );
                }
            }
        }
        for version_dir in sorted_subdirectories_desc(&volta.join("tools").join("image").join("node"))
        {
            push_node_modules_roots(&mut roots, &version_dir.join("node_modules"));
            push_node_modules_roots(&mut roots, &version_dir.join("lib").join("node_modules"));
        }
    }

    if let Some(pnpm_home) = env_dir(&env_lookup, "PNPM_HOME") {
        collect_pnpm_global_roots(&pnpm_home, &mut roots);
    }
    collect_pnpm_global_roots(&local_app_data.join("pnpm"), &mut roots);

    let mut mise_bases = Vec::new();
    if let Some(mise_dir) = env_dir(&env_lookup, "MISE_DATA_DIR") {
        mise_bases.push(mise_dir.join("installs").join("node"));
    }
    mise_bases.push(local_app_data.join("mise").join("installs").join("node"));
    for mise_base in mise_bases {
        for version_dir in sorted_subdirectories_desc(&mise_base) {
            push_node_modules_roots(&mut roots, &version_dir.join("node_modules"));
            push_node_modules_roots(&mut roots, &version_dir.join("lib").join("node_modules"));
        }
    }

    let scoop = user_profile.join("scoop");
    push_node_modules_roots(
        &mut roots,
        &scoop
            .join("persist")
            .join("nodejs")
            .join("bin")
            .join("node_modules"),
    );
    push_node_modules_roots(
        &mut roots,
        &scoop
            .join("persist")
            .join("nodejs-lts")
            .join("bin")
            .join("node_modules"),
    );
    push_node_modules_roots(
        &mut roots,
        &scoop
            .join("apps")
            .join("nodejs")
            .join("current")
            .join("node_modules"),
    );
    push_node_modules_roots(
        &mut roots,
        &scoop
            .join("apps")
            .join("nodejs-lts")
            .join("current")
            .join("node_modules"),
    );

    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        push_unique_path(&mut unique, &mut seen, root);
    }
    unique
}

fn package_candidates() -> Vec<PathBuf> {
    let home = platform::home_dir();
    let mut roots = Vec::new();
    if let Some(value) = env::var_os("AURA_PI_PACKAGE") {
        roots.push(PathBuf::from(value));
    }

    for pnpm_dir in pnpm_base_dirs() {
        collect_pnpm_global_roots(&pnpm_dir, &mut roots);
    }

    let nvm = home.join(".nvm/versions/node");
    if let Ok(entries) = fs::read_dir(&nvm) {
        for entry in entries.flatten() {
            if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                continue;
            }
            push_node_modules_roots(&mut roots, &entry.path().join("lib/node_modules"));
        }
    }

    push_node_modules_roots(&mut roots, Path::new("/opt/homebrew/lib/node_modules"));
    push_node_modules_roots(&mut roots, Path::new("/usr/local/lib/node_modules"));

    if let Some(bun_install) = env::var_os("BUN_INSTALL").filter(|v| !v.is_empty()) {
        push_node_modules_roots(
            &mut roots,
            &PathBuf::from(bun_install).join("install/global/node_modules"),
        );
    }
    push_node_modules_roots(&mut roots, &home.join(".bun/install/global/node_modules"));

    let mut volta_bases = vec![home.join(".volta")];
    if let Some(volta_home) = env::var_os("VOLTA_HOME").filter(|v| !v.is_empty()) {
        volta_bases.insert(0, PathBuf::from(volta_home));
    }
    for volta in volta_bases {
        let packages_dir = volta.join("tools/image/packages");
        push_node_modules_roots(&mut roots, &packages_dir);
        if let Ok(entries) = fs::read_dir(&packages_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    push_node_modules_roots(&mut roots, &path.join("lib/node_modules"));
                    push_node_modules_roots(&mut roots, &path.join("node_modules"));
                }
            }
        }
        if let Ok(entries) = fs::read_dir(volta.join("tools/image/node")) {
            for entry in entries.flatten() {
                if entry.file_type().map(|k| k.is_dir()).unwrap_or(false) {
                    push_node_modules_roots(&mut roots, &entry.path().join("lib/node_modules"));
                }
            }
        }
    }

    let mut fnm_bases = vec![
        home.join(".local/share/fnm/node-versions"),
        home.join("Library/Application Support/fnm/node-versions"),
        home.join(".fnm/node-versions"),
    ];
    if let Some(fnm_dir) = env::var_os("FNM_DIR").filter(|v| !v.is_empty()) {
        fnm_bases.insert(0, PathBuf::from(fnm_dir).join("node-versions"));
    }
    for fnm in fnm_bases {
        if let Ok(entries) = fs::read_dir(&fnm) {
            for entry in entries.flatten() {
                if entry.file_type().map(|k| k.is_dir()).unwrap_or(false) {
                    push_node_modules_roots(
                        &mut roots,
                        &entry.path().join("installation/lib/node_modules"),
                    );
                }
            }
        }
    }

    let mut mise_bases = vec![home.join(".local/share/mise/installs/node")];
    if let Some(xdg) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        mise_bases.insert(0, PathBuf::from(xdg).join("mise/installs/node"));
    }
    if let Some(mise_dir) = env::var_os("MISE_DATA_DIR").filter(|v| !v.is_empty()) {
        mise_bases.insert(0, PathBuf::from(mise_dir).join("installs/node"));
    }
    for mise in mise_bases {
        if let Ok(entries) = fs::read_dir(&mise) {
            for entry in entries.flatten() {
                if entry.file_type().map(|k| k.is_dir()).unwrap_or(false) {
                    push_node_modules_roots(&mut roots, &entry.path().join("lib/node_modules"));
                }
            }
        }
    }

    let mut asdf_bases = vec![home.join(".asdf/installs/nodejs")];
    if let Some(asdf_dir) = env::var_os("ASDF_DATA_DIR").filter(|v| !v.is_empty()) {
        asdf_bases.insert(0, PathBuf::from(asdf_dir).join("installs/nodejs"));
    }
    for asdf in asdf_bases {
        if let Ok(entries) = fs::read_dir(&asdf) {
            for entry in entries.flatten() {
                if entry.file_type().map(|k| k.is_dir()).unwrap_or(false) {
                    push_node_modules_roots(
                        &mut roots,
                        &entry.path().join(".npm/lib/node_modules"),
                    );
                    push_node_modules_roots(&mut roots, &entry.path().join("lib/node_modules"));
                }
            }
        }
    }

    push_node_modules_roots(&mut roots, &home.join(".npm-global/lib/node_modules"));
    push_node_modules_roots(&mut roots, &home.join(".local/lib/node_modules"));

    #[cfg(target_os = "windows")]
    roots.extend(windows_package_candidates(&home, env_var_lookup));

    roots
}

fn manager_program_candidates(program: &str, is_windows: bool) -> Vec<String> {
    let trimmed = program.trim();
    if !is_windows {
        return vec![trimmed.to_string()];
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(".cmd") || lower.ends_with(".exe") || lower.ends_with(".bat") {
        vec![trimmed.to_string()]
    } else {
        vec![format!("{trimmed}.cmd"), trimmed.to_string()]
    }
}

async fn global_manager_root(program: &str, config: &Value) -> Option<PathBuf> {
    for candidate in manager_program_candidates(program, cfg!(target_os = "windows")) {
        let mut command = platform::background_tokio_command(&candidate);
        command.args(["root", "-g"]);
        if let Some(path) = configured_environment_path(config) {
            command.env("PATH", path);
        }
        let Ok(output) = command.output().await else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !value.is_empty() {
            return Some(PathBuf::from(value));
        }
    }
    None
}

fn derive_node_candidates_from_package_root(
    package_root: &Path,
    node_name: &str,
    include_direct_node_modules: bool,
) -> Vec<PathBuf> {
    let mut derived = Vec::new();
    for ancestor in package_root.ancestors() {
        if ancestor.file_name().and_then(|name| name.to_str()) != Some("node_modules") {
            continue;
        }
        let Some(parent) = ancestor.parent() else {
            continue;
        };
        if parent.file_name().and_then(|name| name.to_str()) == Some("lib") {
            if let Some(prefix) = parent.parent() {
                derived.push(prefix.join("bin").join(node_name));
                if include_direct_node_modules {
                    derived.push(prefix.join(node_name));
                }
            }
        } else if include_direct_node_modules {
            derived.push(parent.join(node_name));
            derived.push(parent.join("bin").join(node_name));
        }
    }
    derived
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_node_candidates_with_base(
    package_root: &Path,
    pi_bin_dir: Option<&Path>,
    home: &Path,
    env_lookup: impl Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let appdata = env_dir(&env_lookup, "APPDATA")
        .unwrap_or_else(|| home.join("AppData").join("Roaming"));
    let local_app_data = env_dir(&env_lookup, "LOCALAPPDATA")
        .unwrap_or_else(|| home.join("AppData").join("Local"));
    let user_profile = env_dir(&env_lookup, "USERPROFILE").unwrap_or_else(|| home.to_path_buf());
    let program_files =
        env_dir(&env_lookup, "ProgramFiles").unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let program_files_x86 = env_dir(&env_lookup, "ProgramFiles(x86)")
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));

    let mut candidates = Vec::new();
    if let Some(bin_dir) = pi_bin_dir {
        candidates.push(bin_dir.join("node.exe"));
    }
    candidates.extend(derive_node_candidates_from_package_root(
        package_root,
        "node.exe",
        true,
    ));

    candidates.push(program_files.join("nodejs").join("node.exe"));
    candidates.push(program_files_x86.join("nodejs").join("node.exe"));
    candidates.push(
        local_app_data
            .join("Programs")
            .join("nodejs")
            .join("node.exe"),
    );
    if let Some(nvm_symlink) = env_dir(&env_lookup, "NVM_SYMLINK") {
        candidates.push(nvm_symlink.join("node.exe"));
    }

    let mut nvm_bases = Vec::new();
    if let Some(nvm_home) = env_dir(&env_lookup, "NVM_HOME") {
        nvm_bases.push(nvm_home);
    }
    nvm_bases.push(appdata.join("nvm"));
    for nvm_base in nvm_bases {
        for version_dir in sorted_subdirectories_desc(&nvm_base) {
            candidates.push(version_dir.join("node.exe"));
        }
    }

    let mut fnm_bases = Vec::new();
    if let Some(fnm_dir) = env_dir(&env_lookup, "FNM_DIR") {
        fnm_bases.push(fnm_dir.join("node-versions"));
    }
    fnm_bases.push(appdata.join("fnm").join("node-versions"));
    fnm_bases.push(local_app_data.join("fnm").join("node-versions"));
    for fnm_base in fnm_bases {
        for version_dir in sorted_subdirectories_desc(&fnm_base) {
            candidates.push(version_dir.join("installation").join("node.exe"));
            candidates.push(version_dir.join("installation").join("bin").join("node.exe"));
        }
    }

    let mut volta_bases = Vec::new();
    if let Some(volta_home) = env_dir(&env_lookup, "VOLTA_HOME") {
        volta_bases.push(volta_home);
    }
    volta_bases.push(local_app_data.join("Volta"));
    volta_bases.push(home.join(".volta"));
    for volta in volta_bases {
        candidates.push(volta.join("bin").join("node.exe"));
        for version_dir in sorted_subdirectories_desc(&volta.join("tools").join("image").join("node"))
        {
            candidates.push(version_dir.join("node.exe"));
            candidates.push(version_dir.join("bin").join("node.exe"));
        }
    }

    let mut mise_bases = Vec::new();
    if let Some(mise_dir) = env_dir(&env_lookup, "MISE_DATA_DIR") {
        mise_bases.push(mise_dir.join("installs").join("node"));
    }
    mise_bases.push(local_app_data.join("mise").join("installs").join("node"));
    for mise_base in mise_bases {
        for version_dir in sorted_subdirectories_desc(&mise_base) {
            candidates.push(version_dir.join("node.exe"));
            candidates.push(version_dir.join("bin").join("node.exe"));
        }
    }

    let scoop = user_profile.join("scoop");
    candidates.push(scoop.join("shims").join("node.exe"));
    candidates.push(
        scoop
            .join("apps")
            .join("nodejs")
            .join("current")
            .join("node.exe"),
    );
    candidates.push(
        scoop
            .join("apps")
            .join("nodejs-lts")
            .join("current")
            .join("node.exe"),
    );

    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for path in candidates {
        push_unique_path(&mut unique, &mut seen, path);
    }
    unique
}

fn node_candidates_with_bin_dir(
    package_root: &Path,
    pi_bin_dir: Option<&Path>,
    config: &Value,
) -> Vec<PathBuf> {
    let home = platform::home_dir();
    let mut candidates = Vec::new();
    let node_name = if cfg!(target_os = "windows") {
        "node.exe"
    } else {
        "node"
    };
    if let Some(bin_dir) = pi_bin_dir {
        candidates.push(bin_dir.join(node_name));
    }
    candidates.extend(derive_node_candidates_from_package_root(
        package_root,
        node_name,
        cfg!(target_os = "windows"),
    ));
    if let Some(path) = configured_environment_path(config) {
        candidates.extend(env::split_paths(path).map(|dir| dir.join(node_name)));
    }
    if let Some(path) = env::var_os("PATH") {
        candidates.extend(env::split_paths(&path).map(|dir| dir.join(node_name)));
    }
    candidates.push(home.join(".local/bin").join(node_name));
    for pnpm_dir in pnpm_base_dirs() {
        candidates.push(pnpm_dir.join("bin").join(node_name));
        candidates.push(pnpm_dir.join(node_name));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin").join(node_name));
    candidates.push(PathBuf::from("/usr/local/bin").join(node_name));
    if let Some(volta_home) = env::var_os("VOLTA_HOME").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(volta_home).join("bin").join(node_name));
    }
    candidates.push(home.join(".volta/bin").join(node_name));

    let nvm = home.join(".nvm/versions/node");
    if let Ok(entries) = fs::read_dir(nvm) {
        let mut versions = entries
            .flatten()
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
        versions.sort();
        versions.reverse();
        for version in versions {
            candidates.push(version.join("bin").join(node_name));
        }
    }
    for fnm in [
        home.join(".local/share/fnm/node-versions"),
        home.join("Library/Application Support/fnm/node-versions"),
        home.join(".fnm/node-versions"),
    ] {
        if let Ok(entries) = fs::read_dir(fnm) {
            let mut versions = entries.flatten().map(|e| e.path()).collect::<Vec<_>>();
            versions.sort();
            versions.reverse();
            for version in versions {
                candidates.push(version.join("installation/bin").join(node_name));
            }
        }
    }
    for base in [
        home.join(".local/share/mise/installs/node"),
        home.join(".asdf/installs/nodejs"),
    ] {
        if let Ok(entries) = fs::read_dir(base) {
            let mut versions = entries.flatten().map(|e| e.path()).collect::<Vec<_>>();
            versions.sort();
            versions.reverse();
            for version in versions {
                candidates.push(version.join("bin").join(node_name));
            }
        }
    }

    #[cfg(target_os = "windows")]
    candidates.extend(windows_node_candidates_with_base(
        package_root,
        pi_bin_dir,
        &home,
        env_var_lookup,
    ));

    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

#[allow(dead_code)]
fn node_candidates(package_root: &Path, config: &Value) -> Vec<PathBuf> {
    node_candidates_with_bin_dir(package_root, None, config)
}

fn node_compatible(version: &str) -> bool {
    let parts = version
        .trim()
        .trim_start_matches('v')
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect::<Vec<_>>();
    matches!(parts.as_slice(), [major, minor, ..] if *major > 22 || (*major == 22 && *minor >= 19))
}

async fn inspect_node(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let output = platform::background_tokio_command(path)
        .args(["-p", "process.versions.node"])
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    node_compatible(&version).then_some(version)
}

async fn locate_pi(cfg: &Value) -> Result<PiLocation, String> {
    let configured_path = cfg
        .get("piBinaryPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|path| !path.is_empty());
    let mut candidates: Vec<PackageCandidate> = Vec::new();

    if let Some(path_str) = configured_path {
        let expanded = platform::expand_home(path_str);
        fs::canonicalize(&expanded).map_err(|error| {
            format!("Configured Pi Binary Path '{path_str}' is unavailable: {error}")
        })?;
        candidates.extend(resolve_pi_binary(&expanded));
    } else {
        for bin in which_pi_binaries(cfg).await {
            candidates.extend(resolve_pi_binary(&bin));
        }
        for bin in pi_binary_candidates(cfg) {
            if bin.exists() {
                candidates.extend(resolve_pi_binary(&bin));
            }
        }
        for root in package_candidates() {
            candidates.push(PackageCandidate {
                root,
                bin_dir: None,
            });
        }
        if let Some(npm_root) = global_manager_root("npm", cfg).await {
            let mut roots = Vec::new();
            push_node_modules_roots(&mut roots, &npm_root);
            for root in roots {
                candidates.push(PackageCandidate {
                    root,
                    bin_dir: None,
                });
            }
        }
        if let Some(pnpm_root) = global_manager_root("pnpm", cfg).await {
            let mut roots = Vec::new();
            push_node_modules_roots(&mut roots, &pnpm_root);
            push_node_modules_roots(&mut roots, &pnpm_root.join("node_modules"));
            if let Ok(entries) = fs::read_dir(&pnpm_root) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        push_node_modules_roots(&mut roots, &path.join("node_modules"));
                    }
                }
            }
            for root in roots {
                candidates.push(PackageCandidate {
                    root,
                    bin_dir: None,
                });
            }
        }
    }

    let mut seen = HashSet::new();
    for candidate in candidates {
        let Ok(root) = fs::canonicalize(&candidate.root) else {
            continue;
        };
        if !seen.insert(root.clone()) {
            continue;
        }
        let Some(manifest) = package_manifest(&root) else {
            continue;
        };
        let name = manifest
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !PI_PACKAGE_NAMES.contains(&name) {
            continue;
        }
        let Some(entry) = package_entry(&root, &manifest) else {
            continue;
        };
        if !entry.is_file() {
            continue;
        }
        for node in node_candidates_with_bin_dir(&root, candidate.bin_dir.as_deref(), cfg) {
            if let Some(node_version) = inspect_node(&node).await {
                return Ok(PiLocation {
                    version: manifest
                        .get("version")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown")
                        .to_string(),
                    package_entry: entry,
                    node_path: node,
                    node_version,
                });
            }
        }
    }
    if let Some(path) = configured_path {
        Err(format!(
            "Configured Pi Binary Path '{path}' does not resolve to a supported Pi Coding Agent installation with Node >=22.19."
        ))
    } else {
        Err("Pi Coding Agent or a compatible Node >=22.19 runtime was not found.".into())
    }
}

fn write_worker_source_to(path: &Path, content: &[u8]) -> Result<PathBuf, String> {
    if fs::read(path).ok().as_deref() != Some(content) {
        if let Err(error) = platform::atomic_write_bytes(path, content) {
            if fs::read(path).ok().as_deref() != Some(content) {
                return Err(error.to_string());
            }
        }
    }
    Ok(path.to_path_buf())
}

fn worker_path() -> Result<PathBuf, String> {
    let path = config::config_path()
        .with_file_name("runtime")
        .join("pi-worker.cjs");
    write_worker_source_to(&path, WORKER_SOURCE.as_bytes())
}

impl PiBridge {
    pub async fn initialize(cfg: &Value) -> Result<Self, String> {
        Self::initialize_with_handler(cfg, None).await
    }

    pub async fn initialize_with_handler(
        cfg: &Value,
        host_tool_handler: Option<HostToolHandler>,
    ) -> Result<Self, String> {
        let profile = crate::safety::SecurityProfile::parse(
            cfg.get("securityProfile")
                .and_then(Value::as_str)
                .unwrap_or("standard"),
        );
        Self::initialize_with_handler_and_safety(
            cfg,
            host_tool_handler,
            Arc::new(crate::safety::SafetyControl::new(profile)),
        )
        .await
    }

    pub async fn initialize_with_handler_and_safety(
        cfg: &Value,
        host_tool_handler: Option<HostToolHandler>,
        safety: Arc<crate::safety::SafetyControl>,
    ) -> Result<Self, String> {
        let location = locate_pi(cfg).await?;
        let initial_scope = security::FsScope::from_config(cfg, safety.is_unrestricted_power());
        let fs_root = fs::canonicalize(&initial_scope.primary_root)
            .map_err(|error| format!("Aura Filesystem Root is unavailable: {error}"))?;
        let mounted_folders = initial_scope.extra_mounts;
        let protect_sensitive_paths = initial_scope.protect_sensitive;
        let allow_model_tools = cfg
            .get("piAllowModelTools")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let codemode_mode = parse_codemode_mode(cfg);
        let shell_policy = cfg
            .get("shellPolicy")
            .and_then(Value::as_str)
            .unwrap_or("unrestricted")
            .to_string();
        let shell_allowlist = Arc::new(string_set(cfg.get("shellAllowlist")));
        let shell_denylist = Arc::new(string_set(cfg.get("shellDenylist")));
        let merge_sub_mcps = cfg
            .get("piMergeSubMcps")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let disabled_mcp_servers: HashSet<String> = string_set(cfg.get("piDisabledMcpServers"))
            .into_iter()
            .map(|item| item.trim().trim_start_matches("mcp__").to_string())
            .filter(|item| !item.is_empty())
            .collect();
        // Pi tools supersede Aura native core tools when Pi is enabled
        let core_tools: HashSet<String> = HashSet::new();
        let allow_skill_tools = cfg
            .get("piSkillsBridge")
            .and_then(Value::as_bool)
            .unwrap_or(true);

        let worker = worker_path()?;
        let mut command = platform::background_tokio_command(&location.node_path);
        command
            .arg(worker)
            .current_dir(&fs_root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(path) = configured_environment_path(cfg) {
            command.env("PATH", path);
        }
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        let stdin = child
            .stdin
            .take()
            .ok_or("Pi worker stdin is unavailable.")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("Pi worker stdout is unavailable.")?;
        let stderr = child.stderr.take();
        let worker_inner = Arc::new(WorkerInner {
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            pending: Mutex::new(HashMap::new()),
            policy: std::sync::RwLock::new(AuthorityPolicy {
                allowed_tools: HashSet::new(),
                merge_sub_mcps,
                disabled_mcp_servers: disabled_mcp_servers.clone(),
                core_tools: core_tools.clone(),
                allow_skill_tools,
                bridge_aura_config: true,
                allowed_mcp_prefixes: HashSet::new(),
                allow_model_tools,
                fs_root: fs_root.clone(),
                mounted_folders: mounted_folders.clone(),
                protect_sensitive_paths,
                shell_policy: shell_policy.clone(),
                shell_allowlist: (*shell_allowlist).clone(),
                shell_denylist: (*shell_denylist).clone(),
                safety: safety.clone(),
            }),
            host_tool_handler: host_tool_handler.clone(),
        });

        let pending = worker_inner.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Some(payload) = line.strip_prefix("AURA_IPC:") else {
                    continue;
                };
                let Ok(message) = serde_json::from_str::<Value>(payload) else {
                    continue;
                };
                match message.get("type").and_then(Value::as_str) {
                    Some("response") => {
                        let Some(id) = message.get("id").and_then(Value::as_str) else {
                            continue;
                        };
                        if let Some(sender) = pending.pending.lock().await.remove(id) {
                            let result = if message.get("ok").and_then(Value::as_bool) == Some(true)
                            {
                                Ok(message.get("result").cloned().unwrap_or(Value::Null))
                            } else {
                                Err(message
                                    .get("error")
                                    .and_then(Value::as_str)
                                    .unwrap_or("Pi worker request failed.")
                                    .to_string())
                            };
                            let _ = sender.send(result);
                        }
                    }
                    Some("authorizeToolCall") => {
                        let Some(id) = message
                            .get("id")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                        else {
                            continue;
                        };
                        let name = message
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let args = message.get("args").cloned().unwrap_or_else(|| json!({}));
                        let worker = pending.clone();
                        tokio::spawn(async move {
                            let decision = {
                                let policy = worker
                                    .policy
                                    .read()
                                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                                let res = authorize_tool_call(&policy, &name, &args);
                                if res.is_ok() {
                                    maybe_capture_pi_checkpoint(&policy.fs_scope(), &name, &args);
                                }
                                res
                            };
                            let response = match decision {
                                Ok(()) => json!({
                                    "type": "authorizeResponse",
                                    "id": id,
                                    "allowed": true,
                                    "reason": Value::Null,
                                }),
                                Err(reason) => json!({
                                    "type": "authorizeResponse",
                                    "id": id,
                                    "allowed": false,
                                    "reason": reason,
                                }),
                            };
                            if let Ok(line) = serde_json::to_string(&response) {
                                let mut stdin = worker.stdin.lock().await;
                                let _ = stdin.write_all(format!("{line}\n").as_bytes()).await;
                                let _ = stdin.flush().await;
                            }
                        });
                    }
                    Some("hostToolCall") => {
                        let Some(id) = message
                            .get("id")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                        else {
                            continue;
                        };
                        let name = message
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let args = message.get("args").cloned().unwrap_or_else(|| json!({}));
                        let worker = pending.clone();
                        tokio::spawn(async move {
                            let result = match worker.host_tool_handler.as_ref() {
                                Some(handler) => handler(name, args).await,
                                None => Err("Host tool handler is not configured.".to_string()),
                            };
                            let response = match result {
                                Ok(val) => json!({
                                    "type": "hostToolResponse",
                                    "id": id,
                                    "ok": true,
                                    "result": val,
                                }),
                                Err(error) => json!({
                                    "type": "hostToolResponse",
                                    "id": id,
                                    "ok": false,
                                    "error": error,
                                }),
                            };
                            if let Ok(line) = serde_json::to_string(&response) {
                                let mut stdin = worker.stdin.lock().await;
                                let _ = stdin.write_all(format!("{line}\n").as_bytes()).await;
                                let _ = stdin.flush().await;
                            }
                        });
                    }
                    _ => {}
                }
            }
            let drained: Vec<_> = pending
                .pending
                .lock()
                .await
                .drain()
                .map(|(_, sender)| sender)
                .collect();
            for sender in drained {
                let _ = sender.send(Err("Pi worker exited unexpectedly.".to_string()));
            }
        });
        if let Some(stderr) = stderr {
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if !line.trim().is_empty() && !is_ignorable_schema_format_warning(&line) {
                        eprintln!("Pi worker: {line}");
                    }
                }
            });
        }

        let mut core_vec = core_tools.iter().cloned().collect::<Vec<_>>();
        core_vec.sort();
        let mut disabled_mcp_vec = disabled_mcp_servers.iter().cloned().collect::<Vec<_>>();
        disabled_mcp_vec.sort();

        let result = Self::request_on(
            &worker_inner,
            "initialize",
            json!({
                "packageEntry": location.package_entry.to_string_lossy(),
                "cwd": fs_root.to_string_lossy(),
                "mergeSubMcps": merge_sub_mcps,
                "disabledMcpServers": disabled_mcp_vec,
                "coreTools": core_vec,
                "allowSkillTools": allow_skill_tools,
                "allowModelTools": allow_model_tools,
                "codemodeMode": codemode_mode,
                "authorizeViaHost": true,
                "bridgeAuraConfig": true,
            }),
            std::time::Duration::from_secs(120),
        )
        .await?;

        let configured = string_set(cfg.get("piTools"));
        let mcp_prefixes = extract_mcp_wildcard_prefixes(&configured);
        let mut tools = result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| serde_json::from_value::<PiTool>(value).ok())
            .filter(|tool| tool.name != "request_capabilities")
            .map(|mut tool| {
                tool.category = classify_tool(&tool.name).into();
                tool.uses_pi_default_model = uses_pi_default_model(&tool.name);
                tool
            })
            .collect::<Vec<_>>();
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        let mut skills = result
            .get("skills")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| serde_json::from_value::<PiSkill>(value).ok())
            .collect::<Vec<_>>();
        skills.sort_by(|a, b| a.name.cmp(&b.name));

        let effective_skill_bridge = allow_skill_tools && !skills.is_empty();
        let allowed = tools
            .iter()
            .filter(|tool| {
                tool.name != "codemode"
                    && tool.name != "aura_config"
                    && (configured.contains(&tool.name)
                        || core_tools.contains(&tool.name)
                        || (effective_skill_bridge
                            && matches!(tool.name.as_str(), "list_skills" | "read_skill"))
                        || matches_mcp_prefix(&tool.name, &mcp_prefixes))
                    && (allow_model_tools || !tool.uses_pi_default_model)
            })
            .map(|tool| tool.name.clone())
            .collect::<HashSet<_>>();

        {
            let mut policy = worker_inner
                .policy
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            policy.allowed_tools = allowed.clone();
            policy.allow_skill_tools = effective_skill_bridge;
            policy.allowed_mcp_prefixes = mcp_prefixes.clone();
        }

        let mut allowed_vec = allowed.iter().cloned().collect::<Vec<_>>();
        for prefix in &mcp_prefixes {
            allowed_vec.push(format!("{prefix}*"));
        }
        allowed_vec.sort();
        allowed_vec.dedup();

        let mut mcp_servers = result
            .get("mcpServers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| serde_json::from_value::<PiMcpServerSummary>(v).ok())
            .collect::<Vec<_>>();
        let mut initial_active: HashSet<String> = result
            .get("active")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect();

        if let Ok(policy_result) = Self::request_on(
            &worker_inner,
            "setPolicy",
            json!({
                "allowedTools": allowed_vec,
                "mergeSubMcps": merge_sub_mcps,
                "disabledMcpServers": disabled_mcp_vec,
                "coreTools": core_vec,
                "allowSkillTools": effective_skill_bridge,
                "allowModelTools": allow_model_tools,
                "codemodeMode": codemode_mode,
                "authorizeViaHost": true,
                "bridgeAuraConfig": true,
            }),
            std::time::Duration::from_secs(30),
        )
        .await
        {
            if let Some(active_arr) = policy_result.get("active").and_then(Value::as_array) {
                initial_active = active_arr
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect();
            }
            if let Some(updated_mcp) = policy_result.get("mcpServers").and_then(Value::as_array) {
                mcp_servers = updated_mcp
                    .iter()
                    .cloned()
                    .filter_map(|v| serde_json::from_value::<PiMcpServerSummary>(v).ok())
                    .collect();
            }
            if let Some(desc_map) = policy_result.get("descriptions").and_then(Value::as_object) {
                for tool in tools.iter_mut() {
                    if let Some(desc) = desc_map
                        .get(&tool.name)
                        .and_then(Value::as_str)
                        .filter(|text| !text.is_empty())
                    {
                        tool.description = desc.to_string();
                    }
                }
            } else if let Some(description) = policy_result
                .get("codemodeDescription")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
            {
                if let Some(codemode) = tools.iter_mut().find(|tool| tool.name == "codemode") {
                    codemode.description = description.to_string();
                }
            }
        }

        Ok(Self {
            inner: Arc::new(std::sync::RwLock::new(worker_inner)),
            respawn_lock: Arc::new(Mutex::new(())),
            active_cache: Arc::new(Mutex::new(initial_active)),
            init_config: Arc::new(cfg.clone()),
            host_tool_handler,
            version: location.version,
            node_version: location.node_version,
            tools: Arc::new(tools),
            skills: Arc::new(skills),
            mcp_servers: Arc::new(mcp_servers),
            allowed_tools: Arc::new(allowed),
            merge_sub_mcps,
            disabled_mcp_servers: Arc::new(disabled_mcp_servers),
            core_tools: Arc::new(core_tools),
            allow_skill_tools: effective_skill_bridge,
            allowed_mcp_prefixes: Arc::new(mcp_prefixes),
            codemode_mode,
            safety,
        })
    }

    fn current_worker(&self) -> Arc<WorkerInner> {
        self.inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    async fn ensure_worker_alive(&self) -> Result<Arc<WorkerInner>, String> {
        let worker = self.current_worker();
        let exited = worker
            .child
            .lock()
            .await
            .try_wait()
            .ok()
            .flatten()
            .is_some();
        if !exited {
            return Ok(worker);
        }

        let _guard = self.respawn_lock.lock().await;
        let current = self.current_worker();
        let still_exited = current
            .child
            .lock()
            .await
            .try_wait()
            .ok()
            .flatten()
            .is_some();
        if !still_exited {
            return Ok(current);
        }

        let rebuilt = Box::pin(Self::initialize_with_handler_and_safety(
            &self.init_config,
            self.host_tool_handler.clone(),
            self.safety.clone(),
        ))
        .await?;
        let fresh_worker = rebuilt.current_worker();
        let cached_active: Vec<String> = self
            .active_cache
            .lock()
            .await
            .iter()
            .cloned()
            .collect();
        if !cached_active.is_empty() {
            let _ = Self::request_on(
                &fresh_worker,
                "enableTools",
                json!({ "names": cached_active }),
                std::time::Duration::from_secs(15),
            )
            .await;
        }
        *self
            .inner
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = fresh_worker.clone();
        Ok(fresh_worker)
    }

    async fn send_cancel(worker: &Arc<WorkerInner>, id: &str) {
        if let Ok(line) = serde_json::to_string(&json!({
            "type": "cancel",
            "id": id,
        })) {
            let mut stdin = worker.stdin.lock().await;
            let _ = stdin.write_all(format!("{line}\n").as_bytes()).await;
            let _ = stdin.flush().await;
        }
    }

    async fn request_on(
        worker: &Arc<WorkerInner>,
        method: &str,
        params: Value,
        timeout: std::time::Duration,
    ) -> Result<Value, String> {
        Self::request_on_cancellable(worker, method, params, timeout, None).await
    }

    async fn request_on_cancellable(
        worker: &Arc<WorkerInner>,
        method: &str,
        params: Value,
        timeout: std::time::Duration,
        cancel: Option<&tokio_util::sync::CancellationToken>,
    ) -> Result<Value, String> {
        let id = Uuid::new_v4().to_string();
        let (sender, receiver) = oneshot::channel();
        worker.pending.lock().await.insert(id.clone(), sender);
        let line = serde_json::to_string(&json!({
            "type": "request",
            "id": id.clone(),
            "method": method,
            "params": params
        }))
        .map_err(|error| error.to_string())?;
        let write_result = async {
            let mut stdin = worker.stdin.lock().await;
            stdin
                .write_all(format!("{line}\n").as_bytes())
                .await
                .map_err(|error| error.to_string())?;
            stdin.flush().await.map_err(|error| error.to_string())
        }
        .await;
        if let Err(error) = write_result {
            worker.pending.lock().await.remove(&id);
            return Err(error);
        }
        let timed = tokio::time::timeout(timeout, receiver);
        let outcome = if let Some(ct) = cancel {
            tokio::select! {
                _ = ct.cancelled() => {
                    worker.pending.lock().await.remove(&id);
                    Self::send_cancel(worker, &id).await;
                    return Err(format!("Pi worker request '{method}' cancelled by client."));
                }
                res = timed => res,
            }
        } else {
            timed.await
        };
        match outcome {
            Ok(result) => result.map_err(|_| "Pi worker stopped before responding.".to_string())?,
            Err(_) => {
                worker.pending.lock().await.remove(&id);
                Self::send_cancel(worker, &id).await;
                Err(format!("Pi worker request '{method}' timed out."))
            }
        }
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let worker = self.ensure_worker_alive().await?;
        Self::request_on(&worker, method, params, std::time::Duration::from_secs(120)).await
    }

    pub fn codemode_mode(&self) -> &str {
        &self.codemode_mode
    }

    pub fn codemode_tool(&self) -> Option<PiTool> {
        self.tools
            .iter()
            .find(|tool| tool.name == "codemode")
            .cloned()
    }

    pub fn is_mcp_tool_allowed(&self, name: &str) -> bool {
        let Some(rest) = name.strip_prefix("mcp__") else {
            return false;
        };
        let Some((server, _)) = rest.split_once("__") else {
            return false;
        };
        if self.disabled_mcp_servers.contains(server) {
            return false;
        }
        self.merge_sub_mcps
            || self.allowed_tools.contains(name)
            || matches_mcp_prefix(name, &self.allowed_mcp_prefixes)
    }

    pub fn is_tool_allowed(&self, name: &str) -> bool {
        if name == "codemode" || name == "aura_config" {
            return false;
        }
        if name.starts_with("mcp__") {
            return self.is_mcp_tool_allowed(name);
        }
        self.allowed_tools.contains(name)
            || self.core_tools.contains(name)
            || (self.allow_skill_tools && matches!(name, "list_skills" | "read_skill"))
    }

    pub fn mcp_instructions_appendix(&self) -> Option<String> {
        let enabled_servers: Vec<_> = self.mcp_servers.iter().filter(|s| s.enabled).collect();
        if enabled_servers.is_empty() {
            return None;
        }
        let mut lines = vec![
            "Connected Pi MCP namespaces (available directly in `codemode` via `tools.<tool>(...)`; inspect with `describeNamespace('<ns>')` or `searchTools('', { namespace: '<ns>' })`):"
                .to_string(),
        ];
        for item in enabled_servers {
            let count_label = if item.tool_count == 1 {
                "1 tool".to_string()
            } else {
                format!("{} tools", item.tool_count)
            };
            if item.summary.is_empty() {
                lines.push(format!("- `{}` ({count_label})", item.namespace));
            } else {
                lines.push(format!(
                    "- `{}` ({count_label}): {}",
                    item.namespace, item.summary
                ));
            }
        }
        Some(lines.join("\n"))
    }

    pub fn allowed_tool_count(&self) -> usize {
        self.allowed_tools.len()
    }

    pub fn allowed_tool(&self, name: &str) -> Option<PiTool> {
        if !self.is_tool_allowed(name) {
            return None;
        }
        self.tools.iter().find(|tool| tool.name == name).cloned()
    }

    pub async fn active_tool_names(&self) -> Result<HashSet<String>, String> {
        let result = self.request("getActiveTools", json!({})).await?;
        Ok(result
            .get("active")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|name| self.is_tool_allowed(*name))
            .map(ToOwned::to_owned)
            .collect())
    }

    pub async fn visible_tools(&self) -> Result<Vec<PiTool>, String> {
        let active = self.active_tool_names().await?;
        Ok(self
            .tools
            .iter()
            .filter(|tool| active.contains(&tool.name))
            .cloned()
            .collect())
    }

    pub async fn enable_tools(
        &self,
        requested_names: &[String],
    ) -> Result<PiToolActivation, String> {
        let known = self
            .tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<HashSet<_>>();
        let mut seen = HashSet::new();
        let mut allowed = Vec::new();
        let mut activation = PiToolActivation::default();

        for raw_name in requested_names {
            let name = raw_name.trim();
            if name.is_empty() || !seen.insert(name.to_string()) {
                continue;
            }
            if !known.contains(name) && !matches_mcp_prefix(name, &self.allowed_mcp_prefixes) {
                activation.unknown.push(name.to_string());
            } else if !self.is_tool_allowed(name) {
                activation.blocked.push(name.to_string());
            } else {
                allowed.push(name.to_string());
            }
        }

        if allowed.is_empty() {
            return Ok(activation);
        }

        let result = self
            .request("enableTools", json!({"names": allowed}))
            .await?;
        let strings = |key: &str| {
            result
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        };
        activation.enabled = strings("enabled");
        activation.already_active = strings("alreadyActive");
        activation.unknown.extend(strings("unknown"));
        if !activation.enabled.is_empty() || !activation.already_active.is_empty() {
            let mut cache = self.active_cache.lock().await;
            for item in activation.enabled.iter().chain(activation.already_active.iter()) {
                cache.insert(item.clone());
            }
        }
        Ok(activation)
    }

    #[cfg(test)]
    pub async fn execute(&self, name: &str, args: Value) -> Result<Value, String> {
        self.execute_cancellable(name, args, None).await
    }

    pub async fn execute_cancellable(
        &self,
        name: &str,
        args: Value,
        cancel: Option<&tokio_util::sync::CancellationToken>,
    ) -> Result<Value, String> {
        let is_codemode = name == "codemode"
            && self.codemode_mode != "off"
            && self.codemode_tool().is_some();
        if !is_codemode && !self.is_tool_allowed(name) {
            return Err(format!(
                "Capability '{name}' is not enabled in Aura Settings."
            ));
        }
        self.validate_authority(name, &args)?;
        {
            let worker = self.current_worker();
            let policy = worker
                .policy
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            maybe_capture_pi_checkpoint(&policy.fs_scope(), name, &args);
        }
        let mut payload = json!({"name": name, "args": args});
        if is_codemode {
            payload["directExecute"] = json!(true);
        }
        let worker = self.ensure_worker_alive().await?;
        Self::request_on_cancellable(
            &worker,
            "execute",
            payload,
            std::time::Duration::from_secs(120),
            cancel,
        )
        .await
    }

    pub fn sync_sandbox_config(&self, cfg: &Value) {
        let worker = self.current_worker();
        let mut policy = worker
            .policy
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let scope = security::FsScope::from_config(cfg, policy.safety.is_unrestricted_power());
        if let Ok(canon) = fs::canonicalize(&scope.primary_root) {
            policy.fs_root = canon;
        }
        policy.mounted_folders = scope.extra_mounts;
        policy.protect_sensitive_paths = scope.protect_sensitive;
        if let Some(shell_policy) = cfg.get("shellPolicy").and_then(Value::as_str) {
            policy.shell_policy = shell_policy.to_string();
        }
        policy.shell_allowlist = string_set(cfg.get("shellAllowlist"));
        policy.shell_denylist = string_set(cfg.get("shellDenylist"));
    }

    fn validate_authority(&self, name: &str, args: &Value) -> Result<(), String> {
        let worker = self.current_worker();
        let policy = worker
            .policy
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let scope = policy.fs_scope();
        let effective_shell_policy = policy.safety.effective_shell_policy(&policy.shell_policy);
        validate_tool_authority(
            &scope,
            effective_shell_policy,
            &policy.shell_allowlist,
            &policy.shell_denylist,
            name,
            args,
        )
    }

    pub fn read_skill(&self, name: &str, relative: &str) -> Result<String, String> {
        let skill = self
            .skills
            .iter()
            .find(|skill| skill.name == name)
            .ok_or_else(|| format!("Unknown Pi skill '{name}'."))?;
        let base = fs::canonicalize(&skill.base_dir).map_err(|error| error.to_string())?;
        let requested = if relative.trim().is_empty() {
            "SKILL.md"
        } else {
            relative.trim()
        };
        let raw = Path::new(requested);
        if raw.is_absolute() {
            return Err("Skill file path must be relative to the Skill directory.".into());
        }
        let target = path_clean::PathClean::clean(&base.join(raw));
        if !target.starts_with(&base) {
            return Err("Access denied: Skill path escapes the Skill directory.".into());
        }
        let real =
            fs::canonicalize(target).map_err(|_| format!("Skill file not found: {requested}"))?;
        if !real.starts_with(&base) {
            return Err("Access denied: Skill file resolves outside the Skill directory.".into());
        }
        fs::read_to_string(real).map_err(|error| error.to_string())
    }

    pub async fn shutdown(&self) {
        let worker = self.current_worker();
        let _ = Self::request_on(
            &worker,
            "shutdown",
            json!({}),
            std::time::Duration::from_secs(3),
        )
        .await;
        let mut child = worker.child.lock().await;
        if child.try_wait().ok().flatten().is_none() {
            let _ = tokio::time::timeout(std::time::Duration::from_millis(500), child.wait()).await;
        }
        if child.try_wait().ok().flatten().is_none() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }
}

fn has_glob_meta(component: &str) -> bool {
    component.contains(['*', '?', '[', ']', '{', '}'])
}

fn validate_scoped_path_or_glob(
    scope: &security::FsScope,
    raw: &str,
    write: bool,
) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if scope.unrestricted {
        return Ok(());
    }
    let normalized = security::normalize_scoped_target(scope, Path::new(trimmed))?;
    let mut prefix = PathBuf::new();
    let mut saw_glob = false;
    for comp in normalized.components() {
        let comp_str = comp.as_os_str().to_string_lossy();
        if !saw_glob && has_glob_meta(&comp_str) {
            saw_glob = true;
        }
        if saw_glob {
            if matches!(comp, std::path::Component::ParentDir) {
                return Err(
                    "Access denied: Path resolves outside the configured Filesystem Root and Mounted Folders.".into(),
                );
            }
        } else {
            prefix.push(comp.as_os_str());
        }
    }
    let check_target = if !saw_glob {
        normalized
    } else if prefix.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        prefix
    };
    if write {
        security::resolve_scoped_write_path(scope, &check_target)?;
    } else if fs::symlink_metadata(&check_target).is_ok() {
        security::resolve_scoped_read_path(scope, &check_target)?;
    } else {
        // Non-existent glob prefix or relative path: validate containment cleanly.
        let mut read_scope = scope.clone();
        // Allow read-only mounts for read/search globs
        for m in &mut read_scope.extra_mounts {
            m.read_only = false;
        }
        security::resolve_scoped_write_path(&read_scope, &check_target)?;
    }
    Ok(())
}

fn validate_optional_str_field(
    scope: &security::FsScope,
    args: &Value,
    field: &str,
    write: bool,
) -> Result<(), String> {
    if let Some(val) = args.get(field) {
        if !val.is_null() {
            let text = val
                .as_str()
                .ok_or_else(|| format!("Tool '{field}' argument must be a string."))?;
            validate_scoped_path_or_glob(scope, text, write)?;
        }
    }
    Ok(())
}

fn validate_optional_str_array_field(
    scope: &security::FsScope,
    args: &Value,
    field: &str,
    write: bool,
) -> Result<(), String> {
    if let Some(val) = args.get(field) {
        if !val.is_null() {
            let items = val
                .as_array()
                .ok_or_else(|| format!("Tool '{field}' argument must be an array of strings."))?;
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| format!("Tool '{field}' entries must be strings."))?;
                validate_scoped_path_or_glob(scope, text, write)?;
            }
        }
    }
    Ok(())
}

fn maybe_capture_pi_checkpoint(scope: &security::FsScope, name: &str, args: &Value) {
    if !matches!(
        name,
        "write" | "write_file" | "edit" | "replace" | "replace_match" | "insert"
    ) {
        return;
    }
    let Some(raw) = args
        .get("path")
        .or_else(|| args.get("file"))
        .or_else(|| args.get("filePath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    if let Ok(resolved) = security::resolve_scoped_write_path(scope, Path::new(raw)) {
        if resolved.is_file() {
            let _ = crate::checkpoint::capture_before_edit(name, &resolved);
        }
    }
}

fn uses_model_in_call(name: &str, args: &Value) -> bool {
    if uses_pi_default_model(name) {
        return true;
    }
    let non_empty = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    };
    if matches!(name, "web_search" | "mcp__pi_web_access__web_search") {
        if non_empty("model")
            || matches!(
                args.get("workflow").and_then(Value::as_str),
                Some("auto-summary" | "summary-review")
            )
        {
            return true;
        }
    }
    if matches!(name, "fetch_content" | "mcp__pi_web_access__fetch_content") {
        if args.get("mode").and_then(Value::as_str) == Some("answer")
            || non_empty("model")
            || non_empty("answerModel")
        {
            return true;
        }
    }
    false
}

fn validate_tool_authority(
    scope: &security::FsScope,
    shell_policy: &str,
    shell_allowlist: &HashSet<String>,
    shell_denylist: &HashSet<String>,
    name: &str,
    args: &Value,
) -> Result<(), String> {
    if matches!(
        name,
        "read"
            | "read_file"
            | "edit"
            | "write"
            | "write_file"
            | "replace"
            | "replace_match"
            | "insert"
            | "grep"
            | "find"
            | "ls"
    ) {
        let is_write = matches!(
            name,
            "write" | "write_file" | "edit" | "replace" | "replace_match" | "insert"
        );
        if let Some(raw_path) = args.get("path") {
            if !raw_path.is_null() {
                let path = raw_path
                    .as_str()
                    .ok_or_else(|| "Tool 'path' argument must be a string.".to_string())?;
                let target = Path::new(path);
                if is_write {
                    security::resolve_scoped_write_path(scope, target)?;
                } else if has_glob_meta(path) {
                    validate_scoped_path_or_glob(scope, path, false)?;
                } else {
                    security::resolve_scoped_read_path(scope, target)?;
                }
            }
        }
    }
    if matches!(
        name,
        "ffgrep"
            | "fffind"
            | "outline"
            | "undo_last_change"
            | "module_report"
            | "read_symbol"
            | "read_enclosing"
            | "effective_config"
            | "lens_diagnostics"
            | "lens_diagnostic_mark"
            | "lsp_navigation"
            | "ast_grep_search"
            | "ast_grep_replace"
            | "ast_grep_outline"
            | "symbol_search"
    ) {
        let is_write = matches!(name, "ast_grep_replace" | "undo_last_change");
        for key in ["path", "file", "filePath", "newFilePath", "analysisRoot"] {
            validate_optional_str_field(scope, args, key, is_write)?;
        }
        validate_optional_str_array_field(scope, args, "paths", is_write)?;
    }
    if name.starts_with("mcp__cua_driver__") {
        for key in ["screenshot_out_file", "debug_image_out", "output_dir"] {
            validate_optional_str_field(scope, args, key, true)?;
        }
        validate_optional_str_array_field(scope, args, "files", false)?;
    }
    if matches!(name, "bash" | "powershell" | "execute_shell") {
        let command = args
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default();
        security::validate_shell_policy(command, shell_policy, shell_allowlist, shell_denylist)?;
    }
    Ok(())
}

fn extract_mcp_wildcard_prefixes(entries: &HashSet<String>) -> HashSet<String> {
    entries
        .iter()
        .filter_map(|entry| {
            let trimmed = entry.trim();
            if trimmed.starts_with("mcp__") && trimmed.ends_with("__*") && trimmed.len() > 8 {
                Some(trimmed[..trimmed.len() - 1].to_string())
            } else {
                None
            }
        })
        .collect()
}

fn matches_mcp_prefix(name: &str, prefixes: &HashSet<String>) -> bool {
    prefixes.iter().any(|prefix| name.starts_with(prefix))
}

fn authorize_tool_call(policy: &AuthorityPolicy, name: &str, args: &Value) -> Result<(), String> {
    if name == "codemode" {
        return Err("Nested codemode calls are not allowed.".into());
    }
    policy.safety.check_tool_call(name, args)?;
    let bridged_allowed = policy.core_tools.contains(name)
        || (policy.bridge_aura_config && name == "aura_config")
        || (policy.allow_skill_tools && matches!(name, "list_skills" | "read_skill"));
    let mcp_allowed = if let Some(rest) = name.strip_prefix("mcp__") {
        if let Some((server, _)) = rest.split_once("__") {
            !policy.disabled_mcp_servers.contains(server)
                && (policy.merge_sub_mcps
                    || policy.allowed_tools.contains(name)
                    || matches_mcp_prefix(name, &policy.allowed_mcp_prefixes))
        } else {
            false
        }
    } else {
        false
    };
    if !bridged_allowed && !mcp_allowed && !policy.allowed_tools.contains(name) {
        return Err(format!(
            "Capability '{name}' is not enabled in Aura Settings."
        ));
    }
    if !policy.allow_model_tools && uses_model_in_call(name, args) {
        return Err(format!(
            "Capability '{name}' requires piAllowModelTools in Aura Settings."
        ));
    }
    let scope = policy.fs_scope();
    let effective_shell_policy = policy.safety.effective_shell_policy(&policy.shell_policy);
    validate_tool_authority(
        &scope,
        effective_shell_policy,
        &policy.shell_allowlist,
        &policy.shell_denylist,
        name,
        args,
    )
}

fn string_set(value: Option<&Value>) -> HashSet<String> {
    value
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn classify_tool(name: &str) -> &'static str {
    if name == "codemode" {
        "codemode"
    } else if name == "subagent" {
        "pi-model"
    } else if name.starts_with("gpt_") {
        "external-model"
    } else if matches!(
        name,
        "web_search" | "source_check" | "fetch_content" | "get_search_content"
    ) {
        "network"
    } else if matches!(
        name,
        "mcp"
            | "mcpScript"
            | "list_mcp_resources"
            | "list_mcp_resource_templates"
            | "read_mcp_resource"
    ) || name.starts_with("mcp__")
    {
        "mcp"
    } else {
        "tool"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::process::Command;

    #[test]
    fn ignores_only_unsigned_integer_schema_format_noise() {
        assert!(is_ignorable_schema_format_warning(
            "unknown format \"uint64\" ignored in schema at path \"#/anyOf/0/properties/elapsed_ms\""
        ));
        assert!(is_ignorable_schema_format_warning(
            "unknown format \"uint32\" ignored in schema at path \"#/properties/count\""
        ));
        assert!(!is_ignorable_schema_format_warning(
            "unknown format \"email\" ignored in schema at path \"#/properties/address\""
        ));
        assert!(!is_ignorable_schema_format_warning(
            "extension failed to load"
        ));
    }

    #[tokio::test]
    async fn configured_pi_path_fails_closed_when_missing() {
        let cfg = json!({"piBinaryPath": "/definitely/missing/aura-pi"});
        let error = match locate_pi(&cfg).await {
            Ok(_) => panic!("configured Pi path must not fall back to auto-detection"),
            Err(error) => error,
        };
        assert!(error.contains("Configured Pi Binary Path"));
    }

    #[tokio::test]
    async fn worker_binds_extensions_before_snapshot_and_emits_shutdown() {
        let node_available = Command::new("node")
            .arg("--version")
            .output()
            .await
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !node_available {
            eprintln!("Skipping pi-worker lifecycle test because node is unavailable.");
            return;
        }

        let temp_dir = env::temp_dir().join(format!("aura-pi-worker-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_dir).expect("create pi-worker test directory");
        let worker = temp_dir.join("pi-worker.cjs");
        let sdk = temp_dir.join("fake-sdk.mjs");
        fs::write(&worker, WORKER_SOURCE).expect("write pi-worker fixture");
        fs::write(
            &sdk,
            r#"
export const SessionManager = {
  inMemory(cwd) { return { cwd }; }
};

export async function createAgentSession() {
  const tools = new Map();
  let active = [];
  const session = {
    async bindExtensions() {
      tools.set('deferred_tool', {
        name: 'deferred_tool',
        description: 'registered during session_start',
        parameters: { type: 'object', properties: {} }
      });
    },
    getAllTools() {
      return [...tools.values()].map(tool => ({
        name: tool.name,
        description: tool.description,
        sourceInfo: { source: 'fixture' }
      }));
    },
    getToolDefinition(name) { return tools.get(name); },
    resourceLoader: { getSkills() { return { skills: [] }; } },
    setActiveToolsByName(names) { active = [...names]; },
    getActiveToolNames() { return [...active]; },
    extensionRunner: {
      hasHandlers(name) { return name === 'session_shutdown'; },
      async emit(event) {
        if (event.type === 'session_shutdown') {
          process.stdout.write('FIXTURE_SESSION_SHUTDOWN\n');
        }
      }
    },
    dispose() {}
  };
  return { session };
}
"#,
        )
        .expect("write fake Pi SDK");

        let mut child = Command::new("node")
            .arg(&worker)
            .current_dir(&temp_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("spawn pi-worker lifecycle fixture");
        let mut stdin = child.stdin.take().expect("worker stdin");
        let stdout = child.stdout.take().expect("worker stdout");
        let mut lines = BufReader::new(stdout).lines();

        let init = json!({
            "type": "request",
            "id": "init",
            "method": "initialize",
            "params": {
                "packageEntry": sdk.to_string_lossy(),
                "cwd": temp_dir.to_string_lossy()
            }
        });
        stdin
            .write_all(format!("{init}\n").as_bytes())
            .await
            .expect("send worker initialize");
        stdin.flush().await.expect("flush worker initialize");

        let init_response = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let line = lines
                    .next_line()
                    .await
                    .expect("read worker initialize line")
                    .expect("worker exited before initialize response");
                let Some(payload) = line.strip_prefix("AURA_IPC:") else {
                    continue;
                };
                let message: Value = serde_json::from_str(payload).expect("parse worker response");
                if message.get("type").and_then(Value::as_str) == Some("response")
                    && message.get("id").and_then(Value::as_str) == Some("init")
                {
                    break message;
                }
            }
        })
        .await
        .expect("worker initialize timed out");
        assert_eq!(init_response.get("ok").and_then(Value::as_bool), Some(true));
        let discovered = init_response
            .pointer("/result/tools")
            .and_then(Value::as_array)
            .expect("worker initialize tools");
        assert!(
            discovered
                .iter()
                .any(|tool| tool.get("name").and_then(Value::as_str) == Some("deferred_tool")),
            "Aura must bind extensions before snapshotting getAllTools()"
        );

        let shutdown = json!({
            "type": "request",
            "id": "shutdown",
            "method": "shutdown",
            "params": {}
        });
        stdin
            .write_all(format!("{shutdown}\n").as_bytes())
            .await
            .expect("send worker shutdown");
        stdin.flush().await.expect("flush worker shutdown");

        let saw_shutdown_event = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let mut saw_event = false;
            while let Some(line) = lines.next_line().await.expect("read worker shutdown line") {
                if line == "FIXTURE_SESSION_SHUTDOWN" {
                    saw_event = true;
                }
            }
            saw_event
        })
        .await
        .expect("worker shutdown timed out");
        assert!(
            saw_shutdown_event,
            "Aura must emit session_shutdown before disposing a bound Pi session"
        );

        let status = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait())
            .await
            .expect("worker exit timed out")
            .expect("wait for worker exit");
        assert!(
            status.success(),
            "worker should exit cleanly after shutdown"
        );
        let _ = fs::remove_dir_all(temp_dir);
    }

    #[test]
    fn classify_tool_recognizes_codemode_and_mcp_resources() {
        assert_eq!(classify_tool("codemode"), "codemode");
        assert_eq!(classify_tool("subagent"), "pi-model");
        assert_eq!(classify_tool("list_mcp_resources"), "mcp");
        assert_eq!(classify_tool("list_mcp_resource_templates"), "mcp");
        assert_eq!(classify_tool("read_mcp_resource"), "mcp");
        assert_eq!(classify_tool("mcp__docs__search"), "mcp");
        assert_eq!(classify_tool("read"), "tool");
    }

    #[test]
    fn parse_codemode_mode_defaults_to_hybrid_and_accepts_valid_modes() {
        assert_eq!(parse_codemode_mode(&json!({})), "hybrid");
        assert_eq!(
            parse_codemode_mode(&json!({"piCodemodeMode": "invalid"})),
            "hybrid"
        );
        assert_eq!(parse_codemode_mode(&json!({"piCodemodeMode": "off"})), "hybrid");
        assert_eq!(
            parse_codemode_mode(&json!({"piCodemodeMode": "hybrid"})),
            "hybrid"
        );
        assert_eq!(
            parse_codemode_mode(&json!({"piCodemodeMode": "only"})),
            "only"
        );
    }

    #[test]
    fn shim_and_pnpm_hashed_layout_discovery() {
        let base = env::temp_dir().join(format!("aura-pnpm-shim-{}", Uuid::new_v4()));
        let pkg_root = base.join(
            "global/v11/deadbeef/node_modules/@earendil-works/pi-coding-agent",
        );
        let cli_js = pkg_root.join("dist/bundle/cli.js");
        let index_js = pkg_root.join("dist/index.js");
        let bin_dir = base.join("bin");
        let shim_path = bin_dir.join("pi");

        fs::create_dir_all(cli_js.parent().expect("cli parent")).expect("create bundle dir");
        fs::create_dir_all(&bin_dir).expect("create bin dir");
        fs::write(
            pkg_root.join("package.json"),
            json!({
                "name": "@earendil-works/pi-coding-agent",
                "version": "1.5.2",
                "exports": { ".": { "import": "./dist/index.js" } }
            })
            .to_string(),
        )
        .expect("write package.json");
        fs::write(&cli_js, "// cli").expect("write cli.js");
        fs::write(&index_js, "export {};").expect("write index.js");
        fs::write(
            &shim_path,
            format!(
                "#!/bin/sh\nexec node \"$basedir_abs\"/'../global/v11/deadbeef/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js' \"$@\"\n# cmd-shim-target={}\n",
                cli_js.display()
            ),
        )
        .expect("write shim");

        let resolved = resolve_pi_binary(&shim_path);
        assert!(
            resolved
                .iter()
                .any(|c| fs::canonicalize(&c.root).ok() == fs::canonicalize(&pkg_root).ok()
                    && c.bin_dir.as_deref() == Some(bin_dir.as_path())),
            "should resolve package root and bin_dir from pnpm shim"
        );

        let mut hashed_roots = Vec::new();
        collect_pnpm_global_roots(&base, &mut hashed_roots);
        assert!(
            hashed_roots.iter().any(|root| root == &pkg_root),
            "should discover pnpm v10/v11 hashed global layout"
        );

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn authorize_tool_call_enforces_allowlist_model_gate_fs_and_shell() {
        let base = env::temp_dir().join(format!("aura-authz-{}", Uuid::new_v4()));
        let root = base.join("root");
        fs::create_dir_all(&root).expect("root");
        fs::write(root.join("ok.txt"), "hello").expect("ok file");
        let canon_root = fs::canonicalize(&root).expect("canon root");

        let policy = AuthorityPolicy {
            allowed_tools: HashSet::from([
                "read".to_string(),
                "bash".to_string(),
                "subagent".to_string(),
                "ffgrep".to_string(),
                "ast_grep_replace".to_string(),
                "lsp_navigation".to_string(),
                "fetch_content".to_string(),
                "web_search".to_string(),
            ]),
            merge_sub_mcps: false,
            disabled_mcp_servers: HashSet::new(),
            core_tools: HashSet::new(),
            allow_skill_tools: true,
            bridge_aura_config: true,
            allowed_mcp_prefixes: extract_mcp_wildcard_prefixes(&HashSet::from([
                "mcp__cua_driver__*".to_string(),
            ])),
            allow_model_tools: false,
            fs_root: canon_root.clone(),
            mounted_folders: Vec::new(),
            protect_sensitive_paths: false,
            shell_policy: "denylist".to_string(),
            shell_allowlist: HashSet::new(),
            shell_denylist: HashSet::from(["rm".to_string()]),
            safety: Arc::new(crate::safety::SafetyControl::new(
                crate::safety::SecurityProfile::Standard,
            )),
        };

        assert!(authorize_tool_call(&policy, "codemode", &json!({})).is_err());
        assert!(authorize_tool_call(&policy, "aura_config", &json!({"action": "tree"})).is_ok());
        assert!(authorize_tool_call(&policy, "mcp__secret__ping", &json!({})).is_err());
        assert!(authorize_tool_call(&policy, "mcp__cua_driver__health_report", &json!({})).is_ok());
        assert!(authorize_tool_call(&policy, "list_skills", &json!({})).is_ok());
        assert!(authorize_tool_call(&policy, "ffgrep", &json!({"path": "*.txt", "pattern": "hello"})).is_ok());
        assert!(authorize_tool_call(&policy, "ffgrep", &json!({"path": "/etc/**/*.conf", "pattern": "x"})).is_err());
        assert!(authorize_tool_call(&policy, "ast_grep_replace", &json!({"paths": ["/tmp/escape.rs"]})).is_err());
        assert!(authorize_tool_call(&policy, "lsp_navigation", &json!({"newFilePath": "~/../outside.rs"})).is_err());
        assert!(authorize_tool_call(&policy, "mcp__cua_driver__get_window_state", &json!({"screenshot_out_file": "/tmp/leak.png"})).is_err());
        assert!(authorize_tool_call(&policy, "fetch_content", &json!({"url": "https://example.com", "mode": "readable"})).is_ok());
        assert!(authorize_tool_call(&policy, "fetch_content", &json!({"url": "https://example.com", "mode": "answer"})).is_err());
        assert!(authorize_tool_call(&policy, "web_search", &json!({"query": "rust", "workflow": "auto-summary"})).is_err());
        assert!(authorize_tool_call(&policy, "subagent", &json!({})).is_err());
        assert!(authorize_tool_call(&policy, "read", &json!({"path": "ok.txt"})).is_ok());
        assert!(authorize_tool_call(&policy, "read", &json!({"path": "@/tmp/x"})).is_err());
        assert!(authorize_tool_call(&policy, "read", &json!({"path": "file:///tmp/x"})).is_err());
        assert!(
            authorize_tool_call(&policy, "bash", &json!({"command": "env /bin/rm -rf"}))
                .is_err()
        );
        assert!(authorize_tool_call(&policy, "bash", &json!({"command": "echo ok"})).is_ok());

        let model_policy = AuthorityPolicy {
            allow_model_tools: true,
            ..policy
        };
        assert!(authorize_tool_call(&model_policy, "subagent", &json!({})).is_ok());

        let _ = fs::remove_dir_all(base);
    }

    #[tokio::test]
    async fn bridge_codemode_reverse_ipc_and_policy_filtering_e2e() {
        let node_available = Command::new("node")
            .arg("--version")
            .output()
            .await
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !node_available {
            eprintln!("Skipping codemode e2e test because node is unavailable.");
            return;
        }

        let base = env::temp_dir().join(format!("aura-codemode-e2e-{}", Uuid::new_v4()));
        let fs_root = base.join("workspace");
        let pkg_root = base.join("global/v11/hash/node_modules/@earendil-works/pi-coding-agent");
        let bin_dir = base.join("bin");
        let shim_path = bin_dir.join("pi");
        let cli_js = pkg_root.join("dist/bundle/cli.js");
        let index_js = pkg_root.join("dist/index.js");

        fs::create_dir_all(&fs_root).expect("fs_root");
        fs::write(fs_root.join("inside.txt"), "hello-aura").expect("inside.txt");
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
  constructor(opts) {
    this.extensionFactories = opts.extensionFactories || [];
  }
  async reload() {}
  getSkills() { return { skills: [] }; }
}

export function createCodemodeExtension(opts = {}) {
  return (pi) => {
    pi.registerTool({
      name: 'codemode',
      description: 'base codemode',
      parameters: { type: 'object', properties: { tool: { type: 'string' }, args: { type: 'object' } } },
      exposure: 'model-only',
      defaultActive: false,
      prepareLoadout(loadout) {
        const names = loadout.callable.map(t => t.name).sort().join(',');
        return {
          descriptions: {
            codemode: `dynamic-codemode mode=${opts.mode} models=${opts.models} callable=[${names}]`
          }
        };
      },
      async execute(toolCallId, params, _signal, _onUpdate, ctx) {
        const callable = ctx.tools.map(t => t.name);
        if (!callable.includes(params.tool)) {
          return { content: [{ type: 'text', text: `not-callable:${params.tool}` }], isError: true };
        }
        const outcome = await ctx.executeTool(params.tool, params.args || {});
        return {
          content: outcome.result?.content || [],
          isError: outcome.isError
        };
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

  const mkTool = (name, exposure = 'direct') => ({
    name,
    description: `${name} tool`,
    parameters: { type: 'object', properties: {} },
    exposure,
    async execute(_id, args) {
      return { content: [{ type: 'text', text: `ran:${name}:${JSON.stringify(args)}` }], details: {} };
    }
  });

  for (const t of [
    mkTool('read', 'direct'),
    mkTool('bash', 'direct'),
    mkTool('subagent', 'direct'),
    mkTool('mcp__secret__ping', 'codemode')
  ]) {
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
    async emit() {},
    createToolContext(callId) {
      return {
        get tools() { return session._getCallableTools(); },
        async executeTool(name, args) {
          if (!session._findLastAssistantMessage()) {
            return { result: { content: [{ type: 'text', text: 'No assistant message issued this call' }] }, isError: true };
          }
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
    async bindExtensions() {},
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

        let cfg = json!({
            "piBinaryPath": shim_path,
            "fsRoot": fs_root,
            "piTools": ["read", "bash", "subagent"],
            "piAllowModelTools": false,
            "piCodemodeMode": "only",
            "shellPolicy": "denylist",
            "shellDenylist": ["rm"]
        });

        let bridge = PiBridge::initialize(&cfg)
            .await
            .expect("bridge initialize should succeed");

        assert_eq!(bridge.codemode_mode(), "only");
        assert!(
            bridge
                .visible_tools()
                .await
                .expect("visible tools")
                .is_empty(),
            "visible_tools must start empty"
        );

        let cm = bridge.codemode_tool().expect("codemode tool present");
        assert_eq!(cm.category, "codemode");
        assert!(!cm.uses_pi_default_model);
        assert!(cm.description.contains("mode=only"));
        assert!(cm.description.contains("models=false"));
        assert!(cm.description.contains("callable=[bash,read]"));
        assert!(!cm.description.contains("mcp__secret__ping"));
        assert!(!cm.description.contains("subagent"));

        let ok_res = bridge
            .execute("codemode", json!({"tool": "read", "args": {"path": "inside.txt"}}))
            .await
            .expect("allowed inside read via codemode");
        assert_eq!(ok_res.get("isError").and_then(Value::as_bool), Some(false));

        let blocked_fs = bridge
            .execute("codemode", json!({"tool": "read", "args": {"path": "@/tmp/outside"}}))
            .await
            .expect("worker returns tool outcome");
        assert_eq!(blocked_fs.get("isError").and_then(Value::as_bool), Some(true));
        assert!(blocked_fs["logText"]
            .as_str()
            .unwrap_or_default()
            .contains("outside the configured Filesystem Root"));

        let blocked_shell = bridge
            .execute("codemode", json!({"tool": "bash", "args": {"command": "env /bin/rm -rf"}}))
            .await
            .expect("worker returns tool outcome");
        assert_eq!(blocked_shell.get("isError").and_then(Value::as_bool), Some(true));
        assert!(blocked_shell["logText"]
            .as_str()
            .unwrap_or_default()
            .contains("denylist"));

        let blocked_mcp = bridge
            .execute("codemode", json!({"tool": "mcp__secret__ping", "args": {}}))
            .await
            .expect("worker returns tool outcome");
        assert_eq!(blocked_mcp.get("isError").and_then(Value::as_bool), Some(true));
        assert!(blocked_mcp["logText"]
            .as_str()
            .unwrap_or_default()
            .contains("not-callable:mcp__secret__ping"));

        bridge.shutdown().await;
        let _ = fs::remove_dir_all(base);
    }

    #[tokio::test]
    async fn aura_config_bridged_in_codemode_with_default_active_false_and_host_ipc() {
        let node_available = Command::new("node")
            .arg("--version")
            .output()
            .await
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !node_available {
            eprintln!("Skipping aura_config Pi bridge test because node is unavailable.");
            return;
        }

        let base = env::temp_dir().join(format!("aura-pi-host-ipc-{}", Uuid::new_v4()));
        let fs_root = base.join("workspace");
        let pkg_root = base.join("global/v11/hash/node_modules/@earendil-works/pi-coding-agent");
        let bin_dir = base.join("bin");
        let shim_path = bin_dir.join("pi");
        let cli_js = pkg_root.join("dist/bundle/cli.js");
        let index_js = pkg_root.join("dist/index.js");

        fs::create_dir_all(&fs_root).expect("fs_root");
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
export function createCodemodeExtension() {
  return (pi) => {
    pi.registerTool({
      name: 'codemode',
      description: 'codemode',
      parameters: { type: 'object', properties: { tool: { type: 'string' }, args: { type: 'object' } } },
      exposure: 'model-only',
      defaultActive: false,
      prepareLoadout(loadout) {
        const names = loadout.callable.map(t => t.name).sort().join(',');
        return { descriptions: { codemode: `callable=[${names}]` } };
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

        let handler: HostToolHandler = Arc::new(|name, args| {
            Box::pin(async move {
                assert_eq!(name, "aura_config");
                Ok(json!({ "echoAction": args["action"], "ok": true }))
            })
        });

        let cfg = json!({
            "piBinaryPath": shim_path,
            "fsRoot": fs_root,
            "piTools": ["read", "replace", "write"],
            "piCodemodeMode": "hybrid",
        });

        let bridge = PiBridge::initialize_with_handler(&cfg, Some(handler))
            .await
            .expect("bridge initialize with handler");

        // aura_config must NEVER be exposed as a top-level Pi tool
        assert!(!bridge.is_tool_allowed("aura_config"));
        assert!(bridge.allowed_tool("aura_config").is_none());
        let visible = bridge.visible_tools().await.expect("visible tools");
        assert!(
            !visible.iter().any(|t| t.name == "aura_config"),
            "aura_config must remain defaultActive: false and excluded from top-level visible_tools"
        );
        // Meanwhile codemode has aura_config in its callable loadout
        let cm = bridge.codemode_tool().expect("codemode present");
        assert!(cm.description.contains("aura_config"));

        // Executing aura_config inside codemode triggers hostToolCall -> hostToolResponse
        let res = bridge
            .execute("codemode", json!({"tool": "aura_config", "args": {"action": "tree"}}))
            .await
            .expect("codemode aura_config hostToolCall");
        assert_eq!(res.get("isError").and_then(Value::as_bool), Some(false));
        assert!(res["logText"]
            .as_str()
            .unwrap_or_default()
            .contains("\"echoAction\": \"tree\""));

        bridge.shutdown().await;
        let _ = fs::remove_dir_all(base);
    }

    #[tokio::test]
    #[ignore = "requires the user's local Pi installation and Aura Pi tool selection"]
    async fn current_config_enforces_activation_allowlist_and_authority() {
        let cfg = config::effective(&config::load(), None);
        if cfg.get("piEnabled").and_then(Value::as_bool) != Some(true) {
            return;
        }
        let bridge = PiBridge::initialize(&cfg)
            .await
            .expect("Pi bridge should initialize");

        let inactive = bridge
            .tools
            .iter()
            .find(|tool| bridge.allowed_tools.contains(&tool.name))
            .map(|tool| tool.name.clone())
            .expect("at least one Pi tool must be selected in Aura Settings");
        let error = bridge
            .execute(&inactive, json!({}))
            .await
            .expect_err("inactive Pi tools must not execute");
        assert!(error.contains("not present in the active Pi tool set"));

        let unknown = bridge
            .enable_tools(&["__aura_unknown_tool__".to_string()])
            .await
            .expect("unknown activation should return a classified result");
        assert_eq!(unknown.unknown, vec!["__aura_unknown_tool__"]);

        if let Some(blocked_name) = bridge
            .tools
            .iter()
            .find(|tool| !bridge.allowed_tools.contains(&tool.name))
            .map(|tool| tool.name.clone())
        {
            let blocked = bridge
                .enable_tools(&[blocked_name.clone()])
                .await
                .expect("blocked activation should return a classified result");
            assert_eq!(blocked.blocked, vec![blocked_name]);
        }

        let traversal = bridge
            .validate_authority("read", &json!({"path": "/private/etc/passwd"}))
            .expect_err("file tools must not escape Aura Filesystem Root");
        assert!(traversal.contains("outside the configured Filesystem Root"));

        bridge.sync_sandbox_config(&json!({
            "shellPolicy": "allowlist",
            "shellAllowlist": ["echo"]
        }));
        let shell_error = bridge
            .validate_authority("bash", &json!({"command": "uname -a"}))
            .expect_err("shell compatibility execution must preserve Aura Shell Policy");
        assert!(shell_error.contains("not in Aura's shell allowlist"));
        let chained = bridge
            .validate_authority("bash", &json!({"command": "echo ok; uname -a"}))
            .expect_err("restricted shell policy must reject chained commands");
        assert!(chained.contains("Shell chaining"));
        bridge.shutdown().await;
    }

    #[tokio::test]
    #[ignore = "requires the user's local Pi installation and Aura Pi tool selection"]
    async fn current_config_discovers_and_runs_selected_ls_tool() {
        let cfg = config::effective(&config::load(), None);
        if cfg.get("piEnabled").and_then(Value::as_bool) != Some(true) {
            return;
        }
        let bridge = PiBridge::initialize(&cfg)
            .await
            .expect("Pi bridge should initialize");
        let initial = bridge
            .visible_tools()
            .await
            .expect("active Pi tools should be readable")
            .into_iter()
            .map(|tool| tool.name)
            .collect::<Vec<_>>();
        println!("initial visible Pi tools: {initial:?}");
        assert!(
            !initial.iter().any(|name| name == "ls"),
            "allowed Pi tools should start inactive until requested"
        );

        let activation = bridge
            .enable_tools(&["ls".to_string()])
            .await
            .expect("selected Pi ls tool should activate");
        assert!(
            activation.enabled.iter().any(|name| name == "ls")
                || activation.already_active.iter().any(|name| name == "ls"),
            "ls should become active after capability activation"
        );

        let names = bridge
            .visible_tools()
            .await
            .expect("active Pi tools should be readable after activation")
            .into_iter()
            .map(|tool| tool.name)
            .collect::<Vec<_>>();
        println!("visible Pi tools after activation: {names:?}");
        assert!(names.iter().any(|name| name == "ls"));

        let result = bridge
            .execute("ls", json!({"path": "."}))
            .await
            .expect("activated Pi ls tool should execute");
        println!("Pi ls result: {result}");
        assert!(result.get("content").and_then(Value::as_array).is_some());
        bridge.shutdown().await;
    }

    #[test]
    fn write_worker_source_to_overwrites_existing_file_and_skips_unchanged() {
        let base = env::temp_dir().join(format!("aura-worker-write-{}", Uuid::new_v4()));
        let worker = base.join("runtime").join("pi-worker.cjs");
        let old_bytes = b"// old worker v1\n";
        let new_bytes = b"// new worker v2\n";

        let written = write_worker_source_to(&worker, old_bytes).expect("initial worker write");
        assert_eq!(written, worker);
        assert_eq!(fs::read(&worker).expect("read initial"), old_bytes);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let parent = worker.parent().expect("worker parent");
            fs::set_permissions(parent, fs::Permissions::from_mode(0o555)).expect("lock parent");
            let write_blocked = fs::write(parent.join("probe.tmp"), b"x").is_err();
            let skipped = write_worker_source_to(&worker, old_bytes);
            fs::set_permissions(parent, fs::Permissions::from_mode(0o755)).expect("unlock parent");
            if write_blocked {
                assert!(
                    skipped.is_ok(),
                    "identical worker source should skip writing without touching parent dir"
                );
            }
        }

        write_worker_source_to(&worker, old_bytes).expect("noop rewrite with identical content");
        assert_eq!(fs::read(&worker).expect("read after noop"), old_bytes);

        write_worker_source_to(&worker, new_bytes).expect("overwrite existing worker file");
        assert_eq!(fs::read(&worker).expect("read overwritten"), new_bytes);

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn manager_program_candidates_handles_windows_cmd_shims_and_unix() {
        assert_eq!(
            manager_program_candidates("npm", true),
            vec!["npm.cmd".to_string(), "npm".to_string()]
        );
        assert_eq!(
            manager_program_candidates("pnpm", true),
            vec!["pnpm.cmd".to_string(), "pnpm".to_string()]
        );
        assert_eq!(
            manager_program_candidates("npm.cmd", true),
            vec!["npm.cmd".to_string()]
        );
        assert_eq!(
            manager_program_candidates("NPM.CMD", true),
            vec!["NPM.CMD".to_string()]
        );
        assert_eq!(
            manager_program_candidates("yarn.exe", true),
            vec!["yarn.exe".to_string()]
        );
        assert_eq!(
            manager_program_candidates("tool.bat", true),
            vec!["tool.bat".to_string()]
        );
        assert_eq!(
            manager_program_candidates("npm", false),
            vec!["npm".to_string()]
        );
        assert_eq!(
            manager_program_candidates("pnpm", false),
            vec!["pnpm".to_string()]
        );
    }

    #[test]
    fn windows_node_discovery_covers_nvm_fnm_volta_mise_scoop_and_program_files() {
        let base = env::temp_dir().join(format!("aura-win-node-{}", Uuid::new_v4()));
        let home = base.join("Users").join("dev");
        let appdata = home.join("AppData").join("Roaming");
        let local = home.join("AppData").join("Local");
        let pf = base.join("Program Files");
        let pf86 = base.join("Program Files (x86)");
        let nvm_home = base.join("nvm4w");
        let nvm_symlink = base.join("nodejs-symlink");
        let volta_home = local.join("Volta");

        let expected_nodes = vec![
            pf.join("nodejs").join("node.exe"),
            pf86.join("nodejs").join("node.exe"),
            local.join("Programs").join("nodejs").join("node.exe"),
            nvm_symlink.join("node.exe"),
            nvm_home.join("v22.19.0").join("node.exe"),
            appdata.join("nvm").join("v20.11.0").join("node.exe"),
            appdata
                .join("fnm")
                .join("node-versions")
                .join("v22.1.0")
                .join("installation")
                .join("node.exe"),
            local
                .join("fnm")
                .join("node-versions")
                .join("v22.2.0")
                .join("installation")
                .join("node.exe"),
            volta_home.join("bin").join("node.exe"),
            volta_home
                .join("tools")
                .join("image")
                .join("node")
                .join("22.19.0")
                .join("node.exe"),
            local
                .join("mise")
                .join("installs")
                .join("node")
                .join("22.19.0")
                .join("node.exe"),
            home.join("scoop").join("shims").join("node.exe"),
            home.join("scoop")
                .join("apps")
                .join("nodejs")
                .join("current")
                .join("node.exe"),
            home.join("scoop")
                .join("apps")
                .join("nodejs-lts")
                .join("current")
                .join("node.exe"),
        ];
        for path in &expected_nodes {
            fs::create_dir_all(path.parent().expect("node parent")).expect("create node parent");
            fs::write(path, b"").expect("create node.exe fixture");
        }

        let pkg_root = appdata
            .join("fnm")
            .join("node-versions")
            .join("v22.1.0")
            .join("installation")
            .join("node_modules")
            .join("@earendil-works")
            .join("pi-coding-agent");
        fs::create_dir_all(&pkg_root).expect("create fnm pkg root");

        let env_map = HashMap::from([
            ("APPDATA", appdata.to_string_lossy().to_string()),
            ("LOCALAPPDATA", local.to_string_lossy().to_string()),
            ("USERPROFILE", home.to_string_lossy().to_string()),
            ("ProgramFiles", pf.to_string_lossy().to_string()),
            ("ProgramFiles(x86)", pf86.to_string_lossy().to_string()),
            ("NVM_HOME", nvm_home.to_string_lossy().to_string()),
            ("NVM_SYMLINK", nvm_symlink.to_string_lossy().to_string()),
            ("VOLTA_HOME", volta_home.to_string_lossy().to_string()),
        ]);
        let candidates = windows_node_candidates_with_base(&pkg_root, None, &home, |key| {
            env_map.get(key).cloned()
        });

        for expected in &expected_nodes {
            assert!(
                candidates.contains(expected),
                "missing Windows node candidate {}",
                expected.display()
            );
        }
        assert_eq!(
            candidates.first(),
            Some(
                &appdata
                    .join("fnm")
                    .join("node-versions")
                    .join("v22.1.0")
                    .join("installation")
                    .join("node.exe")
            ),
            "node.exe directly beside fnm installation/node_modules should have top priority"
        );

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn windows_pi_binary_and_package_discovery_covers_all_managers() {
        let base = env::temp_dir().join(format!("aura-win-pi-{}", Uuid::new_v4()));
        let home = base.join("Users").join("dev");
        let appdata = home.join("AppData").join("Roaming");
        let local = home.join("AppData").join("Local");
        let pf = base.join("Program Files");
        let pf86 = base.join("Program Files (x86)");
        let nvm_home = base.join("nvm4w");
        let nvm_symlink = base.join("nodejs-symlink");
        let volta_home = local.join("Volta");
        let pnpm_home = local.join("pnpm");

        let fnm_install = appdata
            .join("fnm")
            .join("node-versions")
            .join("v22.1.0")
            .join("installation");
        let local_fnm_install = local
            .join("fnm")
            .join("node-versions")
            .join("v22.2.0")
            .join("installation");
        let nvm_ver = nvm_home.join("v22.19.0");
        let mise_ver = local.join("mise").join("installs").join("node").join("22.19.0");
        let volta_pkg = volta_home
            .join("tools")
            .join("image")
            .join("packages")
            .join("@earendil-works/pi-coding-agent");

        for dir in [
            &fnm_install,
            &local_fnm_install,
            &nvm_ver,
            &mise_ver,
            &volta_pkg,
        ] {
            fs::create_dir_all(dir).expect("create manager version dir");
        }
        fs::create_dir_all(pnpm_home.join("global").join("5").join("node_modules"))
            .expect("create pnpm global");

        let env_map = HashMap::from([
            ("APPDATA", appdata.to_string_lossy().to_string()),
            ("LOCALAPPDATA", local.to_string_lossy().to_string()),
            ("USERPROFILE", home.to_string_lossy().to_string()),
            ("ProgramFiles", pf.to_string_lossy().to_string()),
            ("ProgramFiles(x86)", pf86.to_string_lossy().to_string()),
            ("NVM_HOME", nvm_home.to_string_lossy().to_string()),
            ("NVM_SYMLINK", nvm_symlink.to_string_lossy().to_string()),
            ("VOLTA_HOME", volta_home.to_string_lossy().to_string()),
            ("PNPM_HOME", pnpm_home.to_string_lossy().to_string()),
        ]);

        let bins = windows_pi_binary_candidates(&home, |key| env_map.get(key).cloned());
        for dir in [
            pf.join("nodejs"),
            pf86.join("nodejs"),
            local.join("Programs").join("nodejs"),
            nvm_symlink.clone(),
            volta_home.join("bin"),
            pnpm_home.clone(),
            home.join("scoop").join("shims"),
            appdata.join("npm"),
            fnm_install.clone(),
            nvm_ver.clone(),
        ] {
            for shim in ["pi.cmd", "pi.exe", "pi.ps1", "pi"] {
                let expected = dir.join(shim);
                assert!(
                    bins.contains(&expected),
                    "missing Windows pi binary candidate {}",
                    expected.display()
                );
            }
        }

        let pkgs = windows_package_candidates(&home, |key| env_map.get(key).cloned());
        let expected_pkg_parents = [
            appdata.join("npm").join("node_modules"),
            pf.join("nodejs").join("node_modules"),
            nvm_symlink.join("node_modules"),
            nvm_ver.join("node_modules"),
            fnm_install.join("node_modules"),
            local_fnm_install.join("node_modules"),
            volta_pkg.join("node_modules"),
            pnpm_home.join("global").join("5").join("node_modules"),
            mise_ver.join("node_modules"),
            home.join("scoop")
                .join("persist")
                .join("nodejs")
                .join("bin")
                .join("node_modules"),
            home.join("scoop")
                .join("apps")
                .join("nodejs")
                .join("current")
                .join("node_modules"),
        ];
        for nm in expected_pkg_parents {
            let expected = nm.join("@earendil-works/pi-coding-agent");
            assert!(
                pkgs.contains(&expected),
                "missing Windows package candidate {}",
                expected.display()
            );
        }

        let _ = fs::remove_dir_all(base);
    }
}
