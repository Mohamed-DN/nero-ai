//! Deterministic Agent Lifecycle Hooks Engine (v6.0).
//!
//! Combines Claude Code's granular lifecycle hooks (`SessionStart`, `PreToolUse`,
//! `PostToolUse`, `OnError`, `PreCompact`, `Stop`, `SubagentStop`) with NERO's
//! zero-trust governance, SQL AST guard, secret redaction, and anti-premature-stop
//! `/goal` verification gates.

use jiff::Timestamp;
use nero_sentinel::sql_guard::{inspect_sql, SqlGuardMode};
use serde::{Deserialize, Serialize};
use std::sync::RwLock;
use std::time::Duration;
use uuid::Uuid;

/// Every lifecycle transition point in an autonomous NERO agent run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookEvent {
    SessionStart,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    OnError,
    PreCompact,
    /// Fired whenever an agent claims a `/goal` run is done; returning `BlockStop`
    /// injects continuation instructions back into the loop so the agent never stops prematurely.
    Stop,
    SubagentStop,
    SessionEnd,
}

/// Action taken by a hook implementation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HookHandler {
    /// Enforces `SecretReadOnly` (blocks memory writes) and `Detached` (blocks ALL memory reads & writes).
    BuiltinMemoryIsolationGuard,
    /// Blocks dangerous SQL payloads on `PreToolUse` via `nero-sentinel::sql_guard`.
    BuiltinSqlReadOnlyGuard,
    /// Redacts API tokens/passwords from tool outputs on `PostToolUse`.
    BuiltinSecretRedactor,
    /// Enforces that all required acceptance criteria pass before `Stop` is allowed.
    BuiltinGoalCompletionGate,
    /// Blocks any tool matching a glob prefix (e.g. `prod.*`, `governance.*`).
    BuiltinDenyToolPrefix { prefix: String, reason: String },
    /// Dispatches JSON hook payload to a local/allowlisted HTTP webhook (e.g. n8n / notifier).
    Webhook { url: String, timeout_ms: u64 },
}

/// Declarative registered hook rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookSpec {
    pub id: String,
    pub event: HookEvent,
    /// Optional tool name pattern (`"*"`, `"sandbox.*"`, or exact tool name).
    pub tool_matcher: String,
    /// Lower priority executes first.
    pub priority: u16,
    pub enabled: bool,
    pub description: String,
    pub handler: HookHandler,
}

/// Input context delivered to hooks when an event fires.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookInvocation {
    pub run_id: String,
    pub agent: String,
    pub event: HookEvent,
    pub tool_name: Option<String>,
    #[serde(default)]
    pub payload: serde_json::Value,
    /// For `Stop` events: list of unmet acceptance criteria blocking completion.
    #[serde(default)]
    pub unmet_criteria: Vec<String>,
}

/// Outcome returned by evaluating all matching hooks in priority order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookVerdictKind {
    Allow,
    Deny,
    /// Specifically for `Stop` / `SubagentStop`: reject early termination and force continuation.
    BlockStop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookEvaluation {
    pub evaluation_id: String,
    pub event: HookEvent,
    pub verdict: HookVerdictKind,
    pub matched_hooks: Vec<String>,
    pub reasons: Vec<String>,
    pub updated_payload: serde_json::Value,
    pub evaluated_at: Timestamp,
}

/// Thread-safe Lifecycle Hooks Registry & Async Evaluator.
pub struct HookEngine {
    hooks: RwLock<Vec<HookSpec>>,
    history: RwLock<Vec<HookEvaluation>>,
    http: reqwest::Client,
}

