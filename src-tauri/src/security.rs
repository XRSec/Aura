use std::{
    collections::{HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
};

fn canonical_root(root: &Path) -> Result<PathBuf, String> {
    fs::canonicalize(root).map_err(|error| format!("Filesystem Root is unavailable: {error}"))
}

#[cfg(target_os = "windows")]
fn normalize_windows_shell_path(input: &str) -> String {
    if !input.starts_with('/') || input.starts_with("//") || input.contains('\\') {
        return input.to_string();
    }
    let stripped = input
        .strip_prefix("/mnt/")
        .or_else(|| input.strip_prefix("/cygdrive/"))
        .unwrap_or(&input[1..]);
    let mut chars = stripped.chars();
    let Some(drive) = chars.next() else {
        return input.to_string();
    };
    if !drive.is_ascii_alphabetic() {
        return input.to_string();
    }
    match chars.next() {
        None => format!("{}:\\", drive.to_ascii_uppercase()),
        Some('/') => {
            let rest = chars.as_str().replace('/', "\\");
            format!("{}:\\{rest}", drive.to_ascii_uppercase())
        }
        Some(_) => input.to_string(),
    }
}

/// Normalize Pi's path-input conventions (`@` prefix, `~/` tilde expansion, `file://` URLs)
/// before Aura's Filesystem Root containment check so normalized paths cannot escape `root`.
pub fn normalize_pi_path_input(target: &Path) -> Result<PathBuf, String> {
    let Some(raw) = target.to_str() else {
        return Ok(target.to_path_buf());
    };
    let s = raw.strip_prefix('@').unwrap_or(raw);
    #[cfg(target_os = "windows")]
    let windows_owned = normalize_windows_shell_path(s);
    #[cfg(target_os = "windows")]
    let s = windows_owned.as_str();

    if s == "~" {
        return dirs::home_dir().ok_or_else(|| "Home directory is unavailable.".to_string());
    }
    if let Some(rest) = s.strip_prefix("~/") {
        let home = dirs::home_dir().ok_or_else(|| "Home directory is unavailable.".to_string());
        return Ok(home?.join(rest));
    }
    #[cfg(target_os = "windows")]
    if let Some(rest) = s.strip_prefix("~\\") {
        let home = dirs::home_dir().ok_or_else(|| "Home directory is unavailable.".to_string());
        return Ok(home?.join(rest));
    }
    if s.get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
    {
        let parsed = url::Url::parse(s)
            .map_err(|_| "Access denied: Invalid file URL path.".to_string())?;
        if parsed.scheme() != "file" {
            return Err("Access denied: Invalid file URL path.".to_string());
        }
        return parsed.to_file_path().map_err(|_| {
            "Access denied: File URL resolves outside the configured Filesystem Root.".to_string()
        });
    }
    Ok(PathBuf::from(s))
}

fn lexical_candidate(root: &Path, target: &Path) -> PathBuf {
    if target.is_absolute() || target.has_root() {
        path_clean::PathClean::clean(target)
    } else {
        path_clean::PathClean::clean(&root.join(target))
    }
}

#[cfg(test)]
fn ensure_inside(root: &Path, candidate: &Path) -> Result<(), String> {
    if candidate.starts_with(root) {
        Ok(())
    } else {
        Err("Access denied: Path resolves outside the configured Filesystem Root.".into())
    }
}

#[cfg(test)]
pub fn resolve_existing_path(root: &Path, target: &Path) -> Result<PathBuf, String> {
    let root = canonical_root(root)?;
    let normalized = normalize_pi_path_input(target)?;
    let candidate = lexical_candidate(&root, &normalized);
    ensure_inside(&root, &candidate)?;
    let real =
        fs::canonicalize(&candidate).map_err(|error| format!("Path is unavailable: {error}"))?;
    ensure_inside(&root, &real)?;
    Ok(real)
}

#[cfg(test)]
pub fn resolve_write_path(root: &Path, target: &Path) -> Result<PathBuf, String> {
    let root = canonical_root(root)?;
    let normalized = normalize_pi_path_input(target)?;
    let candidate = lexical_candidate(&root, &normalized);
    ensure_inside(&root, &candidate)?;

    if fs::symlink_metadata(&candidate).is_ok() {
        let real = fs::canonicalize(&candidate)
            .map_err(|error| format!("Path is unavailable: {error}"))?;
        ensure_inside(&root, &real)?;
        return Ok(candidate);
    }

    let mut ancestor = candidate
        .parent()
        .ok_or_else(|| "Path has no parent directory.".to_string())?;
    while fs::symlink_metadata(ancestor).is_err() {
        ancestor = ancestor
            .parent()
            .ok_or_else(|| "Unable to resolve a safe parent directory.".to_string())?;
    }
    let real_ancestor = fs::canonicalize(ancestor)
        .map_err(|error| format!("Parent directory is unavailable: {error}"))?;
    ensure_inside(&root, &real_ancestor)?;
    Ok(candidate)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MountedFolder {
    pub path: PathBuf,
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsScope {
    pub primary_root: PathBuf,
    pub extra_mounts: Vec<MountedFolder>,
    pub protect_sensitive: bool,
    pub unrestricted: bool,
}

impl FsScope {
    pub fn from_config(cfg: &serde_json::Value, unrestricted: bool) -> Self {
        let fs_root_str = cfg
            .get("fsRoot")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("~/");
        let primary_root = crate::platform::expand_home(fs_root_str);
        let protect_sensitive = cfg
            .get("protectSensitivePaths")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let extra_mounts = cfg
            .get("mountedFolders")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let raw_path = item
                            .get("path")
                            .and_then(serde_json::Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())?;
                        let alias = item
                            .get("alias")
                            .and_then(serde_json::Value::as_str)
                            .map(|s| s.trim().trim_start_matches('@').to_string())
                            .unwrap_or_default();
                        let read_only = item
                            .get("readOnly")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false);
                        Some(MountedFolder {
                            path: crate::platform::expand_home(raw_path),
                            alias,
                            read_only,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Self {
            primary_root,
            extra_mounts,
            protect_sensitive,
            unrestricted,
        }
    }
}

fn expand_mounted_alias(scope: &FsScope, target: &Path) -> Option<PathBuf> {
    let raw = target.to_str()?;
    let rest = raw.strip_prefix('@')?;
    let (alias_part, sub_part) = match rest.find(['/', '\\']) {
        Some(idx) => (&rest[..idx], Some(&rest[idx + 1..])),
        None => (rest, None),
    };
    if alias_part.is_empty() {
        return None;
    }
    let mount = scope.extra_mounts.iter().find(|entry| {
        !entry.alias.is_empty() && entry.alias.eq_ignore_ascii_case(alias_part)
    })?;
    let base = fs::canonicalize(&mount.path).unwrap_or_else(|_| mount.path.clone());
    match sub_part {
        Some(sub) if !sub.is_empty() => Some(base.join(sub)),
        _ => Some(base),
    }
}

pub fn normalize_scoped_target(scope: &FsScope, target: &Path) -> Result<PathBuf, String> {
    if let Some(expanded) = expand_mounted_alias(scope, target) {
        return Ok(expanded);
    }
    normalize_pi_path_input(target)
}

pub fn is_sensitive_path(path: &Path) -> bool {
    let components = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(os) => os.to_str().map(|s| s.to_ascii_lowercase()),
            _ => None,
        })
        .collect::<Vec<_>>();

    for (idx, part) in components.iter().enumerate() {
        if matches!(
            part.as_str(),
            ".ssh"
                | ".aws"
                | ".gnupg"
                | ".kube"
                | ".netrc"
                | ".npmrc"
                | ".pypirc"
                | "keychains"
                | "id_rsa"
                | "id_ed25519"
                | "id_ecdsa"
                | "id_dsa"
                | "aura-config.json"
                | "aura-tokens.json"
        ) {
            return true;
        }
        if part == ".docker"
            && components
                .get(idx + 1)
                .is_some_and(|next| next == "config.json")
        {
            return true;
        }
        if (part == ".env" || part.starts_with(".env."))
            && !matches!(
                part.as_str(),
                ".env.example" | ".env.sample" | ".env.template" | ".env.dist"
            )
        {
            return true;
        }
    }
    false
}

struct CanonicalMount {
    root: PathBuf,
    raw_root: PathBuf,
    read_only: bool,
}

fn collect_canonical_mounts(scope: &FsScope) -> Result<(PathBuf, Vec<CanonicalMount>), String> {
    let primary = canonical_root(&scope.primary_root)?;
    let mut mounts = Vec::with_capacity(1 + scope.extra_mounts.len());
    mounts.push(CanonicalMount {
        root: primary.clone(),
        raw_root: path_clean::PathClean::clean(&scope.primary_root),
        read_only: false,
    });
    for extra in &scope.extra_mounts {
        if let Ok(canon) = fs::canonicalize(&extra.path) {
            mounts.push(CanonicalMount {
                root: canon,
                raw_root: path_clean::PathClean::clean(&extra.path),
                read_only: extra.read_only,
            });
        }
    }
    // Longest-prefix match first so a read-only sub-mount inside a broader root takes precedence.
    mounts.sort_by(|a, b| {
        b.root
            .as_os_str()
            .len()
            .cmp(&a.root.as_os_str().len())
            .then_with(|| b.read_only.cmp(&a.read_only))
    });
    Ok((primary, mounts))
}

fn match_mount_lexical<'a>(mounts: &'a [CanonicalMount], path: &Path) -> Option<&'a CanonicalMount> {
    mounts
        .iter()
        .find(|mount| path.starts_with(&mount.root) || path.starts_with(&mount.raw_root))
}

