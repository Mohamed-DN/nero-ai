//! Fleet registry (A–Z index), 5-pillar audit and sandbox-only chaos planning.
//!
//! The registry holds what the operator registered and what [`crate::collector`] measured.
//! Nothing is pre-filled, and a value that was not measured stays `None`.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::RwLock;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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
    /// Nothing in this pillar has been measured yet, so neither pass nor fail is claimed.
    Unknown,
}

/// What the last check found. A target that was never checked is `Unknown`, never `Online`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetState {
    #[default]
    Unknown,
    Online,
    Offline,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    /// Encrypted, with the server certificate and host name verified.
    #[default]
    Require,
    /// Plain text. Meant for loopback or an already encrypted network.
    Disable,
}

/// What the operator registers. Holds the *name* of a secret, never the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetConfig {
    pub name: String,
    pub engine: DbEngine,
    pub host: String,
    pub port: u16,
    /// e.g. `"sandbox"`, `"lab"`, `"staging"`, `"production"`
    pub environment: String,
    /// Database to connect to (PostgreSQL) or service name (Oracle).
    #[serde(default)]
    pub database: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    /// Resolved on the server by [`crate::collector::resolve_secret`].
    #[serde(default)]
    pub credential_ref: Option<String>,
    /// Account for the changes that the operator approves, apart from the one that watches.
    /// Without it NERO changes nothing in this database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_credential_ref: Option<String>,
    #[serde(default)]
    pub tls: TlsMode,
    #[serde(default)]
    pub gateway_ref: Option<String>,
    #[serde(default)]
    pub owner_contact: Option<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TargetConfigError {
    #[error("name must be 1 to 63 characters: letters, digits, '.', '_' or '-'")]
    Name,
    #[error("host must be a host name or IP address")]
    Host,
    #[error("port must not be 0")]
    Port,
    #[error("environment must be 1 to 32 lowercase letters, digits or '-'")]
    Environment,
    #[error("PostgreSQL targets need a username")]
    Username,
    #[error("credential_ref must be 1 to 64 uppercase letters, digits or '_'")]
    CredentialRef,
    #[error("the account for changes needs both its username and the name of its secret")]
    ChangeAccount,
    #[error("text fields must be at most 200 characters without control characters")]
    Text,
}

/// 1 to 63 letters, digits, `.`, `_` or `-`.
#[must_use]
pub fn is_valid_target_name(name: &str) -> bool {
    (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl TargetConfig {
    pub fn validate(&self) -> Result<(), TargetConfigError> {
        if !is_valid_target_name(&self.name) {
            return Err(TargetConfigError::Name);
        }
        let host_ok = (1..=253).contains(&self.host.len())
            && self
                .host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':'));
        if !host_ok {
            return Err(TargetConfigError::Host);
        }
        if self.port == 0 {
            return Err(TargetConfigError::Port);
        }
        let env_ok = (1..=32).contains(&self.environment.len())
            && self
                .environment
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !env_ok {
            return Err(TargetConfigError::Environment);
        }
        for reference in [&self.credential_ref, &self.change_credential_ref]
            .into_iter()
            .flatten()
        {
            if !is_valid_credential_ref(reference) {
                return Err(TargetConfigError::CredentialRef);
            }
        }
        if self.change_username.is_some() != self.change_credential_ref.is_some() {
            return Err(TargetConfigError::ChangeAccount);
        }
        for text in [
            &self.database,
            &self.username,
            &self.change_username,
            &self.gateway_ref,
            &self.owner_contact,
        ]
        .into_iter()
        .flatten()
        {
            if text.is_empty() || text.len() > 200 || text.chars().any(char::is_control) {
                return Err(TargetConfigError::Text);
            }
        }
        if self.engine != DbEngine::Valkey && self.username.is_none() {
            return Err(TargetConfigError::Username);
        }
        Ok(())
    }

    /// The same database with the account for changes, if it has one.
    #[must_use]
    pub fn for_changes(&self) -> Option<Self> {
        Some(Self {
            username: Some(self.change_username.clone()?),
            credential_ref: Some(self.change_credential_ref.clone()?),
            ..self.clone()
        })
    }

    #[must_use]
    pub fn is_loopback(&self) -> bool {
        self.host.eq_ignore_ascii_case("localhost")
            || self
                .host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }
}