impl HookEngine {
    #[must_use]
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let engine = Self {
            hooks: RwLock::new(Vec::new()),
            history: RwLock::new(Vec::new()),
            http,
        };
        engine.seed_default_hooks();
        engine
    }

    fn seed_default_hooks(&self) {
        for h in [
            HookSpec {
                id: "hook-pretool-memory-isolation".to_string(),
                event: HookEvent::PreToolUse,
                tool_matcher: "*".to_string(),
                priority: 1,
                enabled: true,
                description: "Hard-blocks memory writes in secret_readonly mode and ALL memory access in detached mode.".to_string(),
                handler: HookHandler::BuiltinMemoryIsolationGuard,
            },
            HookSpec {
                id: "hook-pretool-sql-guard".to_string(),
                event: HookEvent::PreToolUse,
                tool_matcher: "*sql*".to_string(),
                priority: 10,
                enabled: true,
                description: "Blocks destructive or stacked SQL before any DB tool executes."
                    .to_string(),
                handler: HookHandler::BuiltinSqlReadOnlyGuard,
            },
            HookSpec {
                id: "hook-pretool-governance-lock".to_string(),
                event: HookEvent::PreToolUse,
                tool_matcher: "governance.*".to_string(),
                priority: 5,
                enabled: true,
                description: "Hard-blocks autonomous agents from mutating governance/policies."
                    .to_string(),
                handler: HookHandler::BuiltinDenyToolPrefix {
                    prefix: "governance.".to_string(),
                    reason: "governance_immutable_for_autonomous_agents".to_string(),
                },
            },
            HookSpec {
                id: "hook-posttool-secret-redactor".to_string(),
                event: HookEvent::PostToolUse,
                tool_matcher: "*".to_string(),
                priority: 20,
                enabled: true,
                description: "Redacts bearer tokens, API keys, and passwords from tool outputs."
                    .to_string(),
                handler: HookHandler::BuiltinSecretRedactor,
            },
            HookSpec {
                id: "hook-stop-goal-gate".to_string(),
                event: HookEvent::Stop,
                tool_matcher: "*".to_string(),
                priority: 10,
                enabled: true,
                description:
                    "Prevents premature stopping until all /goal acceptance criteria pass."
                        .to_string(),
                handler: HookHandler::BuiltinGoalCompletionGate,
            },
        ] {
            self.register(h);
        }
    }

    pub fn register(&self, spec: HookSpec) {
        let mut guard = self.hooks.write().unwrap_or_else(|e| e.into_inner());
        guard.retain(|existing| existing.id != spec.id);
        guard.push(spec);
        guard.sort_by_key(|h| (h.priority, h.id.clone()));
    }

    pub fn list(&self) -> Vec<HookSpec> {
        self.hooks.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn recent_history(&self, limit: usize) -> Vec<HookEvaluation> {
        let guard = self.history.read().unwrap_or_else(|e| e.into_inner());
        guard.iter().rev().take(limit.max(1)).cloned().collect()
    }

    /// Fires all enabled hooks matching `inv.event` and `inv.tool_name` in priority order.
    pub async fn fire(&self, inv: &HookInvocation) -> HookEvaluation {
        let candidates: Vec<HookSpec> = {
            let guard = self.hooks.read().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .filter(|h| {
                    h.enabled
                        && h.event == inv.event
                        && matches_tool(&h.tool_matcher, inv.tool_name.as_deref())
                })
                .cloned()
                .collect()
        };

        let mut verdict = HookVerdictKind::Allow;
        let mut matched_hooks = Vec::new();
        let mut reasons = Vec::new();
        let mut payload = inv.payload.clone();

        for hook in candidates {
            matched_hooks.push(hook.id.clone());
            match &hook.handler {
                HookHandler::BuiltinMemoryIsolationGuard => {
                    let mode = payload
                        .get("_memory_mode")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("standard");
                    let tool = inv.tool_name.as_deref().unwrap_or("");
                    let tool_norm = tool.to_ascii_lowercase().replace('_', ".");
                    let is_mem_write = matches!(
                        tool_norm.as_str(),
                        "memory.write"
                            | "memory.ingest"
                            | "memory.delete"
                            | "memory.sync"
                            | "qdrant.upsert"
                            | "skill.create"
                            | "skills.create"
                    ) || tool_norm.starts_with("dreaming.");
                    let is_any_mem = tool_norm.starts_with("memory.")
                        || tool_norm.starts_with("session.")
                        || tool_norm.starts_with("sessions.")
                        || tool_norm.starts_with("qdrant.")
                        || tool_norm.starts_with("dreaming.")
                        || tool_norm.starts_with("world.")
                        || matches!(tool_norm.as_str(), "skill.create" | "skills.create");

                    if mode == "secret_readonly" && is_mem_write {
                        verdict = HookVerdictKind::Deny;
                        reasons.push("secret_readonly_blocks_memory_write".to_string());
                    } else if mode == "detached" && is_any_mem {
                        verdict = HookVerdictKind::Deny;
                        reasons.push("detached_mode_blocks_all_memory_access".to_string());
                    }
                }
                HookHandler::BuiltinSqlReadOnlyGuard => {
                    if let Some(sql) = payload.get("sql").and_then(serde_json::Value::as_str) {
                        let res = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
                        if !res.allowed {
                            verdict = HookVerdictKind::Deny;
                            reasons.push(format!("sql_guard_blocked:{}", res.reason));
                        }
                    }
                }
                HookHandler::BuiltinSecretRedactor => {
                    payload = redact_secrets_in_json(&payload);
                }
                HookHandler::BuiltinGoalCompletionGate => {
                    if !inv.unmet_criteria.is_empty() {
                        verdict = HookVerdictKind::BlockStop;
                        reasons.push(format!(
                            "unmet_goal_criteria:{}",
                            inv.unmet_criteria.join(",")
                        ));
                    }
                }
                HookHandler::BuiltinDenyToolPrefix { prefix, reason } => {
                    if inv
                        .tool_name
                        .as_deref()
                        .is_some_and(|t| t.starts_with(prefix.as_str()))
                    {
                        verdict = HookVerdictKind::Deny;
                        reasons.push(reason.clone());
                    }
                }
                HookHandler::Webhook { url, timeout_ms } => {
                    let req = self
                        .http
                        .post(url)
                        .timeout(Duration::from_millis((*timeout_ms).clamp(100, 15_000)))
                        .json(inv);
                    match req.send().await {
                        Ok(resp) if resp.status().is_success() => {
                            if let Ok(body) = resp.json::<serde_json::Value>().await {
                                if body.get("deny").and_then(serde_json::Value::as_bool)
                                    == Some(true)
                                {
                                    verdict = HookVerdictKind::Deny;
                                    let r = body
                                        .get("reason")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("webhook_denied");
                                    reasons.push(r.to_string());
                                }
                            }
                        }
                        Ok(resp) => {
                            reasons.push(format!("webhook_http_{}", resp.status().as_u16()));
                        }
                        Err(e) => {
                            reasons.push(format!("webhook_unreachable:{e}"));
                        }
                    }
                }
            }
        }

        let eval = HookEvaluation {
            evaluation_id: Uuid::new_v4().to_string(),
            event: inv.event,
            verdict,
            matched_hooks,
            reasons,
            updated_payload: payload,
            evaluated_at: Timestamp::now(),
        };
        // Never record hook payloads in history for secret_readonly or detached private sessions!
        let mode = inv
            .payload
            .get("_memory_mode")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("standard");
        if mode == "standard" {
            let mut hist = self.history.write().unwrap_or_else(|e| e.into_inner());
            hist.push(eval.clone());
            if hist.len() > 256 {
                let drain = hist.len() - 256;
                hist.drain(0..drain);
            }
        }
        eval
    }
}