fn match_mount_canonical<'a>(mounts: &'a [CanonicalMount], real: &Path) -> Option<&'a CanonicalMount> {
    mounts.iter().find(|mount| real.starts_with(&mount.root))
}

fn reject_if_sensitive(scope: &FsScope, path: &Path) -> Result<(), String> {
    if scope.protect_sensitive && is_sensitive_path(path) {
        return Err(
            "Access denied: Path matches a protected sensitive location (disable 'Protect Sensitive Paths' or switch to Power mode to override)."
                .into(),
        );
    }
    Ok(())
}

pub fn resolve_scoped_read_path(scope: &FsScope, target: &Path) -> Result<PathBuf, String> {
    let normalized = normalize_scoped_target(scope, target)?;
    if scope.unrestricted {
        let base = fs::canonicalize(&scope.primary_root).unwrap_or_else(|_| scope.primary_root.clone());
        let candidate = lexical_candidate(&base, &normalized);
        return fs::canonicalize(&candidate)
            .map_err(|error| format!("Path is unavailable: {error}"));
    }

    let (primary, mounts) = collect_canonical_mounts(scope)?;
    let candidate = lexical_candidate(&primary, &normalized);
    if match_mount_lexical(&mounts, &candidate).is_none() {
        return Err(
            "Access denied: Path resolves outside the configured Filesystem Root and Mounted Folders."
                .into(),
        );
    }
    reject_if_sensitive(scope, &candidate)?;
    let real =
        fs::canonicalize(&candidate).map_err(|error| format!("Path is unavailable: {error}"))?;
    if match_mount_canonical(&mounts, &real).is_none() {
        return Err(
            "Access denied: Path resolves outside the configured Filesystem Root and Mounted Folders."
                .into(),
        );
    }
    reject_if_sensitive(scope, &real)?;
    Ok(real)
}

