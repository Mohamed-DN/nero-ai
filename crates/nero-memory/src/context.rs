//! Deterministic Context Compiler & JetBrains Observation Masking in Pure Rust (ADR-0013 & ADR-0024).

use crate::artifacts::ClaimCheckStore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Fast deterministic token estimator (~4 chars/token conservative upper bound).
#[must_use]
pub const fn estimate_tokens(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.len().div_ceil(4)
    }
}

/// Single chronological tool/compiler observation in an agent loop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationEntry {
    pub step: u32,
    pub tool_name: String,
    #[serde(default)]
    pub exit_code: i32,
    pub output: String,
    #[serde(default)]
    pub masked: bool,
    #[serde(default)]
    pub artifact_uri: Option<String>,
}

/// Summary returned by [`ObservationMasker::mask_trajectory`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaskedHistoryResult {
    pub observations: Vec<ObservationEntry>,
    pub original_tokens: usize,
    pub masked_tokens: usize,
    pub tokens_saved: usize,
    pub masked_count: usize,
}

/// JetBrains-inspired Observation Masker (NeurIPS 2025/2026) combating Context Rot at ~0 ms overhead.
#[derive(Debug, Clone)]
pub struct ObservationMasker {
    keep_recent: usize,
    min_chars_to_mask: usize,
}

impl ObservationMasker {
    #[must_use]
    pub fn new(keep_recent: usize, min_chars_to_mask: usize) -> Self {
        Self {
            keep_recent: keep_recent.max(1),
            min_chars_to_mask: min_chars_to_mask.max(64),
        }
    }

    /// Preserves the latest `keep_recent` observations verbatim while offloading older bulky outputs
    /// to [`ClaimCheckStore`] placeholders.
    #[must_use]
    pub fn mask_trajectory(
        &self,
        observations: &[ObservationEntry],
        store: &ClaimCheckStore,
    ) -> MaskedHistoryResult {
        let original_tokens: usize = observations
            .iter()
            .map(|o| estimate_tokens(&o.output))
            .sum();
        let cutoff = observations.len().saturating_sub(self.keep_recent);
        let mut masked_list = Vec::with_capacity(observations.len());
        let mut masked_count = 0usize;

        for (idx, obs) in observations.iter().enumerate() {
            if idx < cutoff && obs.output.len() >= self.min_chars_to_mask && !obs.masked {
                let r = store.put_text(&obs.output, "text/plain; charset=utf-8");
                let placeholder = format!(
                    "[Observation #{} ({}, exit={}, {} chars) masked -> {}]",
                    obs.step,
                    obs.tool_name,
                    obs.exit_code,
                    obs.output.len(),
                    r.uri
                );
                masked_list.push(ObservationEntry {
                    step: obs.step,
                    tool_name: obs.tool_name.clone(),
                    exit_code: obs.exit_code,
                    output: placeholder,
                    masked: true,
                    artifact_uri: Some(r.uri),
                });
                masked_count += 1;
            } else {
                masked_list.push(obs.clone());
            }
        }

        let masked_tokens: usize = masked_list.iter().map(|o| estimate_tokens(&o.output)).sum();
        MaskedHistoryResult {
            observations: masked_list,
            original_tokens,
            masked_tokens,
            tokens_saved: original_tokens.saturating_sub(masked_tokens),
            masked_count,
        }
    }
}

/// Priority-ranked section fed into [`ContextCompiler`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextSection {
    pub name: String,
    pub priority: u32,
    pub content: String,
    #[serde(default)]
    pub citations: Vec<String>,
    #[serde(default)]
    pub cacheable_prefix: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompilationReport {
    pub total_budget_tokens: usize,
    pub used_tokens: usize,
    pub prefix_cache_hash: String,
    pub included_sections: Vec<String>,
    pub truncated_sections: Vec<String>,
    pub dropped_sections: Vec<String>,
    pub citation_count: usize,
    pub context_efficiency: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledContext {
    pub prompt: String,
    pub citations: Vec<String>,
    pub report: CompilationReport,
}

/// Token-budgeted deterministic prompt compiler maximizing KV prefix-cache hit rates.
#[derive(Debug, Clone)]
pub struct ContextCompiler {
    max_context_tokens: usize,
    reserve_output_tokens: usize,
}

impl ContextCompiler {
    #[must_use]
    pub fn new(max_context_tokens: usize, reserve_output_tokens: usize) -> Self {
        let safe_reserve = reserve_output_tokens.min(max_context_tokens.saturating_sub(64));
        Self {
            max_context_tokens,
            reserve_output_tokens: safe_reserve,
        }
    }

    #[must_use]
    pub fn compile(&self, sections: &[ContextSection]) -> CompiledContext {
        let budget = self
            .max_context_tokens
            .saturating_sub(self.reserve_output_tokens);
        let mut ordered = sections.to_vec();
        ordered.sort_by_key(|s| (u8::from(!s.cacheable_prefix), s.priority));

        let mut used = 0usize;
        let mut rendered = Vec::new();
        let mut prefix_parts = Vec::new();
        let mut included = Vec::new();
        let mut truncated = Vec::new();
        let mut dropped = Vec::new();
        let mut citation_set = BTreeSet::new();

        for sec in ordered {
            let header = format!("## [{}]\n", sec.name.to_uppercase());
            let trimmed = sec.content.trim();
            let block = format!("{header}{trimmed}\n");
            let tokens = estimate_tokens(&block);

            if used + tokens <= budget {
                if sec.cacheable_prefix {
                    prefix_parts.push(block.clone());
                }
                rendered.push(block);
                used += tokens;
                included.push(sec.name);
                for c in sec.citations {
                    citation_set.insert(c);
                }
            } else {
                let remaining = budget.saturating_sub(used);
                let suffix = "\n...[truncated by context budget]\n";
                let overhead = estimate_tokens(&header) + estimate_tokens(suffix) + 1;
                if remaining > overhead + 8 && !sec.cacheable_prefix {
                    let mut max_chars = (remaining - overhead) * 4;
                    let mut snippet = truncate_utf8(trimmed, max_chars);
                    let mut trimmed_block = format!("{header}{snippet}{suffix}");
                    let mut trimmed_tokens = estimate_tokens(&trimmed_block);
                    while trimmed_tokens > remaining && max_chars > 0 {
                        max_chars = max_chars.saturating_sub(4);
                        snippet = truncate_utf8(trimmed, max_chars);
                        trimmed_block = format!("{header}{snippet}{suffix}");
                        trimmed_tokens = estimate_tokens(&trimmed_block);
                    }
                    rendered.push(trimmed_block);
                    used += trimmed_tokens;
                    included.push(sec.name.clone());
                    truncated.push(sec.name);
                    for c in sec.citations {
                        citation_set.insert(c);
                    }
                } else {
                    dropped.push(sec.name);
                }
            }
        }

        let mut hasher = Sha256::new();
        for p in &prefix_parts {
            hasher.update(p.as_bytes());
        }
        let prefix_cache_hash = hex::encode(hasher.finalize())[..16].to_string();
        let citations: Vec<String> = citation_set.into_iter().collect();
        let efficiency = ((used as f64) / (budget.max(1) as f64)).min(1.0);

        CompiledContext {
            prompt: rendered.join("\n"),
            citations: citations.clone(),
            report: CompilationReport {
                total_budget_tokens: budget,
                used_tokens: used,
                prefix_cache_hash,
                included_sections: included,
                truncated_sections: truncated,
                dropped_sections: dropped,
                citation_count: citations.len(),
                context_efficiency: (efficiency * 10_000.0).round() / 10_000.0,
            },
        }
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}
