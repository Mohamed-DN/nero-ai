//! NERO AI v5.0 — Autonomous Sentinel, WASI-Hardened RALPH & Fleet Intelligence Engine.
//!
//! Pure-Rust synthesis combining the strongest architectural features from `DB-AI`
//! (`origin/DN` + async/bulk branches) with 2025–2026 open-source Rust Agent OS & AI-DBA
//! leaders (`OpenFang`, `crystaldba/postgres-mcp`, `isdaniel/pgtuner_mcp`, `grafana/augurs`,
//! `sqlparser-rs` + WASI P2, and `MemOS` Skill Crystallization):
//! - `forecaster`: Sub-millisecond Holt Double Exponential Smoothing + MAD + CUSUM
//! - `watcher`: 100-line sliding-window log forensics ring buffer + burst deduplication
//! - `sql_guard`: Multi-dialect lexical/AST read-only SQL guard blocking stacked SQL & server RCE
//! - `hypopg`: HypoPG hypothetical index `EXPLAIN` cost-reduction & redundancy advisor
//! - `ralph`: Hardened RALPH decision engine + SHA-256 pinned Code-as-Data + Skill Crystallization
//! - `discovery`: Finds servers on the allowed addresses, without signing in
//! - `fleet`: Registered targets with an A–Z index, 5-pillar audit & sandbox-only chaos
//! - `alerts`: One alert per target and finding, opened, acknowledged and closed
//! - `notes`: Repair notes with their sources, searchable by code and by word
//! - `diagnosis`: Real fault or false alarm, from numbered facts and the notes
//! - `collector`: Read-only checks of registered PostgreSQL targets
//! - `sql_packs`: Sanitized zero-roundtrip JSON SQL packs for PostgreSQL 18 & Oracle 19c/23ai

pub mod alerts;
pub mod collector;
pub mod diagnosis;
pub mod discovery;
pub mod fleet;
pub mod forecaster;
pub mod hypopg;
pub mod library;
pub mod links;
pub mod monitors;
pub mod notes;
pub mod proxmox;
pub mod ralph;
pub mod script_run;
pub mod script_values;
pub mod sql_guard;
pub mod sql_packs;
pub mod watcher;

use alerts::AlertBook;
use fleet::{
    ChaosError, ChaosPlan, ChaosScenario, DatabaseComplianceReport, FleetIndexBy, FleetQueryResult,
    FleetRegistry,
};
use forecaster::{forecast_series, ForecastRequest, ForecastResult};
use hypopg::{evaluate_hypothetical_index, HypoPgEvaluationInput, HypoPgRecommendation};
use monitors::MonitorRegistry;
use notes::NoteBook;
use proxmox::{ProxmoxClient, ProxmoxClusterSnapshot};
use ralph::{RalphDecisionRequest, RalphEngine, RalphVerdict, SignedRunbook};
use sql_guard::{inspect_sql, SqlGuardMode, SqlGuardVerdict};
use sql_packs::{builtin_diagnostic_packs, DiagnosticSqlPack};
use watcher::{ForensicIncident, LogForensicsWatcher};

/// Unified pure-Rust facade for all NERO Sentinel v5.0 capabilities.
pub struct NeroSentinelEngine {
    pub watcher: LogForensicsWatcher,
    pub ralph: RalphEngine,
    pub fleet: FleetRegistry,
    pub alerts: AlertBook,
    pub monitors: MonitorRegistry,
    pub notes: NoteBook,
    pub proxmox: Option<ProxmoxClient>,
}

impl NeroSentinelEngine {
    #[must_use]
    pub fn new() -> Self {
        Self {
            watcher: LogForensicsWatcher::default(),
            ralph: RalphEngine::default(),
            fleet: FleetRegistry::new(),
            alerts: AlertBook::default(),
            monitors: MonitorRegistry::default(),
            notes: NoteBook::default(),
            proxmox: ProxmoxClient::from_env(),
        }
    }

    pub async fn proxmox_status(&self) -> ProxmoxClusterSnapshot {
        match &self.proxmox {
            Some(client) => client.fetch_cluster_snapshot().await,
            None => ProxmoxClusterSnapshot {
                configured: false,
                reachable: false,
                api_url: None,
                nodes: Vec::new(),
                guests: Vec::new(),
                note: "Set NERO_PVE_URL and NERO_PVE_TOKEN for live Proxmox VE telemetry."
                    .to_string(),
            },
        }
    }

    #[must_use]
    pub fn forecast(&self, req: &ForecastRequest) -> ForecastResult {
        forecast_series(req)
    }

    pub fn watch_logs(&self, target: &str, lines: &[String]) -> Vec<ForensicIncident> {
        let incidents = self.watcher.ingest_lines(target, lines);
        for incident in &incidents {
            self.alerts.record_incident(incident);
        }
        incidents
    }

    #[must_use]
    pub fn guard_sql(&self, sql: &str, mode: SqlGuardMode) -> SqlGuardVerdict {
        inspect_sql(sql, mode)
    }

    #[must_use]
    pub fn evaluate_hypopg(&self, input: &HypoPgEvaluationInput) -> HypoPgRecommendation {
        evaluate_hypothetical_index(input)
    }

    #[must_use]
    pub fn ralph_decide(&self, req: &RalphDecisionRequest) -> RalphVerdict {
        self.ralph.decide(req)
    }

    pub fn list_signed_runbooks(&self) -> Vec<SignedRunbook> {
        self.ralph.list_runbooks()
    }

    #[must_use]
    pub fn query_fleet(
        &self,
        search: Option<&str>,
        letter: Option<char>,
        index_by: FleetIndexBy,
        gateway_filter: Option<&str>,
    ) -> FleetQueryResult {
        self.fleet.query(search, letter, index_by, gateway_filter)
    }

    #[must_use]
    pub fn audit_fleet(&self) -> Vec<DatabaseComplianceReport> {
        self.fleet.audit_all()
    }

    pub fn plan_sandbox_chaos(
        &self,
        target: &str,
        scenario: ChaosScenario,
        duration_secs: u32,
    ) -> Result<ChaosPlan, ChaosError> {
        self.fleet
            .plan_sandbox_chaos(target, scenario, duration_secs)
    }

    #[must_use]
    pub fn diagnostic_packs(&self) -> Vec<DiagnosticSqlPack> {
        builtin_diagnostic_packs()
    }

    #[must_use]
    pub fn summary_json(&self) -> serde_json::Value {
        serde_json::json!({
            "fleet_targets": self.fleet.query(None, None, FleetIndexBy::Name, None).total_fleet,
            "signed_runbooks": self.ralph.list_runbooks().len(),
            "forensic_incidents": self.watcher.incidents_total(),
            "diagnostic_sql_packs": builtin_diagnostic_packs().len(),
        })
    }
}

impl Default for NeroSentinelEngine {
    fn default() -> Self {
        Self::new()
    }
}
