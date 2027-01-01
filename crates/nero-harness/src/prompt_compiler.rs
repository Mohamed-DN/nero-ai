//! 3-Tier Prefix-Cache-Aware Prompt Compiler (inspired by Nous Hermes `prompt_builder.py`
//! + `SOUL.md` + DeepSeek `dsh` layered system assembly).
//!
//! Orders system prompt blocks strictly from most stable to most volatile so local
//! Blackwell KV prefix caching (`Basalt STQ` / `llama.cpp`) preserves the Stable prefix
//! across multi-turn conversations and tool loops:
//! - **Tier 1 (`Stable`, KV-cacheable prefix):** `SOUL.md` identity + `MemoryMode` contract + tool discipline.
//! - **Tier 2 (`Context`):** Active disk-backed `SKILL.md`/`skill.yaml` instructions.
//! - **Tier 3 (`Volatile`, per-turn):** HippoRAG 2 retrieved memory + compacted session summary
//!   (completely omitted in `MemoryMode::Detached` Blackbox mode).

use nero_contracts::MemoryMode;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const DEFAULT_SOUL_MD: &str = include_str!("../../../SOUL.md");

/// Compiled prompt plus telemetry proving prefix-cache stability.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledPrompt {
    pub system_prompt: String,
    /// SHA-256 of Tier 1 (`Stable`) prefix — identical across turns for the same agent/mode,
    /// maximizing KV prefix cache hits on single-GPU RTX 5070 Ti.
    pub stable_prefix_sha256: String,
    pub stable_chars: usize,
    pub context_chars: usize,
    pub volatile_chars: usize,
}

/// Deterministic 3-tier system prompt builder.
pub struct PromptCompiler;

impl PromptCompiler {
    /// Compiles ordered Stable -> Context -> Volatile system instructions for a turn.
    #[must_use]
    pub fn compile(
        version: &str,
        routed_agent: &str,
        memory_mode: MemoryMode,
        skill_context: &str,
        memory_context: &str,
        compacted_summary: Option<&str>,
    ) -> CompiledPrompt {
        // Tier 1: Stable KV-cacheable prefix (NEVER includes per-turn timestamps or memory hits!)
        let stable_tier = match memory_mode {
            MemoryMode::Standard => format!(
                "{}\n\n[RUNTIME CONTRACT]\nVersion: NERO AI v{version}\nActive Agent: {routed_agent}\n\
                 Mode: standard (10D memory read+write, Zero-Trust tool execution).\n\
                 When calling tools, batch independent read-only calls together; verify results before answering.",
                DEFAULT_SOUL_MD.trim()
            ),
            MemoryMode::SecretReadOnly => format!(
                "{}\n\n[RUNTIME CONTRACT]\nVersion: NERO AI v{version}\nActive Agent: {routed_agent}\n\
                 Mode: ghost_secret_readonly (reads 10D memory for context; ZERO persistence to memory, PG19, Qdrant, audit, or traces; memory_write & skill_create hard-blocked).",
                DEFAULT_SOUL_MD.trim()
            ),
            MemoryMode::Detached => format!(
                "You are a stateless local AI instance (NERO Blackbox v{version}).\n\
                 Be direct, concise, and factual. You have ZERO access to user memory, identity, or history outside this volatile window, and ZERO data is persisted."
            ),
        };

        let stable_tier = format!(
            "{stable_tier}\n\nReply in the user's language. Lead with the answer. For ordinary questions use a short natural paragraph. \
             Use headings or a table only when needed. Ask one clarifying question if the goal is ambiguous. \
             Distinguish assumptions from facts. Never guarantee safety or invent measurements. \
             When people or animals could be harmed, address the risk first and suggest a safer alternative."
        );

        let mut hasher = Sha256::new();
        hasher.update(stable_tier.as_bytes());
        let stable_prefix_sha256 = hex::encode(hasher.finalize());

        // Tier 2: Semi-stable Context (loaded skills)
        let context_tier = if skill_context.trim().is_empty() {
            String::new()
        } else {
            format!("\n\n[ACTIVE SKILLS]\n{}", skill_context.trim())
        };

        // Tier 3: Volatile per-turn context (omitted completely in Blackbox Detached mode!)
        let mut volatile_parts = Vec::new();
        if memory_mode.allows_memory_read() && !memory_context.trim().is_empty() {
            let label = if memory_mode == MemoryMode::SecretReadOnly {
                "[RETRIEVED 10D MEMORY — READ-ONLY]"
            } else {
                "[RETRIEVED 10D MEMORY]"
            };
            volatile_parts.push(format!("{label}\n{}", memory_context.trim()));
        }
        if memory_mode == MemoryMode::Standard {
            if let Some(summary) = compacted_summary {
                if !summary.trim().is_empty() {
                    volatile_parts.push(format!(
                        "[COMPACTED EARLIER SESSION SUMMARY]\n{}",
                        summary.trim()
                    ));
                }
            }
        }
        let volatile_tier = if volatile_parts.is_empty() {
            String::new()
        } else {
            format!("\n\n{}", volatile_parts.join("\n\n"))
        };

        let system_prompt = format!("{stable_tier}{context_tier}{volatile_tier}");
        CompiledPrompt {
            system_prompt,
            stable_prefix_sha256,
            stable_chars: stable_tier.len(),
            context_chars: context_tier.len(),
            volatile_chars: volatile_tier.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_prefix_hash_stays_identical_across_volatile_memory_changes_and_blackbox_strips_memory(
    ) {
        let a = PromptCompiler::compile(
            "0.9.0",
            "nero-core",
            MemoryMode::Standard,
            "",
            "- E0382 move error",
            None,
        );
        let b = PromptCompiler::compile(
            "0.9.0",
            "nero-core",
            MemoryMode::Standard,
            "",
            "- completely different memory hit",
            Some("older summary"),
        );
        assert_eq!(
            a.stable_prefix_sha256, b.stable_prefix_sha256,
            "Tier 1 Stable prefix hash must remain constant for KV prefix caching"
        );
        assert!(a.system_prompt.contains("SOUL.md") || a.system_prompt.contains("NERO AI"));

        let bb = PromptCompiler::compile(
            "0.9.0",
            "nero-core",
            MemoryMode::Detached,
            "",
            "SECRET_SHOULD_NEVER_APPEAR",
            Some("SUMMARY_SHOULD_NEVER_APPEAR"),
        );
        assert_eq!(bb.volatile_chars, 0);
        assert!(!bb.system_prompt.contains("SECRET_SHOULD_NEVER_APPEAR"));
        assert!(!bb.system_prompt.contains("SUMMARY_SHOULD_NEVER_APPEAR"));
    }
}