pub fn resolve_scoped_write_path(scope: &FsScope, target: &Path) -> Result<PathBuf, String> {
    let normalized = normalize_scoped_target(scope, target)?;
    if scope.unrestricted {
        let base = fs::canonicalize(&scope.primary_root).unwrap_or_else(|_| scope.primary_root.clone());
        return Ok(lexical_candidate(&base, &normalized));
    }

    let (primary, mounts) = collect_canonical_mounts(scope)?;
    let candidate = lexical_candidate(&primary, &normalized);
    let lexical_mount = match_mount_lexical(&mounts, &candidate).ok_or_else(|| {
        "Access denied: Path resolves outside the configured Filesystem Root and Mounted Folders."
            .to_string()
    })?;
    if lexical_mount.read_only {
        return Err("Access denied: Mounted folder is configured as Read-Only.".into());
    }
    reject_if_sensitive(scope, &candidate)?;

    if fs::symlink_metadata(&candidate).is_ok() {
        let real = fs::canonicalize(&candidate)
            .map_err(|error| format!("Path is unavailable: {error}"))?;
        let real_mount = match_mount_canonical(&mounts, &real).ok_or_else(|| {
            "Access denied: Path resolves outside the configured Filesystem Root and Mounted Folders."
                .to_string()
        })?;
        if real_mount.read_only {
            return Err("Access denied: Mounted folder is configured as Read-Only.".into());
        }
        reject_if_sensitive(scope, &real)?;
        return Ok(candidate);
    }

    let mut ancestor = candidate
        .parent()
        .ok_or_else(|| "Path has no parent directory.".to_string())?;
    while fs::symlink_metadata(ancestor).is_err() {
        ancestor = ancestor
            .parent()
            .ok_or_else(|| "Unable to resolve a safe parent directory.".to_string())?;
    }
    let real_ancestor = fs::canonicalize(ancestor)
        .map_err(|error| format!("Parent directory is unavailable: {error}"))?;
    let ancestor_mount = match_mount_canonical(&mounts, &real_ancestor).ok_or_else(|| {
        "Access denied: Path resolves outside the configured Filesystem Root and Mounted Folders."
            .to_string()
    })?;
    if ancestor_mount.read_only {
        return Err("Access denied: Mounted folder is configured as Read-Only.".into());
    }
    reject_if_sensitive(scope, &real_ancestor)?;
    Ok(candidate)
}

fn has_restricted_shell_syntax_for_os(command: &str, windows_mode: bool) -> bool {
    let chars = command.chars().collect::<Vec<_>>();
    let mut index = 0;

    if windows_mode {
        let mut in_double_quotes = false;
        while index < chars.len() {
            let ch = chars[index];
            if ch == '\n' || ch == '\r' {
                return true;
            }
            if in_double_quotes {
                if ch == '"' {
                    in_double_quotes = false;
                } else if ch == '`'
                    || (ch == '$' && matches!(chars.get(index + 1), Some('(' | '{')))
                {
                    return true;
                }
            } else {
                match ch {
                    '"' => in_double_quotes = true,
                    ';' | '|' | '&' | '<' | '>' | '(' | ')' | '`' | '^' => return true,
                    '$' if matches!(chars.get(index + 1), Some('(' | '{' | '\'')) => return true,
                    _ => {}
                }
            }
            index += 1;
        }
        return false;
    }

    let mut quote = None::<char>;
    let mut escaped = false;

    while index < chars.len() {
        let ch = chars[index];
        if ch == '\n' || ch == '\r' {
            return true;
        }
        if escaped {
            escaped = false;
            index += 1;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            index += 1;
            continue;
        }
        match quote {
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                }
            }
            Some('"') => {
                if ch == '"' {
                    quote = None;
                } else if ch == '`'
                    || (ch == '$' && matches!(chars.get(index + 1), Some('(' | '{')))
                {
                    return true;
                }
            }
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                ';' | '|' | '&' | '<' | '>' | '(' | ')' | '`' => return true,
                '$' if matches!(chars.get(index + 1), Some('(' | '{' | '\'')) => return true,
                _ => {}
            },
            _ => unreachable!(),
        }
        index += 1;
    }
    false
}

#[derive(Debug, Clone)]
struct ShellWord {
    value: String,
    is_env_assignment: bool,
    has_expandable_dollar: bool,
}

fn is_valid_shell_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn tokenize_shell_words_for_os(input: &str, windows_mode: bool) -> Vec<ShellWord> {
    let chars = input.chars().collect::<Vec<_>>();
    let mut words = Vec::new();
    let mut index = 0;

    while index < chars.len() {
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() {
            break;
        }

        let mut value = String::new();
        let mut quote = None::<char>;
        let mut escaped = false;
        let mut plain_before_eq = true;
        let mut saw_eq = false;
        let mut is_env_assignment = false;
        let mut has_expandable_dollar = false;

        while index < chars.len() {
            let ch = chars[index];
            if !windows_mode {
                if escaped {
                    value.push(ch);
                    escaped = false;
                    if !saw_eq {
                        plain_before_eq = false;
                    }
                    index += 1;
                    continue;
                }
                if ch == '\\' && quote != Some('\'') {
                    escaped = true;
                    if !saw_eq {
                        plain_before_eq = false;
                    }
                    index += 1;
                    continue;
                }
            }
            match quote {
                Some('\'') if !windows_mode => {
                    if ch == '\'' {
                        quote = None;
                    } else {
                        value.push(ch);
                    }
                }
                Some('"') => {
                    if ch == '"' {
                        quote = None;
                    } else {
                        if ch == '$' || (windows_mode && ch == '%') {
                            has_expandable_dollar = true;
                        }
                        value.push(ch);
                    }
                }
                None => {
                    if ch.is_whitespace() {
                        break;
                    }
                    if ch == '"' || (!windows_mode && ch == '\'') {
                        quote = Some(ch);
                        if !saw_eq {
                            plain_before_eq = false;
                        }
                    } else {
                        if ch == '$' || (windows_mode && ch == '%') {
                            has_expandable_dollar = true;
                        }
                        if ch == '=' && !saw_eq {
                            saw_eq = true;
                            is_env_assignment = plain_before_eq && is_valid_shell_identifier(&value);
                        }
                        value.push(ch);
                    }
                }
                _ => unreachable!(),
            }
            index += 1;
        }

        words.push(ShellWord {
            value,
            is_env_assignment,
            has_expandable_dollar,
        });
    }

    words
}

