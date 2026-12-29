//! Native Rust Cron / Recurring Autonomous Task Scheduler
//! (inspired by Nous Hermes `cron/` & DeepSeek `packages/schedule`).
//!
//! Tracks recurring autonomous jobs (morning briefings, PG 19.0 audits, Qdrant sync,
//! Arena checks) with explicit enable/disable controls and Kill-Switch compliance.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::RwLock;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledJob {
    pub id: String,
    pub name: String,
    pub cron_expr: String,
    pub profile: String,
    pub prompt: String,
    pub target_skill: Option<String>,
    pub enabled: bool,
    pub run_count: u64,
    pub last_run_at: Option<Timestamp>,
    pub last_status: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateScheduleRequest {
    pub name: String,
    pub cron_expr: String,
    #[serde(default = "default_sched_profile")]
    pub profile: String,
    pub prompt: String,
    #[serde(default)]
    pub target_skill: Option<String>,
    #[serde(default)]
    pub enabled: bool,
}

fn default_sched_profile() -> String {
    "general".to_string()
}

pub struct HarnessScheduler {
    jobs: RwLock<HashMap<String, ScheduledJob>>,
}

impl HarnessScheduler {
    #[must_use]
    pub fn new() -> Self {
        let sched = Self {
            jobs: RwLock::new(HashMap::new()),
        };
        sched.seed_default_templates();
        sched
    }

    fn seed_default_templates(&self) {
        let now = Timestamp::now();
        for (id, name, cron, skill, prompt) in [
            (
                "sched-morning-briefing",
                "Morning Intelligence Briefing",
                "0 7 * * *",
                Some("web-research-verified"),
                "Summarize completed missions, PG 19.0 health, and latest Rust/LLM releases.",
            ),
            (
                "sched-pg19-health",
                "PG 19.0 Nightly Read-Only Health Audit",
                "0 2 * * *",
                Some("postgres-health-check"),
                "Inspect PostgreSQL 19.0 connection stats, bloat, and audit chain integrity.",
            ),
        ] {
            self.jobs.write().unwrap_or_else(|e| e.into_inner()).insert(
                id.to_string(),
                ScheduledJob {
                    id: id.to_string(),
                    name: name.to_string(),
                    cron_expr: cron.to_string(),
                    profile: "general".to_string(),
                    prompt: prompt.to_string(),
                    target_skill: skill.map(ToString::to_string),
                    enabled: false,
                    run_count: 0,
                    last_run_at: None,
                    last_status: "template_disabled".to_string(),
                    created_at: now,
                },
            );
        }
    }

    pub fn create(&self, req: CreateScheduleRequest) -> ScheduledJob {
        let job = ScheduledJob {
            id: format!("sched-{}", &Uuid::new_v4().simple().to_string()[..8]),
            name: req.name,
            cron_expr: req.cron_expr,
            profile: req.profile,
            prompt: req.prompt,
            target_skill: req.target_skill,
            enabled: req.enabled,
            run_count: 0,
            last_run_at: None,
            last_status: if req.enabled { "armed" } else { "paused" }.to_string(),
            created_at: Timestamp::now(),
        };
        self.jobs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(job.id.clone(), job.clone());
        job
    }

    pub fn list(&self) -> Vec<ScheduledJob> {
        let mut items: Vec<ScheduledJob> = self
            .jobs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        items
    }

    pub fn get(&self, id: &str) -> Option<ScheduledJob> {
        self.jobs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    pub fn toggle(&self, id: &str, enabled: bool) -> Option<ScheduledJob> {
        let mut g = self.jobs.write().unwrap_or_else(|e| e.into_inner());
        let job = g.get_mut(id)?;
        job.enabled = enabled;
        job.last_status = if enabled { "armed" } else { "paused" }.to_string();
        Some(job.clone())
    }

    pub fn record_run(&self, id: &str, status: impl Into<String>) -> Option<ScheduledJob> {
        let mut g = self.jobs.write().unwrap_or_else(|e| e.into_inner());
        let job = g.get_mut(id)?;
        job.run_count += 1;
        job.last_run_at = Some(Timestamp::now());
        job.last_status = status.into();
        Some(job.clone())
    }

    pub fn delete(&self, id: &str) -> bool {
        self.jobs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
            .is_some()
    }
}

impl Default for HarnessScheduler {
    fn default() -> Self {
        Self::new()
    }
}