/// The narrow alphabet keeps a reference from naming any other variable or file.
#[must_use]
pub fn is_valid_credential_ref(reference: &str) -> bool {
    (1..=64).contains(&reference.len())
        && reference
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// One check of one target. `None` means "not measured", and is shown that way.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetReading {
    pub state: TargetState,
    pub checked_at: Option<Timestamp>,
    /// Why the target could not be reached.
    pub error: Option<String>,
    /// Checks that failed on a reachable target (for example a missing privilege).
    pub problems: Vec<String>,
    pub version: Option<String>,
    pub database_bytes: Option<u64>,
    pub storage_used_percent: Option<f64>,
    pub max_tablespace_percent: Option<f64>,
    pub connections_used_percent: Option<f64>,
    /// Share of the 2^31 transaction ids used by the oldest database (PostgreSQL).
    pub wraparound_percent: Option<f64>,
    pub blocked_sessions: Option<u32>,
    pub longest_idle_in_transaction_secs: Option<u64>,
    pub replication_mode: Option<ReplicationMode>,
    pub replication_lag_seconds: Option<u64>,
    pub replication_up: Option<bool>,
    pub archiving_failing: Option<bool>,
    pub non_partitioned_large_tables: Option<u32>,
    pub tables_without_statistics: Option<u32>,
    pub bind_variable_issues: Option<u32>,
    pub account_is_superuser: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oracle: Option<OracleDetail>,
}

/// What only Oracle has. It describes the server and is not judged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OracleDetail {
    /// `PRIMARY`, `PHYSICAL STANDBY` and so on.
    pub role: Option<String>,
    /// More than one on a RAC.
    pub instances: Vec<OracleInstance>,
    pub containers: Vec<OracleContainer>,
    pub waits: Vec<OracleWait>,
    pub sga_bytes: Option<u64>,
    pub pga_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OracleInstance {
    pub name: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OracleContainer {
    pub name: String,
    pub open_mode: String,
}

/// User sessions waiting for the same event at the moment of the check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OracleWait {
    pub event: String,
    pub wait_class: String,
    pub sessions: u32,
}

impl TargetReading {
    #[must_use]
    pub fn offline(error: impl Into<String>) -> Self {
        Self {
            state: TargetState::Offline,
            checked_at: Some(Timestamp::now()),
            error: Some(error.into()),
            ..Self::default()
        }
    }