fn command_basename_for_os(word: &str, windows_mode: bool) -> &str {
    let base = word.rsplit(['/', '\\']).next().unwrap_or(word);
    if windows_mode {
        let bytes = base.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return &base[2..];
        }
    }
    base
}

fn strip_windows_exec_ext(lower: &str) -> &str {
    for ext in [".exe", ".cmd", ".bat", ".com"] {
        if let Some(stripped) = lower.strip_suffix(ext) {
            if !stripped.is_empty() {
                return stripped;
            }
        }
    }
    lower
}

fn normalize_command_name_for_os(raw: &str, windows_mode: bool) -> String {
    let base = command_basename_for_os(raw.trim(), windows_mode);
    if !windows_mode {
        return base.to_string();
    }
    let lower = base.to_ascii_lowercase();
    strip_windows_exec_ext(&lower).to_string()
}

fn has_path_qualifier(raw: &str, windows_mode: bool) -> bool {
    if raw.contains('/') || raw.contains('\\') {
        return true;
    }
    if windows_mode {
        let bytes = raw.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return true;
        }
    }
    false
}

fn normalize_windows_full_path(raw: &str) -> String {
    let normalized = raw.trim().replace('/', "\\").to_ascii_lowercase();
    strip_windows_exec_ext(&normalized).to_string()
}

fn is_allowlisted_for_os(
    cmd_value: &str,
    allowlist: &HashSet<String>,
    windows_mode: bool,
) -> bool {
    if !windows_mode {
        return allowlist.contains(cmd_value);
    }
    let normalized_cmd_base = normalize_command_name_for_os(cmd_value, true);
    let normalized_cmd_path = normalize_windows_full_path(cmd_value);
    allowlist.iter().any(|entry| {
        let entry_trimmed = entry.trim();
        if has_path_qualifier(entry_trimmed, true) {
            normalize_windows_full_path(entry_trimmed) == normalized_cmd_path
        } else {
            normalize_command_name_for_os(entry_trimmed, true) == normalized_cmd_base
        }
    })
}

fn find_denylist_match_for_os(
    cmd_value: &str,
    denylist: &HashSet<String>,
    windows_mode: bool,
) -> Option<String> {
    if denylist.contains(cmd_value) {
        return Some(cmd_value.to_string());
    }
    if !windows_mode {
        let base = command_basename_for_os(cmd_value, false);
        if denylist.contains(base) {
            return Some(base.to_string());
        }
        return None;
    }
    let normalized_base = normalize_command_name_for_os(cmd_value, true);
    if denylist
        .iter()
        .any(|entry| normalize_command_name_for_os(entry, true) == normalized_base)
    {
        return Some(normalized_base);
    }
    None
}

fn prepend_words(tokens: &mut VecDeque<ShellWord>, extra: Vec<ShellWord>) {
    for word in extra.into_iter().rev() {
        tokens.push_front(word);
    }
}

fn consume_env_options(tokens: &mut VecDeque<ShellWord>, windows_mode: bool) {
    while let Some(front) = tokens.front() {
        let arg = front.value.as_str();
        if arg == "--" {
            tokens.pop_front();
            break;
        }
        if arg == "--split-string" {
            tokens.pop_front();
            if let Some(script) = tokens.pop_front() {
                prepend_words(tokens, tokenize_shell_words_for_os(&script.value, windows_mode));
            }
            continue;
        }
        if let Some(rest) = arg.strip_prefix("--split-string=") {
            let rest = rest.to_string();
            tokens.pop_front();
            prepend_words(tokens, tokenize_shell_words_for_os(&rest, windows_mode));
            continue;
        }
        if matches!(arg, "--unset" | "--chdir" | "--argv0") {
            tokens.pop_front();
            tokens.pop_front();
            continue;
        }
        if arg.starts_with("--") {
            tokens.pop_front();
            continue;
        }
        if arg.starts_with('-') && arg.len() > 1 {
            let arg_owned = tokens.pop_front().map(|w| w.value).unwrap_or_default();
            let mut chars = arg_owned[1..].char_indices();
            while let Some((offset, ch)) = chars.next() {
                match ch {
                    'S' => {
                        let inline = &arg_owned[1 + offset + ch.len_utf8()..];
                        let script = if !inline.is_empty() {
                            inline.to_string()
                        } else {
                            tokens.pop_front().map(|w| w.value).unwrap_or_default()
                        };
                        prepend_words(tokens, tokenize_shell_words_for_os(&script, windows_mode));
                        break;
                    }
                    'u' | 'C' | 'P' | 'a' => {
                        let inline = &arg_owned[1 + offset + ch.len_utf8()..];
                        if inline.is_empty() {
                            tokens.pop_front();
                        }
                        break;
                    }
                    _ => {}
                }
            }
            continue;
        }
        break;
    }
}

fn consume_command_options(tokens: &mut VecDeque<ShellWord>) {
    while let Some(front) = tokens.front() {
        let arg = front.value.as_str();
        if arg == "--" {
            tokens.pop_front();
            break;
        }
        if arg.starts_with('-') && arg.len() > 1 {
            tokens.pop_front();
            continue;
        }
        break;
    }
}

fn consume_exec_options(tokens: &mut VecDeque<ShellWord>) {
    while let Some(front) = tokens.front() {
        let arg = front.value.as_str();
        if arg == "--" {
            tokens.pop_front();
            break;
        }
        if arg == "-a" {
            tokens.pop_front();
            tokens.pop_front();
            continue;
        }
        if arg.starts_with('-') && arg.len() > 1 {
            let popped = tokens.pop_front().map(|w| w.value).unwrap_or_default();
            if popped.ends_with('a') {
                tokens.pop_front();
            }
            continue;
        }
        break;
    }
}

