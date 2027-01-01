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
    /// Paid Oracle option that the views behind this query belong to. Oracle counts a query on
    /// them as use of the option, so run it only where the option is licensed.
    pub requires_license: Option<&'static str>,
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
            requires_license: None,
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
            requires_license: None,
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
            requires_license: None,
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
            requires_license: None,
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
            description: "AWR change over the last interval, per instance (DB time, reads, executions, commits).",
            requires_license: Some("Oracle Diagnostics Pack"),
            sql: "WITH snaps AS (\
                    SELECT sn.snap_id, sn.dbid, sn.instance_number, sn.startup_time, \
                           sn.end_interval_time, \
                           ROW_NUMBER() OVER (PARTITION BY sn.instance_number \
                                              ORDER BY sn.snap_id DESC) AS rn \
                    FROM dba_hist_snapshot sn \
                    JOIN v$database d ON d.dbid = sn.dbid\
                  ), readings AS (\
                    SELECT st.dbid, st.instance_number, st.snap_id, st.stat_name, st.value \
                    FROM dba_hist_sysstat st \
                    WHERE st.stat_name IN ('physical reads', 'execute count', 'user commits') \
                    UNION ALL \
                    SELECT tm.dbid, tm.instance_number, tm.snap_id, tm.stat_name, tm.value \
                    FROM dba_hist_sys_time_model tm \
                    WHERE tm.stat_name = 'DB time'\
                  ) \
                  SELECT cur.instance_number, cur.snap_id, cur.end_interval_time, r1.stat_name, \
                         r1.value - r0.value AS delta_value \
                  FROM snaps cur \
                  JOIN snaps prev ON prev.instance_number = cur.instance_number \
                                 AND prev.rn = 2 \
                                 AND prev.startup_time = cur.startup_time \
                  JOIN readings r1 ON r1.dbid = cur.dbid \
                                  AND r1.instance_number = cur.instance_number \
                                  AND r1.snap_id = cur.snap_id \
                  JOIN readings r0 ON r0.dbid = prev.dbid \
                                  AND r0.instance_number = prev.instance_number \
                                  AND r0.snap_id = prev.snap_id \
                                  AND r0.stat_name = r1.stat_name \
                  WHERE cur.rn = 1",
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

    #[test]
    fn packs_on_licensed_oracle_views_say_so() {
        for p in builtin_diagnostic_packs() {
            let licensed_view = p.sql.contains("dba_hist_");
            assert_eq!(p.requires_license.is_some(), licensed_view, "pack {}", p.id);
        }
    }
}