    /// The check could not be attempted, which says nothing about the target itself.
    #[must_use]
    pub fn not_checked(reason: impl Into<String>) -> Self {
        Self {
            state: TargetState::Unknown,
            ..Self::offline(reason)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatabaseAsset {
    #[serde(flatten)]
    pub config: TargetConfig,
    #[serde(flatten)]
    pub reading: TargetReading,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayRollup {
    pub gateway: String,
    pub total: usize,
    pub online: usize,
    pub offline: usize,
    pub unknown: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FleetIndexBy {
    Name,
    Host,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FleetQueryResult {
    pub total_fleet: usize,
    pub matched_count: usize,
    pub alphabet_counts: BTreeMap<char, usize>,
    pub gateway_rollups: Vec<GatewayRollup>,
    pub items: Vec<DatabaseAsset>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// Stable name of the check, for translation and for recognising the same finding later.
    pub code: String,
    /// `Warning` or `Critical`.
    pub status: ComplianceStatus,
    pub value: Option<f64>,
    /// English text for logs and API clients.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PillarResult {
    pub status: ComplianceStatus,
    pub issues: Vec<Finding>,
    /// Codes of the checks of this pillar that have no reading.
    pub not_measured: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// An empty registry: only registered targets ever appear in it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            assets: RwLock::new(HashMap::new()),
        }
    }

    /// Adds or replaces a target. The last reading survives only if nothing changed, because a
    /// reading of the old address says nothing about the new one.
    pub fn register(&self, config: TargetConfig) -> Result<(), TargetConfigError> {
        config.validate()?;
        let mut guard = self.assets.write().unwrap_or_else(|e| e.into_inner());
        if guard.get(&config.name).is_some_and(|a| a.config == config) {
            return Ok(());
        }
        guard.insert(
            config.name.clone(),
            DatabaseAsset {
                config,
                reading: TargetReading::default(),
            },
        );
        Ok(())
    }

    pub fn remove(&self, name: &str) -> bool {
        self.assets
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name)
            .is_some()
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<DatabaseAsset> {
        self.assets
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
    }

    #[must_use]
    pub fn list(&self) -> Vec<DatabaseAsset> {
        let mut assets: Vec<DatabaseAsset> = self
            .assets
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        assets.sort_by(|a, b| a.config.name.cmp(&b.config.name));
        assets
    }

    /// Stores a reading, unless the target was removed or changed while it was being taken.
    pub fn apply_reading(&self, config: &TargetConfig, reading: TargetReading) -> bool {
        let mut guard = self.assets.write().unwrap_or_else(|e| e.into_inner());
        match guard.get_mut(&config.name) {
            Some(asset) if asset.config == *config => {
                asset.reading = reading;
                true
            }
            _ => false,
        }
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
        let mut gw_map: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
        let mut items = Vec::new();

        let q = search.map(str::to_ascii_lowercase);
        let want_letter = letter.map(|c| c.to_ascii_uppercase());

        for asset in guard.values() {
            let key_str = match index_by {
                FleetIndexBy::Name => asset.config.name.as_str(),
                FleetIndexBy::Host => asset.config.host.as_str(),
            };
            let first_ch = key_str
                .chars()
                .next()
                .map_or('#', |c| c.to_ascii_uppercase());
            *alphabet_counts.entry(first_ch).or_insert(0) += 1;

            let gw_name = asset
                .config
                .gateway_ref
                .clone()
                .unwrap_or_else(|| "unassigned".to_string());
            let entry = gw_map.entry(gw_name.clone()).or_insert((0, 0, 0));
            entry.0 += 1;
            match asset.reading.state {
                TargetState::Online => entry.1 += 1,
                TargetState::Offline => entry.2 += 1,
                TargetState::Unknown => {}
            }

            if let Some(gwf) = gateway_filter {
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
                    && !asset.config.name.to_ascii_lowercase().contains(needle)
                    && !asset.config.host.to_ascii_lowercase().contains(needle)
                {
                    continue;
                }
            }
            items.push(asset.clone());
        }

        items.sort_by(|a: &DatabaseAsset, b| a.config.name.cmp(&b.config.name));
        let gateway_rollups = gw_map
            .into_iter()
            .map(|(gateway, (total, online, offline))| GatewayRollup {
                gateway,
                total,
                online,
                offline,
                unknown: total.saturating_sub(online + offline),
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

        if !asset.config.environment.eq_ignore_ascii_case("sandbox") {
            return Err(ChaosError::NonSandboxForbidden(
                asset.config.name.clone(),
                asset.config.environment.clone(),
            ));
        }

        Ok(ChaosPlan {
            target: asset.config.name.clone(),
            environment: asset.config.environment.clone(),
            scenario,
            duration_secs: duration_secs.clamp(5, 120),
            rollback_command: format!(
                "nero-sentinel chaos-abort --target {} --scenario {:?}",
                asset.config.name, scenario
            ),
        })
    }
}

impl Default for FleetRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Collects the findings of one pillar.
#[derive(Default)]
struct Pillar {
    measured: usize,
    worst: Option<ComplianceStatus>,
    issues: Vec<Finding>,
    not_measured: Vec<String>,
}

impl Pillar {
    fn raise(&mut self, status: ComplianceStatus, code: &str, value: Option<f64>, message: String) {
        if self.worst != Some(ComplianceStatus::Critical) {
            self.worst = Some(status);
        }
        self.issues.push(Finding {
            code: code.to_string(),
            status,
            value,
            message,
        });
    }

    /// Returns the value, noting whether the check has a reading at all.
    fn measure<T>(&mut self, code: &str, value: Option<T>) -> Option<T> {
        match value {
            Some(_) => self.measured += 1,
            None => self.not_measured.push(code.to_string()),
        }
        value
    }

    fn percent(&mut self, code: &str, label: &str, value: Option<f64>, limits: (f64, f64)) {
        let Some(v) = self.measure(code, value) else {
            return;
        };
        let status = if v >= limits.1 {
            ComplianceStatus::Critical
        } else if v >= limits.0 {
            ComplianceStatus::Warning
        } else {
            return;
        };
        self.raise(status, code, Some(v), format!("{label}: {v:.1}%"));
    }

    fn over(&mut self, code: &str, label: &str, value: Option<u64>, limit: u64) {
        if let Some(v) = self.measure(code, value).filter(|v| *v > limit) {
            let message = format!("{label}: {v}");
            self.raise(ComplianceStatus::Warning, code, Some(v as f64), message);
        }
    }

    fn fault(&mut self, status: ComplianceStatus, code: &str, label: &str, value: Option<bool>) {
        if self.measure(code, value) == Some(true) {
            self.raise(status, code, None, label.to_string());
        }
    }

    fn finish(self) -> PillarResult {
        let status = match self.worst {
            Some(worst) => worst,
            None if self.measured == 0 => ComplianceStatus::Unknown,
            None => ComplianceStatus::Pass,
        };
        PillarResult {
            status,
            issues: self.issues,
            not_measured: self.not_measured,
        }
    }
}

const MAX_IDLE_IN_TRANSACTION_SECS: u64 = 3600;

/// Evaluates Census, Performance, Capacity, Replication, and Best Practices pillars.
#[must_use]
pub fn audit_database_5_pillars(db: &DatabaseAsset) -> DatabaseComplianceReport {
    use ComplianceStatus::{Critical, Warning};
    let (config, reading) = (&db.config, &db.reading);

    let mut census = Pillar::default();
    census.fault(
        Warning,
        "no_owner",
        "No owner contact recorded",
        Some(config.owner_contact.is_none()),
    );

    let mut performance = Pillar::default();
    let unreachable = match reading.state {
        TargetState::Unknown => None,
        TargetState::Online => Some(false),
        TargetState::Offline => Some(true),
    };
    performance.fault(
        Critical,
        "unreachable",
        "Database is unreachable",
        unreachable,
    );
    performance.over(
        "blocked_sessions",
        "Sessions waiting on a lock",
        reading.blocked_sessions.map(u64::from),
        0,
    );
    performance.over(
        "idle_in_transaction",
        "Longest idle transaction, seconds",
        reading.longest_idle_in_transaction_secs,
        MAX_IDLE_IN_TRANSACTION_SECS,
    );

    let mut capacity = Pillar::default();
    for (code, label, value, limits) in [
        (
            "storage",
            "Storage used",
            reading.storage_used_percent,
            (80.0, 90.0),
        ),
        (
            "tablespace",
            "Fullest tablespace",
            reading.max_tablespace_percent,
            (85.0, 95.0),
        ),
        (
            "connections",
            "Connections used",
            reading.connections_used_percent,
            (80.0, 95.0),
        ),
        (
            "wraparound",
            "Transaction ids used",
            reading.wraparound_percent,
            (40.0, 75.0),
        ),
    ] {
        let meaningless = match code {
            "wraparound" => config.engine != DbEngine::Postgresql,
            "tablespace" => config.engine != DbEngine::Oracle,
            _ => false,
        };
        if value.is_some() || !meaningless {
            capacity.percent(code, label, value, limits);
        }
    }

    let mut replication = Pillar::default();
    let lag_limit = match replication.measure("replication", reading.replication_mode) {
        None | Some(ReplicationMode::None) => None,
        Some(ReplicationMode::GoldenGate) => Some(60),
        Some(ReplicationMode::OracleDataGuard | ReplicationMode::PgStreaming) => Some(300),
    };
    if let Some(limit) = lag_limit {
        replication.fault(
            Critical,
            "replication_down",
            "Replication is down",
            reading.replication_up.map(|up| !up),
        );
        replication.over(
            "replication_lag",
            "Replication lag, seconds",
            reading.replication_lag_seconds,
            limit,
        );
    } else if reading.replication_mode.is_none() {
        replication
            .not_measured
            .extend(["replication_down", "replication_lag"].map(str::to_string));
    }
    replication.fault(
        Critical,
        "archiving_failing",
        "Log archiving is failing",
        reading.archiving_failing,
    );

    let mut best_practices = Pillar::default();
    for (code, label, value) in [
        (
            "large_tables",
            "Large tables without partitions",
            reading.non_partitioned_large_tables,
        ),
        (
            "no_statistics",
            "Tables without statistics",
            reading.tables_without_statistics,
        ),
        (
            "no_bind_variables",
            "Queries without bind variables",
            reading.bind_variable_issues,
        ),
    ] {
        best_practices.over(code, label, value.map(u64::from), 0);
    }
    best_practices.fault(
        Warning,
        "superuser",
        "The monitoring account can change the server; a read-only role is enough",
        reading.account_is_superuser,
    );
    if config.tls == TlsMode::Disable && !config.is_loopback() {
        best_practices.raise(
            Warning,
            "not_encrypted",
            None,
            "The monitoring connection is not encrypted".to_string(),
        );
    }

    let [census, performance, capacity, replication, best_practices] =
        [census, performance, capacity, replication, best_practices].map(Pillar::finish);
    let statuses = [
        census.status,
        performance.status,
        capacity.status,
        replication.status,
        best_practices.status,
    ];
    let overall = [
        ComplianceStatus::Critical,
        ComplianceStatus::Warning,
        ComplianceStatus::Unknown,
    ]
    .into_iter()
    .find(|s| statuses.contains(s))
    .unwrap_or(ComplianceStatus::Pass);

    DatabaseComplianceReport {
        database: config.name.clone(),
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

    fn config(name: &str, environment: &str) -> TargetConfig {
        TargetConfig {
            name: name.to_string(),
            engine: DbEngine::Postgresql,
            host: "127.0.0.1".to_string(),
            port: 5432,
            environment: environment.to_string(),
            database: None,
            username: Some("nero_monitor".to_string()),
            credential_ref: None,
            tls: TlsMode::Disable,
            change_username: None,
            change_credential_ref: None,
            gateway_ref: None,
            owner_contact: Some("dba on call".to_string()),
        }
    }

    fn healthy() -> TargetReading {
        TargetReading {
            state: TargetState::Online,
            connections_used_percent: Some(10.0),
            replication_mode: Some(ReplicationMode::None),
            tables_without_statistics: Some(0),
            ..TargetReading::default()
        }
    }

    #[test]
    fn a_new_registry_invents_nothing() {
        let reg = FleetRegistry::new();
        assert_eq!(
            reg.query(None, None, FleetIndexBy::Name, None).total_fleet,
            0
        );
        assert!(reg.audit_all().is_empty());
    }

    #[test]
    fn index_rollup_and_sandbox_only_chaos() {
        let reg = FleetRegistry::new();
        for (name, env) in [("orders", "sandbox"), ("billing", "lab"), ("outbox", "lab")] {
            reg.register(config(name, env)).expect("valid target");
        }
        assert!(reg.apply_reading(&config("orders", "sandbox"), healthy()));
        assert!(reg.apply_reading(
            &config("outbox", "lab"),
            TargetReading::offline("connection refused")
        ));

        let found = reg.query(None, Some('o'), FleetIndexBy::Name, None);
        assert_eq!((found.total_fleet, found.matched_count), (3, 2));
        let rollup = &found.gateway_rollups[0];
        assert_eq!((rollup.online, rollup.offline, rollup.unknown), (1, 1, 1));

        assert!(reg
            .plan_sandbox_chaos("orders", ChaosScenario::LockContention, 30)
            .is_ok());
        assert!(matches!(
            reg.plan_sandbox_chaos("billing", ChaosScenario::CpuLoadSpike, 30),
            Err(ChaosError::NonSandboxForbidden(_, _))
        ));
    }

    #[test]
    fn a_reading_of_an_old_address_is_dropped() {
        let reg = FleetRegistry::new();
        let old = config("orders", "lab");
        reg.register(old.clone()).expect("valid target");
        assert!(reg.apply_reading(&old, healthy()));
        reg.register(old.clone()).expect("same target again");
        assert_eq!(
            reg.get("orders").map(|a| a.reading.state),
            Some(TargetState::Online)
        );

        let moved = TargetConfig {
            port: 5433,
            ..old.clone()
        };
        reg.register(moved).expect("valid target");
        assert_eq!(
            reg.get("orders").map(|a| a.reading.state),
            Some(TargetState::Unknown)
        );
        assert!(!reg.apply_reading(&old, healthy()));
        assert!(reg.remove("orders"));
        assert!(!reg.apply_reading(&old, healthy()));
    }

    #[test]
    fn audit_separates_healthy_failing_and_not_measured() {
        let mut asset = DatabaseAsset {
            config: config("orders", "lab"),
            reading: TargetReading::default(),
        };
        let never_checked = audit_database_5_pillars(&asset);
        assert_eq!(never_checked.overall, ComplianceStatus::Unknown);
        assert_eq!(never_checked.capacity.status, ComplianceStatus::Unknown);

        asset.reading = healthy();
        let good = audit_database_5_pillars(&asset);
        assert_eq!(good.overall, ComplianceStatus::Pass);
        assert!(good.capacity.not_measured.contains(&"storage".to_string()));

        asset.reading.wraparound_percent = Some(80.0);
        asset.reading.connections_used_percent = Some(85.0);
        let bad = audit_database_5_pillars(&asset);
        assert_eq!(bad.capacity.status, ComplianceStatus::Critical);
        let codes: Vec<&str> = bad
            .capacity
            .issues
            .iter()
            .map(|f| f.code.as_str())
            .collect();
        assert_eq!(codes, ["connections", "wraparound"]);

        asset.reading = TargetReading::offline("connection refused");
        assert_eq!(
            audit_database_5_pillars(&asset).performance.status,
            ComplianceStatus::Critical
        );
    }

    #[test]
    fn rejects_targets_that_could_reach_other_secrets_or_sockets() {
        let ok = config("orders", "lab");
        let cases = [
            TargetConfig {
                name: "a b".to_string(),
                ..ok.clone()
            },
            TargetConfig {
                host: "/var/run/postgresql".to_string(),
                ..ok.clone()
            },
            TargetConfig {
                port: 0,
                ..ok.clone()
            },
            TargetConfig {
                credential_ref: Some("../etc/passwd".to_string()),
                ..ok.clone()
            },
            TargetConfig {
                username: None,
                ..ok.clone()
            },
        ];
        for case in cases {
            assert!(case.validate().is_err(), "expected refusal: {case:?}");
        }
        assert!(ok.validate().is_ok());
    }
}