fn consume_cmd_options(tokens: &mut VecDeque<ShellWord>) -> Result<bool, String> {
    while let Some(front) = tokens.front() {
        let lower = front.value.to_ascii_lowercase();
        if lower == "/c" || lower == "/k" {
            tokens.pop_front();
            if tokens.len() == 1 {
                if let Some(script) = tokens.pop_front() {
                    if has_restricted_shell_syntax_for_os(&script.value, true) {
                        return Err(
                            "Shell chaining, redirection, grouping, or command substitution is not allowed under a restricted Shell Policy."
                                .into(),
                        );
                    }
                    prepend_words(tokens, tokenize_shell_words_for_os(&script.value, true));
                }
            }
            return Ok(true);
        }
        if lower.starts_with("/c") || lower.starts_with("/k") {
            let popped = tokens.pop_front().map(|w| w.value).unwrap_or_default();
            let rest = &popped[2..];
            if !rest.is_empty() {
                if has_restricted_shell_syntax_for_os(rest, true) {
                    return Err(
                        "Shell chaining, redirection, grouping, or command substitution is not allowed under a restricted Shell Policy."
                            .into(),
                    );
                }
                prepend_words(tokens, tokenize_shell_words_for_os(rest, true));
            }
            return Ok(true);
        }
        if lower.starts_with('/') && lower.len() > 1 {
            tokens.pop_front();
            continue;
        }
        break;
    }
    Ok(false)
}

fn consume_powershell_options(tokens: &mut VecDeque<ShellWord>) -> Result<bool, String> {
    while let Some(front) = tokens.front() {
        let lower = front.value.to_ascii_lowercase();
        if lower == "-command" || lower == "-c" {
            tokens.pop_front();
            if tokens.len() == 1 {
                if let Some(script) = tokens.pop_front() {
                    if has_restricted_shell_syntax_for_os(&script.value, true) {
                        return Err(
                            "Shell chaining, redirection, grouping, or command substitution is not allowed under a restricted Shell Policy."
                                .into(),
                        );
                    }
                    prepend_words(tokens, tokenize_shell_words_for_os(&script.value, true));
                }
            }
            return Ok(true);
        }
        if matches!(
            lower.as_str(),
            "-executionpolicy"
                | "-ep"
                | "-windowstyle"
                | "-w"
                | "-outputformat"
                | "-of"
                | "-inputformat"
                | "-if"
                | "-version"
                | "-v"
                | "-configurationname"
                | "-config"
                | "-workingdirectory"
                | "-wd"
        ) {
            tokens.pop_front();
            tokens.pop_front();
            continue;
        }
        if lower.starts_with('-') && lower.len() > 1 {
            if matches!(
                lower.as_str(),
                "-file" | "-f" | "-encodedcommand" | "-ec" | "-e"
            ) {
                return Ok(false);
            }
            tokens.pop_front();
            continue;
        }
        return Ok(true);
    }
    Ok(false)
}

fn validate_denylist_command_for_os(
    command: &str,
    denylist: &HashSet<String>,
    windows_mode: bool,
) -> Result<String, String> {
    let mut tokens: VecDeque<ShellWord> = tokenize_shell_words_for_os(command, windows_mode).into();
    let mut allow_env_assignments = true;

    for _ in 0..32 {
        while allow_env_assignments && tokens.front().is_some_and(|w| w.is_env_assignment) {
            tokens.pop_front();
        }
        let Some(cmd) = tokens.pop_front() else {
            return Err("Command cannot be empty.".into());
        };
        if cmd.value.is_empty() {
            return Err("Command cannot be empty.".into());
        }
        if cmd.has_expandable_dollar {
            return Err(
                "Dynamic variable expansion in command position is not allowed under Aura's denylist."
                    .into(),
            );
        }

        if let Some(matched) = find_denylist_match_for_os(&cmd.value, denylist, windows_mode) {
            return Err(format!(
                "Command '{matched}' is explicitly blocked by Aura's denylist."
            ));
        }

        let base = normalize_command_name_for_os(&cmd.value, windows_mode);
        match base.as_str() {
            "env" => {
                consume_env_options(&mut tokens, windows_mode);
                if tokens.is_empty() {
                    return Ok(base);
                }
                allow_env_assignments = true;
            }
            "command" => {
                consume_command_options(&mut tokens);
                if tokens.is_empty() {
                    return Ok(base);
                }
                allow_env_assignments = false;
            }
            "exec" => {
                consume_exec_options(&mut tokens);
                if tokens.is_empty() {
                    return Ok(base);
                }
                allow_env_assignments = false;
            }
            "cmd" if windows_mode => {
                if !consume_cmd_options(&mut tokens)? || tokens.is_empty() {
                    return Ok(base);
                }
                allow_env_assignments = false;
            }
            "powershell" | "pwsh" if windows_mode => {
                if !consume_powershell_options(&mut tokens)? || tokens.is_empty() {
                    return Ok(base);
                }
                allow_env_assignments = false;
            }
            _ => return Ok(base),
        }
    }

    Err("Command wrapper nesting exceeds the allowed limit under Aura's denylist.".into())
}

