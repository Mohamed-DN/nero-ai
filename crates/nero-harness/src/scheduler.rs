//! Native Rust Cron / Recurring Autonomous Task Scheduler + 5-Field Cron Evaluator
//! (inspired by Nous Hermes `cron/` & DeepSeek `packages/schedule`).
//!
//! Supports standard 5-field UTC cron expressions (`min hour dom month dow` with `*`,
//! `*/step`, `a-b`, `a-b/step`, and comma lists `a,b,c`), deduplicates ticks per UTC
//! minute, persists through PostgreSQL 19.0, and obeys the global Kill Switch.

use jiff::{tz::TimeZone, Span, Timestamp};
use nero_contracts::MemoryChoice;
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
    #[serde(default)]
    pub memory_area: MemoryChoice,
    pub target_skill: Option<String>,
    pub enabled: bool,
    pub run_count: u64,
    pub last_run_at: Option<Timestamp>,
    pub last_status: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateScheduleRequest {
    pub name: String,
    pub cron_expr: String,
    #[serde(default = "default_sched_profile")]
    pub profile: String,
    pub prompt: String,
    /// Left out: the choice that the server has when the job is made.
    #[serde(default)]
    pub memory_area: Option<MemoryChoice>,
    #[serde(default)]
    pub target_skill: Option<String>,
    #[serde(default)]
    pub enabled: bool,
}

fn default_sched_profile() -> String {
    "general".to_string()
}

/// Validates a 5-field cron expression (`minute hour day_of_month month day_of_week`).
pub fn validate_cron_expr(expr: &str) -> Result<(), String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!(
            "cron expression must have exactly 5 fields (got {})",
            fields.len()
        ));
    }
    let bounds: [(u32, u32, &str); 5] = [
        (0, 59, "minute"),
        (0, 23, "hour"),
        (1, 31, "day-of-month"),
        (1, 12, "month"),
        (0, 7, "day-of-week"),
    ];
    for (field, (min_v, max_v, label)) in fields.iter().zip(bounds) {
        parse_cron_field(field, min_v, max_v, label)?;
    }
    Ok(())
}

/// Returns `true` if `expr` matches the UTC calendar fields of `ts`.
pub fn cron_matches_timestamp(expr: &str, ts: Timestamp) -> Result<bool, String> {
    let zdt = ts.to_zoned(TimeZone::UTC);
    let minute = u32::from(zdt.minute().unsigned_abs());
    let hour = u32::from(zdt.hour().unsigned_abs());
    let dom = u32::from(zdt.day().unsigned_abs());
    let month = u32::from(zdt.month().unsigned_abs());
    // jiff Weekday::to_sunday_zero_offset() -> Sunday=0 .. Saturday=6
    let dow = u32::from(zdt.weekday().to_sunday_zero_offset().unsigned_abs());

    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err("cron expression must have 5 fields".to_string());
    }
    let min_ok = parse_cron_field(fields[0], 0, 59, "minute")?.contains(&minute);
    let hr_ok = parse_cron_field(fields[1], 0, 23, "hour")?.contains(&hour);
    let dom_ok = parse_cron_field(fields[2], 1, 31, "day-of-month")?.contains(&dom);
    let mon_ok = parse_cron_field(fields[3], 1, 12, "month")?.contains(&month);
    let dow_vals = parse_cron_field(fields[4], 0, 7, "day-of-week")?;
    let dow_ok = dow_vals.contains(&dow) || (dow == 0 && dow_vals.contains(&7));

    Ok(min_ok && hr_ok && dom_ok && mon_ok && dow_ok)
}

/// Finds the next UTC timestamp (within the next 7 days) matching `expr`, formatted as RFC 3339.
#[must_use]
pub fn next_matching_utc(expr: &str, from: Timestamp) -> Option<String> {
    if validate_cron_expr(expr).is_err() {
        return None;
    }
    // Truncate to start of the next whole UTC minute.
    let z0 = from.to_zoned(TimeZone::UTC);
    let secs_past = i64::from(z0.second());
    let mut cursor = from.checked_add(Span::new().seconds(60 - secs_past)).ok()?;
    for _ in 0..(7 * 24 * 60) {
        if cron_matches_timestamp(expr, cursor).unwrap_or(false) {
            return Some(cursor.to_string());
        }
        cursor = cursor.checked_add(Span::new().seconds(60)).ok()?;
    }
    None
}

