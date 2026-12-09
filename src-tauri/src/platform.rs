use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[cfg(target_os = "windows")]
#[allow(dead_code)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub(crate) fn expand_home_with_base(input: &str, home: &Path) -> PathBuf {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return PathBuf::new();
    }
    if trimmed == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        let mut joined = home.to_path_buf();
        for segment in rest.split(['/', '\\']).filter(|segment| !segment.is_empty()) {
            joined.push(segment);
        }
        return joined;
    }
    PathBuf::from(trimmed)
}

pub(crate) fn expand_home(input: &str) -> PathBuf {
    expand_home_with_base(input, &home_dir())
}

pub(crate) fn replace_file_with_fallback(
    tmp_path: &Path,
    target_path: &Path,
    bytes: &[u8],
    allow_delete_retry: bool,
) -> io::Result<()> {
    match fs::rename(tmp_path, target_path) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            if allow_delete_retry {
                if target_path.exists() {
                    let _ = fs::remove_file(target_path);
                    if fs::rename(tmp_path, target_path).is_ok() {
                        return Ok(());
                    }
                }
                let fallback = fs::write(target_path, bytes);
                let _ = fs::remove_file(tmp_path);
                fallback.map_err(|_| rename_err)
            } else {
                let _ = fs::remove_file(tmp_path);
                Err(rename_err)
            }
        }
    }
}

pub(crate) fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("aura.tmp");
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp.{}", Uuid::new_v4().simple()));
    if let Err(error) = fs::write(&tmp_path, bytes) {
        let _ = fs::remove_file(&tmp_path);
        return Err(error);
    }
    replace_file_with_fallback(&tmp_path, path, bytes, cfg!(target_os = "windows"))
}

pub(crate) fn configure_background_std_command(
    cmd: &mut std::process::Command,
) -> &mut std::process::Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[allow(dead_code)]
pub(crate) fn configure_background_tokio_command(
    cmd: &mut tokio::process::Command,
) -> &mut tokio::process::Command {
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[allow(dead_code)]
pub(crate) fn background_std_command<S: AsRef<std::ffi::OsStr>>(
    program: S,
) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    configure_background_std_command(&mut cmd);
    cmd
}

#[allow(dead_code)]
pub(crate) fn background_tokio_command<S: AsRef<std::ffi::OsStr>>(
    program: S,
) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    configure_background_tokio_command(&mut cmd);
    cmd
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|meta| meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn is_tunnel_client_mode(mode: &str) -> bool {
    matches!(mode.trim(), "openai" | "relay")
}

fn is_tailscale_mode(mode: &str) -> bool {
    matches!(mode.trim(), "tailscale-funnel" | "tailscale_funnel" | "tailscale")
}

pub(crate) fn tunnel_binary_name_for_os(mode: &str, windows: bool) -> &'static str {
    if is_tunnel_client_mode(mode) {
        if windows {
            "tunnel-client.exe"
        } else {
            "tunnel-client"
        }
    } else if is_tailscale_mode(mode) {
        if windows {
            "tailscale.exe"
        } else {
            "tailscale"
        }
    } else if windows {
        "cloudflared.exe"
    } else {
        "cloudflared"
    }
}

pub(crate) fn tunnel_binary_name(mode: &str) -> &'static str {
    tunnel_binary_name_for_os(mode, cfg!(target_os = "windows"))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const MACOS_TAILSCALE_APP_BINARY: &str =
    "/Applications/Tailscale.app/Contents/MacOS/Tailscale";

