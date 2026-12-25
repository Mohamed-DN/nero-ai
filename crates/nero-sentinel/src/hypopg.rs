//! HypoPG Hypothetical Index & Execution Plan Cost Advisor.
//!
//! Inspired by `crystaldba/postgres-mcp` and `isdaniel/pgtuner_mcp`:
//! Never recommends an index from LLM guesswork alone. Evaluates real `EXPLAIN`
//! baseline vs. HypoPG virtual-index total cost, checks left-prefix redundancy
//! against existing indexes, and accounts for write-amplification / table bloat.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExistingIndex {
    pub name: String,
    pub columns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HypoPgEvaluationInput {
    pub schema_name: String,
    pub table_name: String,
    pub candidate_columns: Vec<String>,
    pub baseline_total_cost: f64,
    pub hypopg_total_cost: f64,
    pub existing_indexes: Vec<ExistingIndex>,
    pub table_bloat_percent: f64,
    pub write_ops_per_sec: f64,
    /// Minimum required cost reduction ratio (e.g. `0.30` = 30% faster plan).
    pub min_cost_reduction_ratio: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexDecision {
    ApproveConcurrently,
    RejectLowGain,
    RejectRedundantPrefix,
    DeferVacuumFirst,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HypoPgRecommendation {
    pub decision: IndexDecision,
    pub cost_reduction_percent: f64,
    pub redundant_with: Option<String>,
    pub rationale: String,
    pub safe_ddl: Option<String>,
}

/// Evaluates whether a HypoPG virtual index justifies a `CREATE INDEX CONCURRENTLY` migration.
#[must_use]
pub fn evaluate_hypothetical_index(input: &HypoPgEvaluationInput) -> HypoPgRecommendation {
    if input.candidate_columns.is_empty() || input.baseline_total_cost <= 0.0 {
        return HypoPgRecommendation {
            decision: IndexDecision::RejectLowGain,
            cost_reduction_percent: 0.0,
            redundant_with: None,
            rationale: "invalid_candidate_or_zero_baseline_cost".to_string(),
            safe_ddl: None,
        };
    }

    // 1. Check redundant left-prefix overlap with existing indexes
    for idx in &input.existing_indexes {
        if is_left_prefix(&input.candidate_columns, &idx.columns) {
            return HypoPgRecommendation {
                decision: IndexDecision::RejectRedundantPrefix,
                cost_reduction_percent: 0.0,
                redundant_with: Some(idx.name.clone()),
                rationale: format!(
                    "Candidate columns {:?} are already covered as a left-prefix of existing index '{}'",
                    input.candidate_columns, idx.name
                ),
                safe_ddl: None,
            };
        }
    }

    let delta = input.baseline_total_cost - input.hypopg_total_cost;
    let raw_ratio = (delta / input.baseline_total_cost).clamp(-1.0, 1.0);
    let pct = (raw_ratio * 10000.0).round() / 100.0;

    // 2. Defer index creation if severe table bloat should be vacuumed first
    if input.table_bloat_percent >= 40.0 {
        return HypoPgRecommendation {
            decision: IndexDecision::DeferVacuumFirst,
            cost_reduction_percent: pct,
            redundant_with: None,
            rationale: format!(
                "Table bloat is {:.1}% (>= 40%); run VACUUM / pg_repack before adding write amplification.",
                input.table_bloat_percent
            ),
            safe_ddl: None,
        };
    }

    // 3. Adjust required gain upward on write-heavy OLTP tables
    let write_penalty = if input.write_ops_per_sec > 500.0 {
        0.10
    } else {
        0.0
    };
    let effective_min = (input.min_cost_reduction_ratio + write_penalty).clamp(0.10, 0.90);

    if raw_ratio < effective_min {
        return HypoPgRecommendation {
            decision: IndexDecision::RejectLowGain,
            cost_reduction_percent: pct,
            redundant_with: None,
            rationale: format!(
                "Simulated EXPLAIN cost reduction ({pct:.1}%) is below required threshold ({:.1}%).",
                effective_min * 100.0
            ),
            safe_ddl: None,
        };
    }

    let safe_ident_cols = input
        .candidate_columns
        .iter()
        .map(|c| sanitize_ident(c))
        .collect::<Vec<_>>();
    let idx_name = format!(
        "idx_{}_{}",
        sanitize_ident(&input.table_name),
        safe_ident_cols.join("_")
    );
    let ddl = format!(
        "CREATE INDEX CONCURRENTLY IF NOT EXISTS {} ON {}.{} ({});",
        idx_name,
        sanitize_ident(&input.schema_name),
        sanitize_ident(&input.table_name),
        safe_ident_cols.join(", ")
    );

    HypoPgRecommendation {
        decision: IndexDecision::ApproveConcurrently,
        cost_reduction_percent: pct,
        redundant_with: None,
        rationale: format!(
            "HypoPG verified {pct:.1}% EXPLAIN cost reduction ({:.1} -> {:.1}) with zero prefix redundancy.",
            input.baseline_total_cost, input.hypopg_total_cost
        ),
        safe_ddl: Some(ddl),
    }
}

fn is_left_prefix(candidate: &[String], existing: &[String]) -> bool {
    if candidate.len() > existing.len() {
        return false;
    }
    candidate
        .iter()
        .zip(existing.iter())
        .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn sanitize_ident(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approves_high_gain_non_redundant_index_with_concurrent_ddl() {
        let rec = evaluate_hypothetical_index(&HypoPgEvaluationInput {
            schema_name: "memory".to_string(),
            table_name: "items".to_string(),
            candidate_columns: vec!["scope".to_string(), "created_at".to_string()],
            baseline_total_cost: 42_500.0,
            hypopg_total_cost: 380.0,
            existing_indexes: vec![ExistingIndex {
                name: "idx_items_kind".to_string(),
                columns: vec!["kind".to_string()],
            }],
            table_bloat_percent: 8.5,
            write_ops_per_sec: 40.0,
            min_cost_reduction_ratio: 0.30,
        });
        assert_eq!(rec.decision, IndexDecision::ApproveConcurrently);
        assert!(rec.cost_reduction_percent > 98.0);
        let ddl = rec.safe_ddl.as_deref().unwrap_or_default();
        assert!(ddl.starts_with("CREATE INDEX CONCURRENTLY"));
    }

    #[test]
    fn rejects_redundant_left_prefix_and_high_bloat() {
        let redundant = evaluate_hypothetical_index(&HypoPgEvaluationInput {
            schema_name: "public".to_string(),
            table_name: "orders".to_string(),
            candidate_columns: vec!["tenant_id".to_string()],
            baseline_total_cost: 10_000.0,
            hypopg_total_cost: 500.0,
            existing_indexes: vec![ExistingIndex {
                name: "idx_orders_tenant_ts".to_string(),
                columns: vec!["tenant_id".to_string(), "created_at".to_string()],
            }],
            table_bloat_percent: 5.0,
            write_ops_per_sec: 20.0,
            min_cost_reduction_ratio: 0.30,
        });
        assert_eq!(redundant.decision, IndexDecision::RejectRedundantPrefix);

        let bloated = evaluate_hypothetical_index(&HypoPgEvaluationInput {
            schema_name: "public".to_string(),
            table_name: "orders".to_string(),
            candidate_columns: vec!["status".to_string()],
            baseline_total_cost: 10_000.0,
            hypopg_total_cost: 500.0,
            existing_indexes: vec![],
            table_bloat_percent: 55.0,
            write_ops_per_sec: 20.0,
            min_cost_reduction_ratio: 0.30,
        });
        assert_eq!(bloated.decision, IndexDecision::DeferVacuumFirst);
    }
}