fn validate_shell_policy_for_os(
    command: &str,
    policy: &str,
    allowlist: &HashSet<String>,
    denylist: &HashSet<String>,
    windows_mode: bool,
) -> Result<String, String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("Command cannot be empty.".into());
    }

    match policy {
        "unrestricted" => {
            let tokens = tokenize_shell_words_for_os(command, windows_mode);
            let first = tokens
                .first()
                .map(|w| w.value.as_str())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Command cannot be empty.".to_string())?;
            Ok(first.to_string())
        }
        "allowlist" => {
            if has_restricted_shell_syntax_for_os(command, windows_mode) {
                return Err(
                    "Shell chaining, redirection, grouping, or command substitution is not allowed under a restricted Shell Policy."
                        .into(),
                );
            }
            let tokens = tokenize_shell_words_for_os(command, windows_mode);
            let Some(first) = tokens.first() else {
                return Err("Command cannot be empty.".into());
            };
            if first.value.is_empty() {
                return Err("Command cannot be empty.".into());
            }
            if first.has_expandable_dollar {
                return Err(
                    "Dynamic variable expansion in command position is not allowed under Aura's allowlist."
                        .into(),
                );
            }
            if !is_allowlisted_for_os(&first.value, allowlist, windows_mode) {
                let display = if windows_mode {
                    normalize_command_name_for_os(&first.value, true)
                } else {
                    first.value.clone()
                };
                return Err(format!(
                    "Command '{display}' is not in Aura's shell allowlist."
                ));
            }
            Ok(if windows_mode {
                normalize_command_name_for_os(&first.value, true)
            } else {
                first.value.clone()
            })
        }
        "denylist" => {
            if has_restricted_shell_syntax_for_os(command, windows_mode) {
                return Err(
                    "Shell chaining, redirection, grouping, or command substitution is not allowed under a restricted Shell Policy."
                        .into(),
                );
            }
            validate_denylist_command_for_os(command, denylist, windows_mode)
        }
        other => Err(format!("Unknown Aura Shell Policy '{other}'.")),
    }
}