fn parse_cron_field(field: &str, min_v: u32, max_v: u32, label: &str) -> Result<Vec<u32>, String> {
    let mut vals = Vec::new();
    for part in field.split(',') {
        let (range_part, step) = if let Some((lhs, rhs)) = part.split_once('/') {
            let s: u32 = rhs
                .parse()
                .map_err(|_| format!("invalid step '{rhs}' in {label}"))?;
            if s == 0 {
                return Err(format!("step cannot be 0 in {label}"));
            }
            (lhs, s)
        } else {
            (part, 1)
        };

        let (start, end) = if range_part == "*" {
            (min_v, max_v)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let sv: u32 = a
                .parse()
                .map_err(|_| format!("invalid range start '{a}' in {label}"))?;
            let ev: u32 = b
                .parse()
                .map_err(|_| format!("invalid range end '{b}' in {label}"))?;
            if sv < min_v || ev > max_v || sv > ev {
                return Err(format!(
                    "range '{range_part}' out of bounds ({min_v}..={max_v}) in {label}"
                ));
            }
            (sv, ev)
        } else {
            let v: u32 = range_part
                .parse()
                .map_err(|_| format!("invalid value '{range_part}' in {label}"))?;
            if v < min_v || v > max_v {
                return Err(format!(
                    "value {v} out of bounds ({min_v}..={max_v}) in {label}"
                ));
            }
            if step == 1 {
                (v, v)
            } else {
                (v, max_v)
            }
        };

        let mut cur = start;
        while cur <= end {
            if !vals.contains(&cur) {
                vals.push(cur);
            }
            cur = cur.saturating_add(step);
            if cur == u32::MAX {
                break;
            }
        }
    }
    Ok(vals)
}