pub(crate) fn extra_tunnel_binary_paths(mode: &str) -> Vec<PathBuf> {
    if !is_tailscale_mode(mode) {
        return Vec::new();
    }
    #[cfg(target_os = "macos")]
    {
        vec![PathBuf::from(MACOS_TAILSCALE_APP_BINARY)]
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

fn push_unique_path(paths: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, candidate: PathBuf) {
    if !candidate.as_os_str().is_empty() && seen.insert(candidate.clone()) {
        paths.push(candidate);
    }
}

#[allow(dead_code)]
fn env_dir(env_lookup: &impl Fn(&str) -> Option<String>, key: &str) -> Option<PathBuf> {
    env_lookup(key)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[allow(dead_code)]
pub(crate) fn windows_tunnel_binary_dirs(
    mode: &str,
    env_lookup: impl Fn(&str) -> Option<String>,
    home: &Path,
) -> Vec<PathBuf> {
    let local_app_data =
        env_dir(&env_lookup, "LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local"));
    let user_profile = env_dir(&env_lookup, "USERPROFILE").unwrap_or_else(|| home.to_path_buf());
    let program_files =
        env_dir(&env_lookup, "ProgramFiles").unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let program_files_x86 = env_dir(&env_lookup, "ProgramFiles(x86)")
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));

    let winget_links = local_app_data
        .join("Microsoft")
        .join("WinGet")
        .join("Links");
    let scoop_shims = user_profile.join("scoop").join("shims");
    let pf_cloudflared = program_files.join("cloudflared");
    let pf86_cloudflared = program_files_x86.join("cloudflared");
    let local_cloudflared = local_app_data.join("cloudflared");
    let pf_tailscale = program_files.join("Tailscale");
    let pf86_tailscale = program_files_x86.join("Tailscale");
    let local_tailscale = local_app_data.join("Tailscale");
    let local_tunnel_client = local_app_data.join("Programs").join("tunnel-client");
    let pf_tunnel_client = program_files.join("tunnel-client");
    let home_local_bin = home.join(".local").join("bin");
    let home_bin = home.join("bin");
    let home_go_bin = home.join("go").join("bin");
    let home_cargo_bin = home.join(".cargo").join("bin");

    let mut dirs = Vec::new();
    let mut seen = HashSet::new();

    if is_tunnel_client_mode(mode) {
        for dir in [
            local_tunnel_client,
            pf_tunnel_client,
            winget_links,
            scoop_shims,
            home_local_bin,
            home_bin,
            home_go_bin,
            home_cargo_bin,
            local_app_data,
            program_files,
            pf_cloudflared,
            pf86_cloudflared,
            local_cloudflared,
        ] {
            push_unique_path(&mut dirs, &mut seen, dir);
        }
    } else if is_tailscale_mode(mode) {
        for dir in [
            pf_tailscale,
            pf86_tailscale,
            local_tailscale,
            winget_links,
            scoop_shims,
            home_local_bin,
            home_bin,
            home_go_bin,
            home_cargo_bin,
            local_app_data,
            program_files,
        ] {
            push_unique_path(&mut dirs, &mut seen, dir);
        }
    } else {
        for dir in [
            winget_links,
            scoop_shims,
            pf_cloudflared,
            pf86_cloudflared,
            local_cloudflared,
            local_app_data,
            program_files,
            home_bin,
            home_local_bin,
            home_go_bin,
            home_cargo_bin,
            local_tunnel_client,
            pf_tunnel_client,
        ] {
            push_unique_path(&mut dirs, &mut seen, dir);
        }
    }

    dirs
}

pub(crate) fn common_tunnel_binary_dirs(mode: &str) -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        return windows_tunnel_binary_dirs(mode, |key| env::var(key).ok(), &home_dir());
    }

    #[cfg(not(target_os = "windows"))]
    {
        let home = home_dir();
        let home_dirs = [
            home.join(".local/bin"),
            home.join("bin"),
            home.join("go/bin"),
            home.join(".cargo/bin"),
        ];

        #[cfg(target_os = "macos")]
        let system_dirs = [
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/usr/bin"),
        ];

        #[cfg(target_os = "linux")]
        let system_dirs = [
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/usr/bin"),
            PathBuf::from("/home/linuxbrew/.linuxbrew/bin"),
            PathBuf::from("/snap/bin"),
        ];

        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let system_dirs = [
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/usr/bin"),
        ];

        let mut dirs = Vec::new();
        let mut seen = HashSet::new();
        if is_tunnel_client_mode(mode) {
            for dir in home_dirs.into_iter().chain(system_dirs) {
                push_unique_path(&mut dirs, &mut seen, dir);
            }
        } else {
            for dir in system_dirs.into_iter().chain(home_dirs) {
                push_unique_path(&mut dirs, &mut seen, dir);
            }
        }
        dirs
    }
}

