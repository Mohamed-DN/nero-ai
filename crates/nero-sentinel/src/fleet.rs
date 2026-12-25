//! High-Density Fleet Registry (A–Z Index), 5-Pillar Compliance Auditor &
//! Fail-Closed Sandbox-Only Chaos Harness.
//!
//! Upgraded from `DB-AI`'s `Scout`, `DailyAudit`, High-Density 4,000+ DB UI, and
//! `disaster_simulator.py` — consolidated onto pure Rust without MongoDB sprawl.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::RwLock;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DbEngine {
    Postgresql,
    Oracle,
    Valkey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplicationMode {
    None,
    PgStreaming,
    OracleDataGuard,
    GoldenGate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComplianceStatus {
    Pass,
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatabaseAsset {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub engine: DbEngine,
    pub version: String,
    /// e.g. `"sandbox"`, `"lab"`, `"staging"`, `"production"`
    pub environment: String,
    pub gateway_ref: Option<String>,
    pub online: bool,
    pub owner_contact: Option<String>,
    pub storage_used_percent: f64,
    pub max_tablespace_percent: f64,
    pub replication_mode: ReplicationMode,
    pub replication_lag_seconds: u64,
    pub replication_up: bool,
    pub non_partitioned_large_tables: u32,
    pub missing_incremental_stats: u32,
    pub bind_variable_issues: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayRollup {
    pub gateway: String,
    pub total: usize,
    pub online: usize,
    pub offline: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FleetIndexBy {
    Name,
    Host,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FleetQueryResult {
    pub total_fleet: usize,
    pub matched_count: usize,
    pub alphabet_counts: BTreeMap<char, usize>,
    pub gateway_rollups: Vec<GatewayRollup>,
    pub items: Vec<DatabaseAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PillarResult {
    pub status: ComplianceStatus,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseComplianceReport {
    pub database: String,
    pub audited_at: Timestamp,
    pub overall: ComplianceStatus,
    pub census: PillarResult,
    pub performance: PillarResult,
    pub capacity: PillarResult,
    pub replication: PillarResult,
    pub best_practices: PillarResult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChaosScenario {
    CpuLoadSpike,
    LockContention,
    ConnectionFlood,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ChaosError {
    #[error("chaos injection refused: target '{0}' is not in an isolated 'sandbox' environment (found '{1}')")]
    NonSandboxForbidden(String, String),
    #[error("chaos target '{0}' not found in fleet registry")]
    TargetNotFound(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChaosPlan {
    pub target: String,
    pub environment: String,
    pub scenario: ChaosScenario,
    pub duration_secs: u32,
    pub rollback_command: String,
}

/// Thread-safe High-Density Fleet Registry with O(1)-bucket A–Z indexing and compliance auditing.
pub struct FleetRegistry {
    assets: RwLock<HashMap<String, DatabaseAsset>>,
}

impl FleetRegistry {
    #[must_use]
    pub fn new() -> Self {
        let reg = Self {
            assets: RwLock::new(HashMap::new()),
        };
        reg.seed_homelab_fleet();
        reg
    }

    fn seed_homelab_fleet(&self) {
        for asset in [
            DatabaseAsset {
                name: "nero-pg18-core".to_string(),
                host: "vm-data.homelab.local".to_string(),
                port: 5432,
                engine: DbEngine::Postgresql,
                version: "18.1".to_string(),
                environment: "lab".to_string(),
                gateway_ref: Some("gw-proxmox-main".to_string()),
                online: true,
                owner_contact: Some("owner@homelab.local".to_string()),
                storage_used_percent: 38.0,
                max_tablespace_percent: 41.0,
                replication_mode: ReplicationMode::PgStreaming,
                replication_lag_seconds: 1,
                replication_up: true,
                non_partitioned_large_tables: 0,
                missing_incremental_stats: 0,
                bind_variable_issues: 0,
            },
            DatabaseAsset {
                name: "ora-rac-sandbox-01".to_string(),
                host: "vm-ora-sandbox.homelab.local".to_string(),
                port: 1521,
                engine: DbEngine::Oracle,
                version: "19.26".to_string(),
                environment: "sandbox".to_string(),
                gateway_ref: Some("gw-proxmox-lab".to_string()),
                online: true,
                owner_contact: Some("owner@homelab.local".to_string()),
                storage_used_percent: 64.0,
                max_tablespace_percent: 88.0,
                replication_mode: ReplicationMode::OracleDataGuard,
                replication_lag_seconds: 12,
                replication_up: true,
                non_partitioned_large_tables: 1,
                missing_incremental_stats: 0,
                bind_variable_issues: 2,
            },
            DatabaseAsset {
                name: "valkey9-hot-state".to_string(),
                host: "vm-data.homelab.local".to_string(),
                port: 6379,
                engine: DbEngine::Valkey,
                version: "9.0".to_string(),
                environment: "lab".to_string(),
                gateway_ref: Some("gw-proxmox-main".to_string()),
                online: true,
                owner_contact: Some("owner@homelab.local".to_string()),
                storage_used_percent: 18.0,
                max_tablespace_percent: 18.0,
                replication_mode: ReplicationMode::None,
                replication_lag_seconds: 0,
                replication_up: true,
                non_partitioned_large_tables: 0,
                missing_incremental_stats: 0,
                bind_variable_issues: 0,
            },
        ] {
            self.upsert(asset);
        }
    }

    pub fn upsert(&self, asset: DatabaseAsset) {
        self.assets
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(asset.name.clone(), asset);
    }

    /// Queries the fleet with substring search, A–Z letter bucketing (`Name` or `Host`),
    /// and gateway online/offline rollup counters.
    #[must_use]
    pub fn query(
        &self,
        search: Option<&str>,
        letter: Option<char>,
        index_by: FleetIndexBy,
        gateway_filter: Option<&str>,
    ) -> FleetQueryResult {
        let guard = self.assets.read().unwrap_or_else(|e| e.into_inner());
        let total_fleet = guard.len();

        let mut alphabet_counts: BTreeMap<char, usize> = BTreeMap::new();
        let mut gw_map: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut items = Vec::new();

        let q = search.map(str::to_ascii_lowercase);
        let want_letter = letter.map(|c| c.to_ascii_uppercase());

        for asset in guard.values() {
            let key_str = match index_by {
                FleetIndexBy::Name => asset.name.as_str(),
                FleetIndexBy::Host => asset.host.as_str(),
            };
            let first_ch = key_str
                .chars()
                .next()
                .map_or('#', |c| c.to_ascii_uppercase());
            *alphabet_counts.entry(first_ch).or_insert(0) += 1;

            let gw_name = asset
                .gateway_ref
                .clone()
                .unwrap_or_else(|| "unassigned".to_string());
            let entry = gw_map.entry(gw_name.clone()).or_insert((0, 0));
            entry.0 += 1;
            if asset.online {
                entry.1 += 1;
            }

            if let Some(ref gwf) = gateway_filter {
                if !gw_name.eq_ignore_ascii_case(gwf) {
                    continue;
                }
            }
            if let Some(wl) = want_letter {
                if first_ch != wl {
                    continue;
                }
            }
            if let Some(ref needle) = q {
                if !needle.is_empty()
                    && !asset.name.to_ascii_lowercase().contains(needle)
                    && !asset.host.to_ascii_lowercase().contains(needle)
                {
                    continue;
                }
            }
            items.push(asset.clone());
        }

        items.sort_by(|a, b| a.name.cmp(&b.name));
        let gateway_rollups = gw_map
            .into_iter()
            .map(|(gateway, (total, online))| GatewayRollup {
                gateway,
                total,
                online,
                offline: total.saturating_sub(online),
            })
            .collect();

        FleetQueryResult {
            total_fleet,
            matched_count: items.len(),
            alphabet_counts,
            gateway_rollups,
            items,
        }
    }

    /// Runs the 5-Pillar Compliance Audit across the entire fleet.
    #[must_use]
    pub fn audit_all(&self) -> Vec<DatabaseComplianceReport> {
        let mut reports: Vec<DatabaseComplianceReport> = self
            .assets
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(audit_database_5_pillars)
            .collect();
        reports.sort_by(|a, b| a.database.cmp(&b.database));
        reports
    }

    /// Plans a controlled Chaos Engineering experiment — strictly FAIL-CLOSED for non-sandbox targets.
    pub fn plan_sandbox_chaos(
        &self,
        target: &str,
        scenario: ChaosScenario,
        duration_secs: u32,
    ) -> Result<ChaosPlan, ChaosError> {
        let guard = self.assets.read().unwrap_or_else(|e| e.into_inner());
        let asset = guard
            .get(target)
            .ok_or_else(|| ChaosError::TargetNotFound(target.to_string()))?;

        if !asset.environment.eq_ignore_ascii_case("sandbox") {
            return Err(ChaosError::NonSandboxForbidden(
                asset.name.clone(),
                asset.environment.clone(),
            ));
        }

        Ok(ChaosPlan {
            target: asset.name.clone(),
            environment: asset.environment.clone(),
            scenario,
            duration_secs: duration_secs.clamp(5, 120),
            rollback_command: format!(
                "nero-sentinel chaos-abort --target {} --scenario {:?}",
                asset.name, scenario
            ),
        })
    }
}

impl Default for FleetRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Evaluates Census, Performance, Capacity, Replication, and Best Practices pillars.
#[must_use]
pub fn audit_database_5_pillars(db: &DatabaseAsset) -> DatabaseComplianceReport {
    // 1. Census
    let mut census_issues = Vec::new();
    if db.gateway_ref.is_none() {
        census_issues.push("Missing mandatory gateway reference".to_string());
    }
    if db.owner_contact.is_none() {
        census_issues.push("Missing owner contact metadata".to_string());
    }
    let census = PillarResult {
        status: if census_issues.is_empty() {
            ComplianceStatus::Pass
        } else {
            ComplianceStatus::Critical
        },
        issues: census_issues,
    };

    // 2. Performance
    let mut perf_issues = Vec::new();
    if db.version.trim().is_empty() {
        perf_issues.push("Missing database version".to_string());
    }
    if !db.online {
        perf_issues.push("Database target currently unreachable".to_string());
    }
    let performance = PillarResult {
        status: if !db.online {
            ComplianceStatus::Critical
        } else if !perf_issues.is_empty() {
            ComplianceStatus::Warning
        } else {
            ComplianceStatus::Pass
        },
        issues: perf_issues,
    };

    // 3. Capacity
    let mut cap_issues = Vec::new();
    let mut cap_crit = false;
    if db.storage_used_percent >= 90.0 {
        cap_crit = true;
        cap_issues.push(format!("Storage critical: {:.1}%", db.storage_used_percent));
    } else if db.storage_used_percent >= 80.0 {
        cap_issues.push(format!("Storage warning: {:.1}%", db.storage_used_percent));
    }
    if db.max_tablespace_percent >= 95.0 {
        cap_crit = true;
        cap_issues.push(format!(
            "Tablespace critical: {:.1}%",
            db.max_tablespace_percent
        ));
    } else if db.max_tablespace_percent >= 85.0 {
        cap_issues.push(format!(
            "Tablespace warning: {:.1}%",
            db.max_tablespace_percent
        ));
    }
    let capacity = PillarResult {
        status: if cap_crit {
            ComplianceStatus::Critical
        } else if !cap_issues.is_empty() {
            ComplianceStatus::Warning
        } else {
            ComplianceStatus::Pass
        },
        issues: cap_issues,
    };

    // 4. Replication
    let mut repl_issues = Vec::new();
    let mut repl_crit = false;
    if db.replication_mode != ReplicationMode::None {
        let lag_limit = match db.replication_mode {
            ReplicationMode::GoldenGate => 60,
            ReplicationMode::OracleDataGuard | ReplicationMode::PgStreaming => 300,
            ReplicationMode::None => u64::MAX,
        };
        if !db.replication_up {
            repl_crit = true;
            repl_issues.push("Replication stream is DOWN".to_string());
        }
        if db.replication_lag_seconds > lag_limit {
            repl_issues.push(format!(
                "Replication lag {}s exceeds threshold {}s",
                db.replication_lag_seconds, lag_limit
            ));
        }
    }
    let replication = PillarResult {
        status: if repl_crit {
            ComplianceStatus::Critical
        } else if !repl_issues.is_empty() {
            ComplianceStatus::Warning
        } else {
            ComplianceStatus::Pass
        },
        issues: repl_issues,
    };

    // 5. Best Practices
    let mut bp_issues = Vec::new();
    if db.non_partitioned_large_tables > 0 {
        bp_issues.push(format!(
            "{} large non-partitioned table(s)",
            db.non_partitioned_large_tables
        ));
    }
    if db.missing_incremental_stats > 0 {
        bp_issues.push(format!(
            "{} table(s) missing incremental statistics",
            db.missing_incremental_stats
        ));
    }
    if db.bind_variable_issues > 0 {
        bp_issues.push(format!(
            "{} query pattern(s) with bind-variable pressure",
            db.bind_variable_issues
        ));
    }
    let best_practices = PillarResult {
        status: if bp_issues.is_empty() {
            ComplianceStatus::Pass
        } else {
            ComplianceStatus::Warning
        },
        issues: bp_issues,
    };

    let all_statuses = [
        census.status,
        performance.status,
        capacity.status,
        replication.status,
        best_practices.status,
    ];
    let overall = if all_statuses.contains(&ComplianceStatus::Critical) {
        ComplianceStatus::Critical
    } else if all_statuses.contains(&ComplianceStatus::Warning) {
        ComplianceStatus::Warning
    } else {
        ComplianceStatus::Pass
    };

    DatabaseComplianceReport {
        database: db.name.clone(),
        audited_at: Timestamp::now(),
        overall,
        census,
        performance,
        capacity,
        replication,
        best_practices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fleet_supports_alphabet_bucketing_5_pillar_audit_and_fail_closed_chaos() {
        let reg = FleetRegistry::new();
        let by_letter = reg.query(None, Some('O'), FleetIndexBy::Name, None);
        assert_eq!(by_letter.matched_count, 1);
        assert_eq!(by_letter.items[0].name, "ora-rac-sandbox-01");
        assert!(!by_letter.gateway_rollups.is_empty());

        let reports = reg.audit_all();
        assert_eq!(reports.len(), 3);
        let ora = reports
            .iter()
            .find(|r| r.database == "ora-rac-sandbox-01")
            .expect("oracle report");
        assert_eq!(ora.overall, ComplianceStatus::Warning);

        // Chaos strictly allowed on sandbox
        let ok = reg.plan_sandbox_chaos("ora-rac-sandbox-01", ChaosScenario::LockContention, 30);
        assert!(ok.is_ok());

        // Chaos strictly BLOCKED on non-sandbox ("lab")
        let blocked = reg.plan_sandbox_chaos("nero-pg18-core", ChaosScenario::CpuLoadSpike, 30);
        assert!(matches!(
            blocked,
            Err(ChaosError::NonSandboxForbidden(_, _))
        ));
    }
}
