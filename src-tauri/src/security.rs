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

fn ensure_inside(root: &Path, candidate: &Path) -> Result<(), String> {
    if candidate.starts_with(root) {
        Ok(())
    } else {
        Err("Access denied: Path resolves outside the configured Filesystem Root.".into())
    }
}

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

fn has_restricted_shell_syntax(command: &str) -> bool {
    let mut quote = None::<char>;
    let mut escaped = false;
    let chars = command.chars().collect::<Vec<_>>();
    let mut index = 0;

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

fn tokenize_shell_words(input: &str) -> Vec<ShellWord> {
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
            match quote {
                Some('\'') => {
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
                        if ch == '$' {
                            has_expandable_dollar = true;
                        }
                        value.push(ch);
                    }
                }
                None => {
                    if ch.is_whitespace() {
                        break;
                    }
                    if ch == '\'' || ch == '"' {
                        quote = Some(ch);
                        if !saw_eq {
                            plain_before_eq = false;
                        }
                    } else {
                        if ch == '$' {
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

fn command_basename(word: &str) -> &str {
    word.rsplit(['/', '\\']).next().unwrap_or(word)
}

fn prepend_words(tokens: &mut VecDeque<ShellWord>, extra: Vec<ShellWord>) {
    for word in extra.into_iter().rev() {
        tokens.push_front(word);
    }
}

fn consume_env_options(tokens: &mut VecDeque<ShellWord>) {
    while let Some(front) = tokens.front() {
        let arg = front.value.as_str();
        if arg == "--" {
            tokens.pop_front();
            break;
        }
        if arg == "--split-string" {
            tokens.pop_front();
            if let Some(script) = tokens.pop_front() {
                prepend_words(tokens, tokenize_shell_words(&script.value));
            }
            continue;
        }
        if let Some(rest) = arg.strip_prefix("--split-string=") {
            let rest = rest.to_string();
            tokens.pop_front();
            prepend_words(tokens, tokenize_shell_words(&rest));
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
                        prepend_words(tokens, tokenize_shell_words(&script));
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

fn validate_denylist_command(command: &str, denylist: &HashSet<String>) -> Result<String, String> {
    let mut tokens: VecDeque<ShellWord> = tokenize_shell_words(command).into();
    let mut allow_env_assignments = true;

    for _ in 0..32 {
        while allow_env_assignments && tokens.front().is_some_and(|w| w.is_env_assignment) {
            tokens.pop_front();
        }
        let Some(cmd) = tokens.pop_front() else {
            return Err("Command cannot be empty.".into());
        };
        if cmd.has_expandable_dollar {
            return Err(
                "Dynamic variable expansion in command position is not allowed under Aura's denylist."
                    .into(),
            );
        }

        let base = command_basename(&cmd.value);
        if denylist.contains(&cmd.value) {
            return Err(format!(
                "Command '{}' is explicitly blocked by Aura's denylist.",
                cmd.value
            ));
        }
        if denylist.contains(base) {
            return Err(format!(
                "Command '{base}' is explicitly blocked by Aura's denylist."
            ));
        }

        match base {
            "env" => {
                consume_env_options(&mut tokens);
                if tokens.is_empty() {
                    return Ok("env".to_string());
                }
                allow_env_assignments = true;
            }
            "command" => {
                consume_command_options(&mut tokens);
                if tokens.is_empty() {
                    return Ok("command".to_string());
                }
                allow_env_assignments = false;
            }
            "exec" => {
                consume_exec_options(&mut tokens);
                if tokens.is_empty() {
                    return Ok("exec".to_string());
                }
                allow_env_assignments = false;
            }
            _ => return Ok(base.to_string()),
        }
    }

    Err("Command wrapper nesting exceeds the allowed limit under Aura's denylist.".into())
}

pub fn validate_shell_policy(
    command: &str,
    policy: &str,
    allowlist: &HashSet<String>,
    denylist: &HashSet<String>,
) -> Result<String, String> {
    let command = command.trim();
    let base = command.split_whitespace().next().unwrap_or_default();
    if base.is_empty() {
        return Err("Command cannot be empty.".into());
    }

    match policy {
        "unrestricted" => Ok(base.to_string()),
        "allowlist" => {
            if has_restricted_shell_syntax(command) {
                return Err(
                    "Shell chaining, redirection, grouping, or command substitution is not allowed under a restricted Shell Policy."
                        .into(),
                );
            }
            if !allowlist.contains(base) {
                return Err(format!(
                    "Command '{base}' is not in Aura's shell allowlist."
                ));
            }
            Ok(base.to_string())
        }
        "denylist" => {
            if has_restricted_shell_syntax(command) {
                return Err(
                    "Shell chaining, redirection, grouping, or command substitution is not allowed under a restricted Shell Policy."
                        .into(),
                );
            }
            validate_denylist_command(command, denylist)
        }
        other => Err(format!("Unknown Aura Shell Policy '{other}'.")),
    }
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
}