fn utc_minute_bucket(ts: Timestamp) -> i64 {
    ts.as_second() / 60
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
                    memory_area: MemoryChoice::All,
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

    /// Restores a persisted job hydrated from PostgreSQL 19.0 on startup.
    pub fn restore_job(&self, job: ScheduledJob) {
        self.jobs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(job.id.clone(), job);
    }

    /// Validates a 5-field cron expression and builds a `ScheduledJob` WITHOUT inserting it
    /// into RAM yet (persist-first).
    pub fn prepare_create(&self, req: CreateScheduleRequest) -> Result<ScheduledJob, String> {
        validate_cron_expr(&req.cron_expr)?;
        Ok(ScheduledJob {
            id: format!("sched-{}", &Uuid::new_v4().simple().to_string()[..8]),
            name: req.name,
            cron_expr: req.cron_expr.trim().to_string(),
            profile: req.profile,
            prompt: req.prompt,
            memory_area: req.memory_area.unwrap_or_default(),
            target_skill: req.target_skill,
            enabled: req.enabled,
            run_count: 0,
            last_run_at: None,
            last_status: if req.enabled { "armed" } else { "paused" }.to_string(),
            created_at: Timestamp::now(),
        })
    }

    /// Publishes a prepared `ScheduledJob` into RAM after durable storage commits.
    pub fn commit_job(&self, job: ScheduledJob) {
        self.jobs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(job.id.clone(), job);
    }

    /// Creates a new scheduled job after validating its 5-field cron expression.
    pub fn create(&self, req: CreateScheduleRequest) -> Result<ScheduledJob, String> {
        let job = self.prepare_create(req)?;
        self.commit_job(job.clone());
        Ok(job)
    }

    /// Atomically finds and claims all enabled jobs due at `now` under a single write lock,
    /// stamping `last_run_at = Some(now)` and incrementing `run_count` before releasing the lock
    /// so concurrent ticks in the same UTC minute can NEVER double-launch the same job.
    pub fn claim_due_jobs_at(&self, now: Timestamp) -> Vec<ScheduledJob> {
        let now_bucket = utc_minute_bucket(now);
        let mut guard = self.jobs.write().unwrap_or_else(|e| e.into_inner());
        let mut claimed = Vec::new();
        for job in guard.values_mut() {
            if !job.enabled {
                continue;
            }
            if let Some(last) = job.last_run_at {
                if utc_minute_bucket(last) == now_bucket {
                    continue;
                }
            }
            if cron_matches_timestamp(&job.cron_expr, now).unwrap_or(false) {
                job.run_count += 1;
                job.last_run_at = Some(now);
                job.last_status = "cron_claimed".to_string();
                claimed.push(job.clone());
            }
        }
        claimed
    }

    /// Returns all enabled jobs whose cron expression matches `now` and have NOT already
    /// fired in the same UTC minute bucket (read-only preview; use `claim_due_jobs_at` to launch).
    #[must_use]
    pub fn due_jobs_at(&self, now: Timestamp) -> Vec<ScheduledJob> {
        let now_bucket = utc_minute_bucket(now);
        let guard = self.jobs.read().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|job| {
                if !job.enabled {
                    return false;
                }
                if let Some(last) = job.last_run_at {
                    if utc_minute_bucket(last) == now_bucket {
                        return false;
                    }
                }
                cron_matches_timestamp(&job.cron_expr, now).unwrap_or(false)
            })
            .cloned()
            .collect()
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
        self.record_run_at(id, Timestamp::now(), status)
    }

    pub fn record_run_at(
        &self,
        id: &str,
        when: Timestamp,
        status: impl Into<String>,
    ) -> Option<ScheduledJob> {
        let mut g = self.jobs.write().unwrap_or_else(|e| e.into_inner());
        let job = g.get_mut(id)?;
        job.run_count += 1;
        job.last_run_at = Some(when);
        job.last_status = status.into();
        Some(job.clone())
    }

    /// Updates a job's `last_status` after background step execution without double-counting `run_count`.
    pub fn update_last_status(&self, id: &str, status: impl Into<String>) -> Option<ScheduledJob> {
        let mut g = self.jobs.write().unwrap_or_else(|e| e.into_inner());
        let job = g.get_mut(id)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_parser_validates_matches_and_deduplicates_per_minute() {
        assert!(validate_cron_expr("*/15 0-23 * * 1-5").is_ok());
        assert!(validate_cron_expr("0 7 * * *").is_ok());
        assert!(validate_cron_expr("invalid cron").is_err());
        assert!(validate_cron_expr("60 * * * *").is_err());

        // 2026-12-29T07:00:00Z (Tuesday, dow=2)
        let ts: Timestamp = "2026-12-29T07:00:10Z".parse().expect("ts");
        assert!(cron_matches_timestamp("0 7 * * *", ts).expect("match"));
        assert!(cron_matches_timestamp("*/15 7 * * 1-5", ts).expect("match"));
        assert!(!cron_matches_timestamp("15 7 * * *", ts).expect("no match"));
        assert!(next_matching_utc("0 7 * * *", ts).is_some());

        let sched = HarnessScheduler::new();
        sched.toggle("sched-morning-briefing", true);
        let due1 = sched.due_jobs_at(ts);
        assert_eq!(due1.len(), 1);
        assert_eq!(due1[0].id, "sched-morning-briefing");

        // Atomic claim fires ONCE per UTC minute and prevents concurrent double-launch!
        let claimed1 = sched.claim_due_jobs_at(ts);
        assert_eq!(claimed1.len(), 1);
        assert_eq!(claimed1[0].id, "sched-morning-briefing");
        assert_eq!(claimed1[0].run_count, 1);

        let ts_same_min: Timestamp = "2026-12-29T07:00:45Z".parse().expect("ts");
        assert!(sched.claim_due_jobs_at(ts_same_min).is_empty());
        assert!(sched.due_jobs_at(ts_same_min).is_empty());
    }
}
