use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    RwLock,
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityProfile {
    ReadOnly,
    Standard,
    Power,
}

impl SecurityProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "readonly",
            Self::Standard => "standard",
            Self::Power => "power",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "readonly" | "read-only" | "read_only" => Self::ReadOnly,
            "standard" => Self::Standard,
            _ => Self::Power,
        }
    }
}

/// Centralized, fail-closed real-time safety control plane shared across
/// HTTP middleware, native MCP handlers, Pi QuickJS reverse IPC, and the tray.
pub struct SafetyControl {
    kill_switch: AtomicBool,
    profile: RwLock<SecurityProfile>,
    active_cancel: RwLock<CancellationToken>,
}

impl SafetyControl {
    pub fn new(initial_profile: SecurityProfile) -> Self {
        Self {
            kill_switch: AtomicBool::new(false),
            profile: RwLock::new(initial_profile),
            active_cancel: RwLock::new(CancellationToken::new()),
        }
    }

    pub fn is_kill_switch_engaged(&self) -> bool {
        self.kill_switch.load(Ordering::SeqCst)
    }

    /// Engages or disengages the emergency Kill Switch.
    /// Engaging immediately cancels all in-flight Shell and Pi/QuickJS executions.
    pub fn set_kill_switch(&self, engaged: bool) -> bool {
        let prev = self.kill_switch.swap(engaged, Ordering::SeqCst);
        let mut guard = self
            .active_cancel
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if engaged {
            guard.cancel();
        } else if guard.is_cancelled() {
            *guard = CancellationToken::new();
        }
        prev != engaged
    }

    pub fn profile(&self) -> SecurityProfile {
        *self
            .profile
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_profile(&self, profile: SecurityProfile) -> bool {
        let mut guard = self
            .profile
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let changed = *guard != profile;
        *guard = profile;
        changed
    }

    /// Returns a child token bound to the current Kill Switch lifecycle.
    /// If Kill Switch is already engaged, the returned token is already cancelled.
    pub fn active_cancel_token(&self) -> CancellationToken {
        let guard = self
            .active_cancel
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.child_token()
    }

    pub fn effective_shell_policy<'a>(&self, configured: &'a str) -> &'a str {
        match self.profile() {
            SecurityProfile::ReadOnly => "deny",
            SecurityProfile::Standard => configured,
            SecurityProfile::Power => "unrestricted",
        }
    }

    /// True when Aura is in Power ("Lazy / Full Access") mode: all shell commands
    /// and local filesystem paths are unrestricted.
    pub fn is_unrestricted_power(&self) -> bool {
        self.profile() == SecurityProfile::Power
    }

    /// Hardcoded Aura-verified read-only allowlist.
    /// Never trusts external/sub-MCP `readOnlyHint` annotations.
    pub fn is_verified_read_only_tool(name: &str) -> bool {
        matches!(
            name,
            "read_file"
                | "list_directory"
                | "list_skills"
                | "read_skill"
                | "aura_config"
                | "codemode"
                | "read"
                | "ls"
                | "find"
                | "grep"
                | "ffgrep"
                | "ast_grep_search"
                | "lsp_navigation"
                | "list_mcp_resources"
                | "list_mcp_resource_templates"
                | "read_mcp_resource"
        )
    }

    pub fn is_tool_visible_in_list(&self, name: &str) -> bool {
        match self.profile() {
            SecurityProfile::ReadOnly => Self::is_verified_read_only_tool(name),
            SecurityProfile::Standard | SecurityProfile::Power => true,
        }
    }

    /// Fail-closed arbitration gate invoked before every native tool call,
    /// direct Pi tool call, and QuickJS nested reverse-IPC tool call.
    pub fn check_tool_call(&self, name: &str, args: &Value) -> Result<(), String> {
        if self.is_kill_switch_engaged() {
            return Err(
                "Aura emergency Kill Switch is engaged. All MCP tool execution is paused.".into(),
            );
        }
        if self.profile() == SecurityProfile::ReadOnly {
            if !Self::is_verified_read_only_tool(name) {
                return Err(format!(
                    "Tool '{name}' is blocked while Aura is in Read-Only safety profile."
                ));
            }
            if name == "aura_config" {
                let action = args
                    .get("action")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or_default();
                if !matches!(action, "tree" | "get") {
                    return Err(format!(
                        "aura_config action '{action}' is blocked while Aura is in Read-Only safety profile."
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Value {
        let profile = self.profile();
        json!({
            "killSwitch": self.is_kill_switch_engaged(),
            "securityProfile": profile.as_str(),
            "readOnly": profile == SecurityProfile::ReadOnly,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_switch_cancels_active_tokens_and_resets_cleanly() {
        let safety = SafetyControl::new(SecurityProfile::Standard);
        let token_before = safety.active_cancel_token();
        assert!(!token_before.is_cancelled());

        assert!(safety.set_kill_switch(true));
        assert!(safety.is_kill_switch_engaged());
        assert!(token_before.is_cancelled());
        assert!(safety.active_cancel_token().is_cancelled());
        assert!(safety.check_tool_call("read_file", &json!({})).is_err());

        assert!(safety.set_kill_switch(false));
        assert!(!safety.is_kill_switch_engaged());
        let token_after = safety.active_cancel_token();
        assert!(!token_after.is_cancelled());
        assert!(safety.check_tool_call("read_file", &json!({})).is_ok());
    }

    #[test]
    fn readonly_profile_enforces_hardcoded_allowlist_and_blocks_external_mcp() {
        let safety = SafetyControl::new(SecurityProfile::ReadOnly);

        assert!(safety.check_tool_call("read_file", &json!({})).is_ok());
        assert!(safety.check_tool_call("read", &json!({})).is_ok());
        assert!(safety.check_tool_call("codemode", &json!({})).is_ok());
        assert!(safety
            .check_tool_call("aura_config", &json!({"action": "tree"}))
            .is_ok());
        assert!(safety
            .check_tool_call("aura_config", &json!({"action": "get", "path": "/runtime"}))
            .is_ok());

        // Mutations, shell, and all external sub-MCP tools must fail closed.
        assert!(safety
            .check_tool_call("aura_config", &json!({"action": "set", "path": "/mcp/instructions"}))
            .is_err());
        assert!(safety
            .check_tool_call("aura_config", &json!({"action": "reload"}))
            .is_err());
        assert!(safety.check_tool_call("write_file", &json!({})).is_err());
        assert!(safety.check_tool_call("execute_shell", &json!({})).is_err());
        assert!(safety.check_tool_call("replace", &json!({})).is_err());
        assert!(safety.check_tool_call("bash", &json!({})).is_err());
        assert!(safety
            .check_tool_call("mcp__github__list_issues", &json!({}))
            .is_err());

        assert_eq!(safety.effective_shell_policy("unrestricted"), "deny");
    }

    #[test]
    fn power_and_standard_profiles_map_shell_policy_correctly() {
        let safety = SafetyControl::new(SecurityProfile::Standard);
        assert_eq!(safety.effective_shell_policy("allowlist"), "allowlist");
        assert_eq!(safety.effective_shell_policy("deny"), "deny");

        safety.set_profile(SecurityProfile::Power);
        assert_eq!(safety.effective_shell_policy("allowlist"), "unrestricted");
        assert_eq!(safety.effective_shell_policy("deny"), "unrestricted");
    }
}