pub(crate) fn default_tunnel_binary_paths(
    mode: &str,
    environment_path: Option<&str>,
) -> Vec<PathBuf> {
    let name = tunnel_binary_name(mode);
    let path_value = environment_path
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(std::ffi::OsString::from)
        .or_else(|| env::var_os("PATH"))
        .unwrap_or_default();

    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    for dir in env::split_paths(&path_value)
        .chain(common_tunnel_binary_dirs(mode))
    {
        if !dir.as_os_str().is_empty() {
            push_unique_path(&mut paths, &mut seen, dir.join(name));
        }
    }
    for extra in extra_tunnel_binary_paths(mode) {
        push_unique_path(&mut paths, &mut seen, extra);
    }
    paths
}

#[allow(dead_code)]
pub(crate) fn locate_tunnel_binary(
    mode: &str,
    configured: &str,
    environment_path: Option<&str>,
) -> Option<PathBuf> {
    if !configured.trim().is_empty() {
        let path = expand_home(configured);
        if is_executable_file(&path) {
            return Some(path);
        }
    }
    default_tunnel_binary_paths(mode, environment_path)
        .into_iter()
        .find(|path| is_executable_file(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn expand_home_with_base_handles_unix_and_windows_separators() {
        let home = Path::new("/tmp/aura-home");
        assert_eq!(expand_home_with_base("", home), PathBuf::new());
        assert_eq!(expand_home_with_base("   ", home), PathBuf::new());
        assert_eq!(expand_home_with_base("~", home), home);
        assert_eq!(expand_home_with_base("  ~  ", home), home);
        assert_eq!(expand_home_with_base("~/", home), home);
        assert_eq!(expand_home_with_base("~\\", home), home);
        assert_eq!(
            expand_home_with_base("~/Projects/app", home),
            home.join("Projects").join("app")
        );
        assert_eq!(
            expand_home_with_base("~\\Projects\\app", home),
            home.join("Projects").join("app")
        );
        assert_eq!(
            expand_home_with_base("  /opt/aura/bin  ", home),
            PathBuf::from("/opt/aura/bin")
        );
        assert_eq!(
            expand_home_with_base(r"C:\Tools\cloudflared.exe", home),
            PathBuf::from(r"C:\Tools\cloudflared.exe")
        );
    }

    #[test]
    fn atomic_write_and_replace_overwrite_existing_file() {
        let dir = env::temp_dir().join(format!("aura-platform-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let target = dir.join("nested").join("config.json");

        atomic_write_bytes(&target, b"old-content").expect("initial atomic write");
        assert_eq!(fs::read(&target).expect("read initial"), b"old-content");

        atomic_write_bytes(&target, b"new-content").expect("overwrite atomic write");
        assert_eq!(fs::read(&target).expect("read updated"), b"new-content");

        let tmp = target.with_file_name(".config.json.tmp.manual");
        fs::write(&tmp, b"retry-content").expect("write manual temp");
        replace_file_with_fallback(&tmp, &target, b"retry-content", true)
            .expect("replace with delete retry enabled");
        assert_eq!(fs::read(&target).expect("read retried"), b"retry-content");
        assert!(!tmp.exists());

        let entries = fs::read_dir(target.parent().expect("parent"))
            .expect("read nested dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect::<Vec<_>>();
        assert_eq!(entries, vec!["config.json".to_string()]);

        let missing_parent_target = dir.join("missing").join("config.json");
        let tmp_fail = dir.join(".config.json.tmp.fail");
        fs::write(&tmp_fail, b"fail").expect("write temp");
        assert!(
            replace_file_with_fallback(&tmp_fail, &missing_parent_target, b"fail", false).is_err()
        );
        assert!(!tmp_fail.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tunnel_binary_name_and_common_dirs_support_all_modes() {
        let cf_expected = if cfg!(target_os = "windows") {
            "cloudflared.exe"
        } else {
            "cloudflared"
        };
        let client_expected = if cfg!(target_os = "windows") {
            "tunnel-client.exe"
        } else {
            "tunnel-client"
        };

        for mode in ["cloudflare", "cloudflare_quick", "cloudflare_named", "cloudflare-named"] {
            assert_eq!(tunnel_binary_name(mode), cf_expected);
        }
        for mode in ["openai", "relay"] {
            assert_eq!(tunnel_binary_name(mode), client_expected);
        }

        let common_cf = common_tunnel_binary_dirs("cloudflare_named");
        let unique: HashSet<&PathBuf> = common_cf.iter().collect();
        assert_eq!(unique.len(), common_cf.len());
        assert!(!common_cf.is_empty());
    }

    #[test]
    fn windows_tunnel_binary_dirs_includes_expected_locations_and_deduplicates() {
        let env_map = HashMap::from([
            ("LOCALAPPDATA", "/win/localappdata"),
            ("USERPROFILE", "/win/home"),
            ("ProgramFiles", "/win/ProgramFiles"),
            ("ProgramFiles(x86)", "/win/ProgramFilesX86"),
        ]);
        let home = Path::new("/win/home");
        let lookup = |key: &str| env_map.get(key).map(|value| (*value).to_string());

        let cf_dirs = windows_tunnel_binary_dirs("cloudflare_named", lookup, home);
        let expected_all = [
            PathBuf::from("/win/localappdata/Microsoft/WinGet/Links"),
            PathBuf::from("/win/home/scoop/shims"),
            PathBuf::from("/win/ProgramFiles/cloudflared"),
            PathBuf::from("/win/ProgramFilesX86/cloudflared"),
            PathBuf::from("/win/localappdata/cloudflared"),
            PathBuf::from("/win/localappdata/Programs/tunnel-client"),
            PathBuf::from("/win/ProgramFiles/tunnel-client"),
            PathBuf::from("/win/localappdata"),
            PathBuf::from("/win/ProgramFiles"),
            PathBuf::from("/win/home/.local/bin"),
            PathBuf::from("/win/home/bin"),
            PathBuf::from("/win/home/go/bin"),
            PathBuf::from("/win/home/.cargo/bin"),
        ];
        for expected in &expected_all {
            assert!(
                cf_dirs.contains(expected),
                "missing expected dir {:?} in {:?}",
                expected,
                cf_dirs
            );
        }
        let unique: HashSet<&PathBuf> = cf_dirs.iter().collect();
        assert_eq!(unique.len(), cf_dirs.len());

        let openai_dirs = windows_tunnel_binary_dirs("openai", lookup, home);
        assert_eq!(
            openai_dirs.first(),
            Some(&PathBuf::from("/win/localappdata/Programs/tunnel-client"))
        );
        assert_eq!(
            cf_dirs.first(),
            Some(&PathBuf::from("/win/localappdata/Microsoft/WinGet/Links"))
        );
    }

    #[test]
    fn locate_tunnel_binary_resolves_configured_and_path_candidates() {
        let dir = env::temp_dir().join(format!("aura-locate-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");

        let bin_name = tunnel_binary_name("cloudflare_quick");
        let bin_path = dir.join(bin_name);
        fs::write(&bin_path, "#!/bin/sh\nexit 0\n").expect("write dummy binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&bin_path).expect("meta").permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&bin_path, perms).expect("chmod");
        }

        let custom = dir.join("custom-cloudflared");
        fs::write(&custom, "#!/bin/sh\nexit 0\n").expect("write custom binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&custom).expect("meta").permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&custom, perms).expect("chmod");
        }

        assert_eq!(
            locate_tunnel_binary("cloudflare", custom.to_str().expect("utf8"), None),
            Some(custom)
        );

        let path_str = dir.to_string_lossy().to_string();
        let candidates = default_tunnel_binary_paths("cloudflare_named", Some(&path_str));
        let unique: HashSet<&PathBuf> = candidates.iter().collect();
        assert_eq!(unique.len(), candidates.len());
        assert_eq!(candidates.first(), Some(&bin_path));
        assert_eq!(
            locate_tunnel_binary("cloudflare_named", "", Some(&path_str)),
            Some(bin_path)
        );

        let mut std_cmd = background_std_command("echo");
        configure_background_std_command(&mut std_cmd);
        let mut tokio_cmd = background_tokio_command("echo");
        configure_background_tokio_command(&mut tokio_cmd);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tailscale_binary_discovery_covers_macos_app_bundle_and_windows_paths() {
        assert_eq!(tunnel_binary_name_for_os("tailscale-funnel", false), "tailscale");
        assert_eq!(tunnel_binary_name_for_os("tailscale-funnel", true), "tailscale.exe");
        assert_eq!(
            tunnel_binary_name("tailscale-funnel"),
            if cfg!(target_os = "windows") {
                "tailscale.exe"
            } else {
                "tailscale"
            }
        );

        // Windows directory probing includes ProgramFiles, ProgramFiles(x86), LOCALAPPDATA, WinGet, Scoop
        let env_map = HashMap::from([
            ("LOCALAPPDATA", "/win/localappdata"),
            ("USERPROFILE", "/win/home"),
            ("ProgramFiles", "/win/ProgramFiles"),
            ("ProgramFiles(x86)", "/win/ProgramFilesX86"),
        ]);
        let home = Path::new("/win/home");
        let lookup = |key: &str| env_map.get(key).map(|value| (*value).to_string());
        let win_dirs = windows_tunnel_binary_dirs("tailscale-funnel", lookup, home);
        let expected_win_paths = [
            PathBuf::from("/win/ProgramFiles/Tailscale/tailscale.exe"),
            PathBuf::from("/win/ProgramFilesX86/Tailscale/tailscale.exe"),
            PathBuf::from("/win/localappdata/Tailscale/tailscale.exe"),
            PathBuf::from("/win/localappdata/Microsoft/WinGet/Links/tailscale.exe"),
            PathBuf::from("/win/home/scoop/shims/tailscale.exe"),
        ];
        let win_candidates: Vec<PathBuf> = win_dirs
            .iter()
            .map(|dir| dir.join(tunnel_binary_name_for_os("tailscale-funnel", true)))
            .collect();
        for expected in &expected_win_paths {
            assert!(
                win_candidates.contains(expected),
                "missing expected Windows tailscale path {:?} in {:?}",
                expected,
                win_candidates
            );
        }
        assert_eq!(
            win_dirs.first(),
            Some(&PathBuf::from("/win/ProgramFiles/Tailscale"))
        );

        // macOS probing includes /Applications/Tailscale.app/Contents/MacOS/Tailscale (capital T)
        let candidates = default_tunnel_binary_paths("tailscale-funnel", Some("/nonexistent/bin"));
        #[cfg(target_os = "macos")]
        {
            assert!(
                candidates.contains(&PathBuf::from(MACOS_TAILSCALE_APP_BINARY)),
                "macOS default_tunnel_binary_paths must include {}",
                MACOS_TAILSCALE_APP_BINARY
            );
            assert!(candidates.contains(&PathBuf::from("/opt/homebrew/bin/tailscale")));
            assert!(candidates.contains(&PathBuf::from("/usr/local/bin/tailscale")));
        }

        // Locating a fake tailscale executable via PATH works cleanly
        let dir = env::temp_dir().join(format!("aura-ts-locate-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let bin_path = dir.join(tunnel_binary_name("tailscale-funnel"));
        fs::write(&bin_path, "#!/bin/sh\nexit 0\n").expect("write dummy tailscale");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&bin_path).expect("meta").permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&bin_path, perms).expect("chmod");
        }
        let path_str = dir.to_string_lossy().to_string();
        assert_eq!(
            locate_tunnel_binary("tailscale-funnel", "", Some(&path_str)),
            Some(bin_path)
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