impl Default for HookEngine {
    fn default() -> Self {
        Self::new()
    }
}

fn matches_tool(pattern: &str, tool: Option<&str>) -> bool {
    if pattern == "*" {
        return true;
    }
    let Some(t) = tool else {
        return false;
    };
    if let Some(sub) = pattern.strip_prefix('*').and_then(|s| s.strip_suffix('*')) {
        return t.to_ascii_lowercase().contains(&sub.to_ascii_lowercase());
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return t.starts_with(prefix);
    }
    t == pattern
}

fn redact_secrets_in_json(val: &serde_json::Value) -> serde_json::Value {
    match val {
        serde_json::Value::String(s) => serde_json::Value::String(redact_secret_text(s)),
        serde_json::Value::Array(arr) => {
            serde_json::Value::Array(arr.iter().map(redact_secrets_in_json).collect())
        }
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                let kl = k.to_ascii_lowercase();
                if kl.contains("token") || kl.contains("password") || kl.contains("secret") {
                    out.insert(
                        k.clone(),
                        serde_json::Value::String("[REDACTED_BY_NERO_HOOK]".to_string()),
                    );
                } else {
                    out.insert(k.clone(), redact_secrets_in_json(v));
                }
            }
            serde_json::Value::Object(out)
        }
        other => other.clone(),
    }
}

fn redact_secret_text(input: &str) -> String {
    let mut out = input.to_string();
    for marker in ["Bearer ", "PVEAPIToken=", "sk-", "ghp_"] {
        if let Some(idx) = out.find(marker) {
            let end = out[idx..]
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
                .map_or(out.len(), |rel| idx + rel);
            out.replace_range(idx..end, "[REDACTED_BY_NERO_HOOK]");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hooks_block_destructive_sql_redact_secrets_and_gate_premature_stop() {
        let engine = HookEngine::new();

        // 1. PreToolUse blocks stacked SQL
        let bad_sql = engine
            .fire(&HookInvocation {
                run_id: "r1".to_string(),
                agent: "nero-dba".to_string(),
                event: HookEvent::PreToolUse,
                tool_name: Some("postgres.run_sql".to_string()),
                payload: serde_json::json!({ "sql": "SELECT 1; DROP TABLE users;" }),
                unmet_criteria: vec![],
            })
            .await;
        assert_eq!(bad_sql.verdict, HookVerdictKind::Deny);

        // 2. PostToolUse redacts secrets cleanly
        let post = engine
            .fire(&HookInvocation {
                run_id: "r1".to_string(),
                agent: "nero-engineer".to_string(),
                event: HookEvent::PostToolUse,
                tool_name: Some("sandbox.exec".to_string()),
                payload: serde_json::json!({
                    "api_token": "super-secret",
                    "log": "Header Authorization: Bearer abc123xyz done"
                }),
                unmet_criteria: vec![],
            })
            .await;
        assert_eq!(post.verdict, HookVerdictKind::Allow);
        assert_eq!(post.updated_payload["api_token"], "[REDACTED_BY_NERO_HOOK]");
        assert!(post.updated_payload["log"]
            .as_str()
            .unwrap_or_default()
            .contains("[REDACTED_BY_NERO_HOOK]"));

        // 3. Stop hook blocks premature stop while criteria remain unmet
        let stop_blk = engine
            .fire(&HookInvocation {
                run_id: "r1".to_string(),
                agent: "nero-engineer".to_string(),
                event: HookEvent::Stop,
                tool_name: None,
                payload: serde_json::json!({}),
                unmet_criteria: vec!["cargo_test_green".to_string()],
            })
            .await;
        assert_eq!(stop_blk.verdict, HookVerdictKind::BlockStop);
    }
}