pub fn validate_shell_policy(
    command: &str,
    policy: &str,
    allowlist: &HashSet<String>,
    denylist: &HashSet<String>,
) -> Result<String, String> {
    validate_shell_policy_for_os(
        command,
        policy,
        allowlist,
        denylist,
        cfg!(target_os = "windows"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricted_shell_rejects_chaining_and_substitution() {
        let allow = HashSet::from(["echo".to_string()]);
        let deny = HashSet::new();
        assert!(validate_shell_policy("echo ok", "allowlist", &allow, &deny).is_ok());
        assert!(validate_shell_policy("echo ok; uname -a", "allowlist", &allow, &deny).is_err());
        assert!(validate_shell_policy("echo $(uname)", "allowlist", &allow, &deny).is_err());
        assert!(validate_shell_policy("echo 'a;b'", "allowlist", &allow, &deny).is_ok());
        assert!(validate_shell_policy("echo \"${HOME}\"", "allowlist", &allow, &deny).is_err());
        assert!(validate_shell_policy("echo \"${IFS}\"", "denylist", &allow, &deny).is_err());
        assert!(validate_shell_policy("echo '${HOME}'", "allowlist", &allow, &deny).is_ok());
        assert!(validate_shell_policy("echo \"\\${HOME}\"", "allowlist", &allow, &deny).is_ok());
        assert!(validate_shell_policy("echo $'\\x72\\x6d'", "denylist", &allow, &deny).is_err());
    }

    #[test]
    fn denylist_normalizes_paths_quotes_env_and_wrappers() {
        let allow = HashSet::new();
        let deny = HashSet::from(["rm".to_string(), "sudo".to_string()]);

        assert!(validate_shell_policy("echo ok", "denylist", &allow, &deny).is_ok());
        assert!(validate_shell_policy("rm -rf /", "denylist", &allow, &deny).is_err());
        assert!(validate_shell_policy("/bin/rm -rf /", "denylist", &allow, &deny).is_err());
        assert!(validate_shell_policy("./rm file.txt", "denylist", &allow, &deny).is_err());
        assert!(validate_shell_policy("'rm' file.txt", "denylist", &allow, &deny).is_err());
        assert!(validate_shell_policy("\"rm\" file.txt", "denylist", &allow, &deny).is_err());
        assert!(validate_shell_policy("\\rm file.txt", "denylist", &allow, &deny).is_err());
        assert!(validate_shell_policy("r\\m file.txt", "denylist", &allow, &deny).is_err());
        assert!(validate_shell_policy("'r'm file.txt", "denylist", &allow, &deny).is_err());
        assert!(validate_shell_policy("/bin/'rm' file.txt", "denylist", &allow, &deny).is_err());
        assert!(
            validate_shell_policy("FOO=1 BAR=\"a b\" /bin/rm -rf", "denylist", &allow, &deny)
                .is_err()
        );
        assert!(validate_shell_policy("env rm -rf", "denylist", &allow, &deny).is_err());
        assert!(
            validate_shell_policy("env -i -u HOME PATH=/bin /bin/rm", "denylist", &allow, &deny)
                .is_err()
        );
        assert!(
            validate_shell_policy("env -S \"/bin/rm -rf\"", "denylist", &allow, &deny).is_err()
        );
        assert!(validate_shell_policy("command -p /bin/rm", "denylist", &allow, &deny).is_err());
        assert!(validate_shell_policy("exec -a decoy /usr/bin/sudo", "denylist", &allow, &deny).is_err());
        assert!(
            validate_shell_policy(
                "FOO=1 command -p env -i \\rm -rf",
                "denylist",
                &allow,
                &deny
            )
            .is_err()
        );
        assert!(validate_shell_policy("A=rm $A", "denylist", &allow, &deny).is_err());

        assert!(validate_shell_policy("FOO=1 echo ok", "denylist", &allow, &deny).is_ok());
        assert!(validate_shell_policy("env echo ok", "denylist", &allow, &deny).is_ok());
        assert!(validate_shell_policy("command -v echo", "denylist", &allow, &deny).is_ok());
        assert!(validate_shell_policy("echo $HOME", "denylist", &allow, &deny).is_ok());

        let deny_env = HashSet::from(["env".to_string()]);
        assert!(validate_shell_policy("env echo ok", "denylist", &allow, &deny_env).is_err());
    }

    #[test]
    fn pi_path_normalization_blocks_at_tilde_and_file_url_escapes() {
        let base = std::env::temp_dir().join(format!("aura-pi-path-{}", uuid::Uuid::new_v4()));
        let root = base.join("root");
        let outside = base.join("outside");
        fs::create_dir_all(&root).expect("root");
        fs::create_dir_all(&outside).expect("outside");
        fs::write(root.join("inside.txt"), "ok").expect("inside");
        fs::write(outside.join("secret.txt"), "secret").expect("secret");
        let canon_root = fs::canonicalize(&root).expect("canon root");

        assert!(resolve_existing_path(&root, Path::new("@/tmp/x")).is_err());
        assert!(resolve_existing_path(&root, Path::new("@../outside/secret.txt")).is_err());
        assert!(resolve_existing_path(&root, Path::new("~/outside")).is_err());
        assert!(resolve_existing_path(&root, Path::new("@~/outside")).is_err());
        assert!(resolve_existing_path(&root, Path::new("~")).is_err());
        assert!(resolve_existing_path(&root, Path::new("file:///tmp/x")).is_err());
        assert!(resolve_existing_path(&root, Path::new("@file:///tmp/x")).is_err());
        assert!(resolve_existing_path(&root, Path::new("file://evil.com/tmp/x")).is_err());

        assert!(resolve_write_path(&root, Path::new("@/tmp/x")).is_err());
        assert!(resolve_write_path(&root, Path::new("@../outside/new.txt")).is_err());
        assert!(resolve_write_path(&root, Path::new("~/outside/new.txt")).is_err());
        assert!(resolve_write_path(&root, Path::new("file:///tmp/x")).is_err());

        let inside_url = url::Url::from_file_path(canon_root.join("inside.txt"))
            .expect("file url")
            .to_string();
        assert!(resolve_existing_path(&root, Path::new("@inside.txt")).is_ok());
        assert!(resolve_existing_path(&root, Path::new(&inside_url)).is_ok());

        let _ = fs::remove_dir_all(base);
    }

    #[cfg(unix)]
    #[test]
    fn existing_path_rejects_symlink_escape() {
        use std::os::unix::fs::symlink;

        let base = std::env::temp_dir().join(format!("aura-security-{}", uuid::Uuid::new_v4()));
        let root = base.join("root");
        let outside = base.join("outside");
        fs::create_dir_all(&root).expect("root");
        fs::create_dir_all(&outside).expect("outside");
        fs::write(outside.join("secret.txt"), "secret").expect("secret");
        symlink(outside.join("secret.txt"), root.join("link.txt")).expect("symlink");

        assert!(resolve_existing_path(&root, Path::new("link.txt")).is_err());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn windows_tokenization_preserves_backslashes_and_quoted_paths() {
        let words = tokenize_shell_words_for_os(r"C:\Windows\System32\cmd.exe /c whoami", true);
        let values: Vec<&str> = words.iter().map(|w| w.value.as_str()).collect();
        assert_eq!(values, vec![r"C:\Windows\System32\cmd.exe", "/c", "whoami"]);

        let quoted =
            tokenize_shell_words_for_os(r#""C:\Program Files\Git\bin\git.exe" status"#, true);
        let quoted_values: Vec<&str> = quoted.iter().map(|w| w.value.as_str()).collect();
        assert_eq!(
            quoted_values,
            vec![r"C:\Program Files\Git\bin\git.exe", "status"]
        );

        let trailing_backslash =
            tokenize_shell_words_for_os(r#""C:\Users\alice\" next"#, true);
        let trailing_values: Vec<&str> = trailing_backslash.iter().map(|w| w.value.as_str()).collect();
        assert_eq!(trailing_values, vec![r"C:\Users\alice\", "next"]);
    }

    #[test]
    fn windows_allowlist_normalizes_paths_case_and_extensions() {
        let allow = HashSet::from(["git".to_string(), "npm.cmd".to_string(), "more".to_string()]);
        let deny = HashSet::new();

        assert_eq!(
            validate_shell_policy_for_os(
                r#""C:\Program Files\Git\bin\git.exe" status"#,
                "allowlist",
                &allow,
                &deny,
                true,
            )
            .unwrap(),
            "git"
        );
        assert!(validate_shell_policy_for_os(
            "GIT.EXE log --format=%H",
            "allowlist",
            &allow,
            &deny,
            true,
        )
        .is_ok());
        assert!(validate_shell_policy_for_os(
            r"C:\nodejs\npm.cmd test",
            "allowlist",
            &allow,
            &deny,
            true,
        )
        .is_ok());
        assert!(validate_shell_policy_for_os(
            r"C:\Tools\NPM.BAT run build",
            "allowlist",
            &allow,
            &deny,
            true,
        )
        .is_ok());
        assert!(validate_shell_policy_for_os(
            "MORE.COM README.md",
            "allowlist",
            &allow,
            &deny,
            true,
        )
        .is_ok());

        // Unlisted commands and cmd.exe metacharacter bypasses are rejected.
        assert!(validate_shell_policy_for_os(
            r"C:\Windows\System32\cmd.exe /c dir",
            "allowlist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "%COMSPEC% /c dir",
            "allowlist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "git status & whoami",
            "allowlist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "git status 'a&whoami'",
            "allowlist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "g^it status",
            "allowlist",
            &allow,
            &deny,
            true,
        )
        .is_err());

        // Path-qualified allowlist entry requires matching directory.
        let path_allow = HashSet::from([r"C:\Program Files\Git\bin\git.exe".to_string()]);
        assert!(validate_shell_policy_for_os(
            r#""C:\Program Files\Git\bin\GIT.EXE" status"#,
            "allowlist",
            &path_allow,
            &deny,
            true,
        )
        .is_ok());
        assert!(validate_shell_policy_for_os(
            r"C:\Temp\git.exe status",
            "allowlist",
            &path_allow,
            &deny,
            true,
        )
        .is_err());
    }

    #[test]
    fn windows_denylist_blocks_paths_case_extensions_and_wrappers() {
        let allow = HashSet::new();
        let deny = HashSet::from([
            "cmd".to_string(),
            "PowerShell.EXE".to_string(),
            "rm".to_string(),
            "del".to_string(),
        ]);

        assert!(validate_shell_policy_for_os(
            r"C:\Windows\System32\cmd.exe /c whoami",
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            r#""C:\Windows\System32\CMD.EXE" /c dir"#,
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "cmd.exe",
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "powershell.exe -Command whoami",
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            r"C:\Tools\RM.EXE -rf C:\temp",
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "C:rm.exe file.txt",
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "del.cmd file.txt",
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "DEL.BAT file.txt",
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            r"env.exe C:\Tools\rm.exe file.txt",
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "%COMSPEC% /c whoami",
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_err());

        // Safe commands with Windows paths, % args, or quoted ^ still succeed.
        assert!(validate_shell_policy_for_os(
            r#""C:\Program Files\Git\bin\git.exe" log --format=%H"#,
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_ok());
        assert!(validate_shell_policy_for_os(
            r#"echo "HEAD^""#,
            "denylist",
            &allow,
            &deny,
            true,
        )
        .is_ok());

        // Wrapper inspection when cmd/powershell itself is not denylisted.
        let inner_deny = HashSet::from(["del".to_string()]);
        assert!(validate_shell_policy_for_os(
            "cmd.exe /c del secret.txt",
            "denylist",
            &allow,
            &inner_deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            r#"cmd.exe /c "del secret.txt""#,
            "denylist",
            &allow,
            &inner_deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            r#"powershell.exe -NoProfile -Command "del secret.txt""#,
            "denylist",
            &allow,
            &inner_deny,
            true,
        )
        .is_err());
        assert!(validate_shell_policy_for_os(
            "cmd.exe /c echo ok",
            "denylist",
            &allow,
            &inner_deny,
            true,
        )
        .is_ok());
    }

    #[test]
    fn unix_mode_retains_strict_posix_escaping_and_case_sensitivity() {
        let allow = HashSet::from(["git".to_string()]);
        let deny = HashSet::from(["rm".to_string()]);

        assert!(validate_shell_policy_for_os("GIT status", "allowlist", &allow, &deny, false).is_err());
        assert!(validate_shell_policy_for_os("git.exe status", "allowlist", &allow, &deny, false).is_err());
        assert!(validate_shell_policy_for_os("/usr/bin/git status", "allowlist", &allow, &deny, false).is_err());
        assert!(validate_shell_policy_for_os(r"\rm file.txt", "denylist", &allow, &deny, false).is_err());
        assert!(validate_shell_policy_for_os(r"r\m file.txt", "denylist", &allow, &deny, false).is_err());
        assert!(validate_shell_policy_for_os(r#"echo "\${HOME}""#, "allowlist", &HashSet::from(["echo".to_string()]), &deny, false).is_ok());
    }

    #[test]
    fn scoped_mounts_support_aliases_readonly_and_lazy_unrestricted_mode() {
        let temp = std::env::temp_dir().join(format!("aura-scope-test-{}", uuid::Uuid::new_v4()));
        let primary = temp.join("primary");
        let extra_rw = temp.join("docs");
        let extra_ro = primary.join("locked");
        let outside = temp.join("outside");
        fs::create_dir_all(&extra_ro).unwrap();
        fs::create_dir_all(&extra_rw).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(extra_rw.join("readme.md"), "docs").unwrap();
        fs::write(extra_ro.join("secret.txt"), "ro").unwrap();
        fs::write(outside.join("other.txt"), "outside").unwrap();
        fs::write(primary.join(".env"), "API_KEY=1").unwrap();
        fs::write(primary.join(".env.example"), "API_KEY=example").unwrap();

        let scoped = FsScope {
            primary_root: primary.clone(),
            extra_mounts: vec![
                MountedFolder {
                    path: extra_rw.clone(),
                    alias: "docs".into(),
                    read_only: false,
                },
                MountedFolder {
                    path: extra_ro.clone(),
                    alias: "locked".into(),
                    read_only: true,
                },
            ],
            protect_sensitive: true,
            unrestricted: false,
        };

        // Extra mount reachable by both @alias and absolute path
        assert!(resolve_scoped_read_path(&scoped, Path::new("@docs/readme.md")).is_ok());
        assert!(resolve_scoped_write_path(&scoped, Path::new("@docs/new.md")).is_ok());
        assert!(resolve_scoped_read_path(&scoped, &extra_rw.join("readme.md")).is_ok());

        // Read-only sub-mount inside primary root allows reads but blocks writes
        assert!(resolve_scoped_read_path(&scoped, Path::new("@locked/secret.txt")).is_ok());
        assert!(resolve_scoped_write_path(&scoped, Path::new("@locked/secret.txt")).is_err());
        assert!(resolve_scoped_write_path(&scoped, &extra_ro.join("new.txt")).is_err());

        // Sensitive paths blocked when protect_sensitive = true, examples allowed
        assert!(resolve_scoped_read_path(&scoped, Path::new(".env")).is_err());
        assert!(resolve_scoped_read_path(&scoped, Path::new(".env.example")).is_ok());

        // Outside path blocked in Standard mode
        assert!(resolve_scoped_read_path(&scoped, &outside.join("other.txt")).is_err());

        // Power / Lazy unrestricted mode bypasses folder bounds and sensitive guard
        let mut lazy = scoped.clone();
        lazy.unrestricted = true;
        assert!(resolve_scoped_read_path(&lazy, &outside.join("other.txt")).is_ok());
        assert!(resolve_scoped_read_path(&lazy, Path::new(".env")).is_ok());
        assert!(resolve_scoped_write_path(&lazy, &extra_ro.join("override.txt")).is_ok());

        let _ = fs::remove_dir_all(&temp);
    }
}
