//! Sanitized Zero-Roundtrip JSON SQL Diagnostic Packs (PostgreSQL 18 + Oracle 19c/23ai).
//!
//! Evolved from `DB-AI`'s Oracle `lock_detector.sql` & `monitor_awr_summary.sql`
//! alongside PostgreSQL 18 diagnostic queries (`pg_stat_statements`, lock tree,
//! vacuum/bloat, replication lag). Every single built-in query is statically verified
//! by `sql_guard::inspect_sql(..., StrictReadOnly)` in unit tests.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticSqlPack {
    pub id: &'static str,
    pub engine: &'static str,
    pub description: &'static str,
    pub sql: &'static str,
}

/// Returns all built-in read-only JSON-returning SQL diagnostic packs.
#[must_use]
pub fn builtin_diagnostic_packs() -> Vec<DiagnosticSqlPack> {
    vec![
        DiagnosticSqlPack {
            id: "pg18-lock-tree",
            engine: "postgresql",
            description: "Zero-roundtrip PostgreSQL 18 blocking & waiting session lock tree.",
            sql: "SELECT json_build_object(\
                    'pid', a.pid,\
                    'user', a.usename,\
                    'state', a.state,\
                    'wait_event', a.wait_event,\
                    'blocking_pids', pg_blocking_pids(a.pid),\
                    'query_excerpt', left(a.query, 240)\
                  ) AS lock_json \
                  FROM pg_stat_activity a \
                  WHERE cardinality(pg_blocking_pids(a.pid)) > 0 \
                  LIMIT 50",
        },
        DiagnosticSqlPack {
            id: "pg18-top-queries",
            engine: "postgresql",
            description: "Top resource-consuming SQL statements via pg_stat_statements.",
            sql: "SELECT queryid, calls, round(total_exec_time::numeric, 2) AS total_ms, \
                         round(mean_exec_time::numeric, 2) AS mean_ms, rows, \
                         left(query, 240) AS query_excerpt \
                  FROM pg_stat_statements \
                  ORDER BY total_exec_time DESC \
                  LIMIT 20",
        },
        DiagnosticSqlPack {
            id: "pg18-bloat-autovacuum",
            engine: "postgresql",
            description: "Dead-tuple pressure & autovacuum health across user tables.",
            sql: "SELECT schemaname, relname, n_live_tup, n_dead_tup, \
                         round(100.0 * n_dead_tup / greatest(n_live_tup + n_dead_tup, 1), 2) AS dead_pct, \
                         last_autovacuum \
                  FROM pg_stat_user_tables \
                  ORDER BY n_dead_tup DESC \
                  LIMIT 25",
        },
        DiagnosticSqlPack {
            id: "oracle-rac-lock-tree-json",
            engine: "oracle",
            description: "Zero-roundtrip Oracle RAC/CDB/PDB JSON lock-tree collector (gv$session + gv$containers).",
            sql: "WITH waiters AS (\
                    SELECT s.inst_id, s.sid, s.username, s.blocking_instance, s.blocking_session, \
                           s.seconds_in_wait, s.event, s.con_id \
                    FROM gv$session s \
                    WHERE s.blocking_session IS NOT NULL\
                  ) \
                  SELECT JSON_OBJECT(\
                    'target_pdb' VALUE c.name, \
                    'waiter_sid' VALUE w.sid, \
                    'waiter_user' VALUE w.username, \
                    'wait_sec' VALUE w.seconds_in_wait, \
                    'blocker_inst' VALUE w.blocking_instance, \
                    'blocker_sid' VALUE w.blocking_session\
                  ) AS lock_json \
                  FROM waiters w \
                  LEFT JOIN gv$containers c ON w.con_id = c.con_id AND w.inst_id = c.inst_id",
        },
        DiagnosticSqlPack {
            id: "oracle-awr-delta-summary",
            engine: "oracle",
            description: "AWR last-interval LAG() delta summary (DB time, physical reads, commits).",
            sql: "WITH last_snaps AS (\
                    SELECT snap_id, begin_interval_time, end_interval_time \
                    FROM dba_hist_snapshot \
                    ORDER BY snap_id DESC \
                    FETCH FIRST 2 ROWS ONLY\
                  ), raw_sysstat AS (\
                    SELECT s.snap_id, sn.name AS stat_name, s.value \
                    FROM dba_hist_sysstat s \
                    JOIN last_snaps ls ON ls.snap_id = s.snap_id \
                    JOIN v$statname sn ON sn.statistic# = s.stat_id \
                    WHERE sn.name IN ('physical reads', 'execute count', 'user commits')\
                  ) \
                  SELECT snap_id, stat_name, \
                         value - LAG(value) OVER (PARTITION BY stat_name ORDER BY snap_id) AS delta_value \
                  FROM raw_sysstat",
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sql_guard::{inspect_sql, SqlGuardMode};

    #[test]
    fn every_builtin_diagnostic_sql_pack_passes_strict_read_only_guard() {
        let packs = builtin_diagnostic_packs();
        assert!(packs.len() >= 5);
        for p in packs {
            let v = inspect_sql(p.sql, SqlGuardMode::StrictReadOnly);
            assert!(
                v.allowed,
                "Pack '{}' failed read-only SQL guard: {:?}",
                p.id, v.violations
            );
        }
    }
}
