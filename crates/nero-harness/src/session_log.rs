//! Append-Only Session Event Log, Branching Fork, Hermes Middle-Window Compaction
//! & ShareGPT Trajectory Exporter (synthesizing DeepSeek `dsh` SessionStore +
//! Nous Hermes `context_compressor.py` & `trajectory.py`).
//!
//! **Privacy Invariant:** Only `MemoryMode::Standard` turns may ever be appended here.
//! `Ghost` (`secret_readonly`) and `Blackbox` (`detached`) sessions NEVER touch `SessionLogStore`.

use jiff::Timestamp;
use nero_contracts::MemoryChoice;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use tokio::sync::{Mutex, OwnedMutexGuard};
use uuid::Uuid;

/// Single immutable event in an append-only session log (preserving raw `reasoning_content` & `tool_calls`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionEvent {
    pub seq: u64,
    pub role: String,
    pub content: String,
    /// Compact reference labels only. Do not copy raw memory sources into the session.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memory_refs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// Persisted cross-turn dataflow taint marker (set when untrusted external input entered this turn).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tainted: bool,
    pub recorded_at: Timestamp,
}

/// Append-only durable session with fork lineage and compaction summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessSession {
    pub id: String,
    pub title: String,
    pub profile: String,
    /// Fixed when the chat starts: a chat never moves to other memories.
    #[serde(default)]
    pub memory_area: MemoryChoice,
    pub parent_session_id: Option<String>,
    pub forked_at_seq: Option<u64>,
    pub compacted_summary: Option<String>,
    pub compacted_up_to_seq: u64,
    pub events: Vec<SessionEvent>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl HarnessSession {
    /// Returns `true` if any persisted event in this session carried untrusted external taint.
    #[must_use]
    pub fn is_tainted(&self) -> bool {
        self.events.iter().any(|e| e.tainted)
    }
}

/// Summary view returned by `GET /api/v1/harness/sessions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub profile: String,
    /// Fixed when the chat starts: a chat never moves to other memories.
    #[serde(default)]
    pub memory_area: MemoryChoice,
    pub parent_session_id: Option<String>,
    pub forked_at_seq: Option<u64>,
    pub event_count: usize,
    pub compacted_up_to_seq: u64,
    pub updated_at: Timestamp,
}

/// Result of compacting middle turns (Hermes head/middle/tail compression).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactionReport {
    pub session_id: String,
    pub events_compacted: usize,
    pub events_remaining: usize,
    pub chars_saved: usize,
    pub compacted_summary: String,
}

/// Input draft for appending a single event to a `SessionLogStore`.
#[derive(Debug, Clone, Default)]
pub struct SessionEventInput {
    pub role: String,
    pub content: String,
    pub memory_citations: Vec<String>,
    pub reasoning_content: Option<String>,
    pub tool_calls: Option<serde_json::Value>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub tainted: bool,
}

/// Result of searching across persisted append-only sessions (Hermes `session_search`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSearchHit {
    pub session_id: String,
    pub session_title: String,
    pub profile: String,
    pub seq: Option<u64>,
    pub role: String,
    pub snippet: String,
    pub score: f64,
    /// That chat had read outside text, so these words may be somebody else's.
    #[serde(default)]
    pub tainted: bool,
}

/// Thread-safe append-only Session Log Store with per-session async serialization
/// and persist-first (`prepare_*` -> PG commit -> `commit`) helpers.
pub struct SessionLogStore {
    sessions: RwLock<HashMap<String, HarnessSession>>,
    session_locks: RwLock<HashMap<String, Arc<Mutex<()>>>>,
}

impl SessionLogStore {
    #[must_use]
    pub fn new() -> Self {
        Self {
            sessions: RwLock::new(HashMap::new()),
            session_locks: RwLock::new(HashMap::new()),
        }
    }

    /// Acquires an exclusive async lock for a single session ID so concurrent appends
    /// and compactions never race or overwrite each other across PG `.await` boundaries.
    pub async fn lock_session(&self, session_id: &str) -> OwnedMutexGuard<()> {
        let mutex = {
            let mut locks = self
                .session_locks
                .write()
                .unwrap_or_else(|e| e.into_inner());
            Arc::clone(
                locks
                    .entry(session_id.to_string())
                    .or_insert_with(|| Arc::new(Mutex::new(()))),
            )
        };
        mutex.lock_owned().await
    }

    /// Constructs a new `HarnessSession` without publishing it into RAM yet (persist-first).
    #[must_use]
    pub fn prepare_create(
        title: impl Into<String>,
        profile: impl Into<String>,
        memory_area: MemoryChoice,
    ) -> HarnessSession {
        let now = Timestamp::now();
        HarnessSession {
            id: Uuid::new_v4().to_string(),
            title: title.into(),
            profile: profile.into(),
            memory_area,
            parent_session_id: None,
            forked_at_seq: None,
            compacted_summary: None,
            compacted_up_to_seq: 0,
            events: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }

    /// Publishes a persisted `HarnessSession` into in-memory RAM after durable storage commits.
    pub fn commit(&self, session: HarnessSession) {
        self.sessions
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(session.id.clone(), session);
    }

    pub fn create(
        &self,
        title: impl Into<String>,
        profile: impl Into<String>,
        memory_area: MemoryChoice,
    ) -> HarnessSession {
        let sess = Self::prepare_create(title, profile, memory_area);
        self.commit(sess.clone());
        sess
    }

    fn build_event(next_seq: u64, input: SessionEventInput, now: Timestamp) -> SessionEvent {
        SessionEvent {
            seq: next_seq,
            role: input.role,
            content: input.content,
            memory_refs: input
                .memory_citations
                .iter()
                .filter_map(|citation| {
                    let (id, _) = citation.strip_prefix("[mem:")?.split_once('|')?;
                    (id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()))
                        .then(|| id.to_owned())
                })
                .collect(),
            reasoning_content: input.reasoning_content,
            tool_calls: input.tool_calls,
            tool_call_id: input.tool_call_id,
            tool_name: input.tool_name,
            tainted: input.tainted,
            recorded_at: now,
        }
    }

    /// Computes a new session snapshot with `inputs` appended WITHOUT mutating RAM yet.
    /// Caller should hold `lock_session(session_id)`, persist to PG, then call `commit(next)`.
    #[must_use]
    pub fn prepare_append_events(
        &self,
        session_id: &str,
        inputs: Vec<SessionEventInput>,
    ) -> Option<HarnessSession> {
        let mut sess = self.get(session_id)?;
        let now = Timestamp::now();
        for input in inputs {
            let next_seq = sess.events.last().map_or(1, |e| e.seq + 1);
            sess.events.push(Self::build_event(next_seq, input, now));
        }
        sess.updated_at = now;
        Some(sess)
    }

    /// Appends a raw event (preserving `reasoning_content` and `tool_calls` verbatim for DeepSeek thinking-in-tool-use).
    pub fn append(&self, session_id: &str, input: SessionEventInput) -> Option<SessionEvent> {
        let mut guard = self.sessions.write().unwrap_or_else(|e| e.into_inner());
        let sess = guard.get_mut(session_id)?;
        let next_seq = sess.events.last().map_or(1, |e| e.seq + 1);
        let now = Timestamp::now();
        let ev = Self::build_event(next_seq, input, now);
        sess.events.push(ev.clone());
        sess.updated_at = now;
        Some(ev)
    }

    /// Removes a session from in-memory RAM.
    pub fn remove(&self, id: &str) -> Option<HarnessSession> {
        self.sessions
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
    }

    /// Constructs a forked `HarnessSession` WITHOUT publishing it into RAM yet (persist-first).
    #[must_use]
    pub fn prepare_fork(
        &self,
        parent_id: &str,
        at_seq: Option<u64>,
        new_title: Option<String>,
    ) -> Option<HarnessSession> {
        let parent = self.get(parent_id)?;
        let max_seq = parent.events.last().map_or(0, |e| e.seq);
        let cut = at_seq.unwrap_or(max_seq).min(max_seq);
        let now = Timestamp::now();
        Some(HarnessSession {
            id: Uuid::new_v4().to_string(),
            title: new_title.unwrap_or_else(|| format!("{} (fork @{cut})", parent.title)),
            profile: parent.profile.clone(),
            memory_area: parent.memory_area,
            parent_session_id: Some(parent.id),
            forked_at_seq: Some(cut),
            compacted_summary: parent.compacted_summary,
            compacted_up_to_seq: parent.compacted_up_to_seq.min(cut),
            events: parent.events.into_iter().filter(|e| e.seq <= cut).collect(),
            created_at: now,
            updated_at: now,
        })
    }

    /// DeepSeek `dsh`-style non-destructive session fork at a specific sequence number (or latest).
    pub fn fork(
        &self,
        parent_id: &str,
        at_seq: Option<u64>,
        new_title: Option<String>,
    ) -> Option<HarnessSession> {
        let forked = self.prepare_fork(parent_id, at_seq, new_title)?;
        self.commit(forked.clone());
        Some(forked)
    }

    /// Computes a compacted session snapshot WITHOUT mutating RAM yet (persist-first).
    /// Preserves cross-turn `tainted` state onto the earliest remaining event if any drained
    /// event was tainted.
    #[must_use]
    pub fn prepare_compact(
        &self,
        session_id: &str,
        keep_tail: usize,
    ) -> Option<(HarnessSession, CompactionReport)> {
        let mut sess = self.get(session_id)?;
        let keep = keep_tail.clamp(2, 32);
        if sess.events.len() <= keep {
            let rep = CompactionReport {
                session_id: sess.id.clone(),
                events_compacted: 0,
                events_remaining: sess.events.len(),
                chars_saved: 0,
                compacted_summary: sess.compacted_summary.clone().unwrap_or_default(),
            };
            return Some((sess, rep));
        }

        let split_at = sess.events.len() - keep;
        let drained: Vec<SessionEvent> = sess.events.drain(0..split_at).collect();
        let drained_was_tainted = drained.iter().any(|e| e.tainted);
        if drained_was_tainted {
            if let Some(first_kept) = sess.events.first_mut() {
                first_kept.tainted = true;
            }
        }
        let mut raw_chars = 0usize;
        let mut digest_lines = Vec::new();
        if let Some(prev) = sess.compacted_summary.take() {
            if !prev.trim().is_empty() {
                digest_lines.push(prev);
            }
        }
        let mut last_seq = sess.compacted_up_to_seq;
        for ev in &drained {
            last_seq = ev.seq;
            raw_chars += ev.content.len() + ev.reasoning_content.as_ref().map_or(0, String::len);
            let snippet: String = ev.content.chars().take(80).collect();
            let tool_tag = ev
                .tool_name
                .as_deref()
                .map(|t| format!(" [{t}]"))
                .unwrap_or_default();
            digest_lines.push(format!(
                "- #{}{} ({}): {}",
                ev.seq, tool_tag, ev.role, snippet
            ));
        }

        let summary = digest_lines.join("\n");
        let summary_chars = summary.len();
        sess.compacted_summary = Some(summary.clone());
        sess.compacted_up_to_seq = last_seq;
        sess.updated_at = Timestamp::now();

        let rep = CompactionReport {
            session_id: sess.id.clone(),
            events_compacted: drained.len(),
            events_remaining: sess.events.len(),
            chars_saved: raw_chars.saturating_sub(summary_chars),
            compacted_summary: summary,
        };
        Some((sess, rep))
    }

    /// Hermes-style middle-window compaction: folds older turns into a structured summary
    /// and discards stale `reasoning_content` from older events while keeping the latest `keep_tail`
    /// events intact so KV cache fits comfortably on a 16 GB RTX 5070 Ti.
    pub fn compact(&self, session_id: &str, keep_tail: usize) -> Option<CompactionReport> {
        let (next, rep) = self.prepare_compact(session_id, keep_tail)?;
        self.commit(next);
        Some(rep)
    }

    /// Exports a session in ShareGPT trajectory JSON format (compatible with Hermes / Atropos / LoRA SFT).
    #[must_use]
    pub fn export_sharegpt(&self, session_id: &str) -> Option<serde_json::Value> {
        let guard = self.sessions.read().unwrap_or_else(|e| e.into_inner());
        let sess = guard.get(session_id)?;
        let mut conversations = Vec::new();
        if let Some(ref summary) = sess.compacted_summary {
            conversations.push(serde_json::json!({
                "from": "system",
                "value": format!("Compacted prior context:\n{summary}")
            }));
        }
        for ev in &sess.events {
            let from = match ev.role.as_str() {
                "user" => "human",
                "assistant" => "gpt",
                "tool" => "tool",
                _ => "system",
            };
            let mut val = ev.content.clone();
            if let Some(ref rc) = ev.reasoning_content {
                if !rc.trim().is_empty() {
                    val = format!("<think>\n{rc}\n</think>\n{val}");
                }
            }
            conversations.push(serde_json::json!({
                "from": from,
                "value": val,
                "tool_name": ev.tool_name,
            }));
        }
        Some(serde_json::json!({
            "format": "sharegpt-nero-v1",
            "session_id": sess.id,
            "title": sess.title,
            "profile": sess.profile,
            "parent_session_id": sess.parent_session_id,
            "conversations": conversations,
        }))
    }

    /// Restores a durable session hydrated from PostgreSQL 19.0 on startup.
    pub fn restore(&self, session: HarnessSession) {
        self.sessions
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(session.id.clone(), session);
    }

    /// Searches across all persisted `Standard` sessions (Hermes `session_search_tool`).
    /// Never contains Ghost or Blackbox turns because those never enter `SessionLogStore`.
    #[must_use]
    pub fn search(&self, query: &str, choice: MemoryChoice, limit: usize) -> Vec<SessionSearchHit> {
        let terms: Vec<String> = query
            .to_ascii_lowercase()
            .split_whitespace()
            .filter(|t| t.len() >= 2)
            .map(ToString::to_string)
            .collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let max_hits = limit.clamp(1, 20);
        let guard = self.sessions.read().unwrap_or_else(|e| e.into_inner());
        let mut hits = Vec::new();

        let readable = |s: &&HarnessSession| choice.reads(s.memory_area.saves_as());
        for sess in guard.values().filter(readable) {
            let tainted = sess.is_tainted();
            let title_lower = sess.title.to_ascii_lowercase();
            let title_bonus = terms
                .iter()
                .filter(|t| title_lower.contains(t.as_str()))
                .count() as f64
                * 0.5;

            if let Some(ref summary) = sess.compacted_summary {
                let s_low = summary.to_ascii_lowercase();
                let matched = terms.iter().filter(|t| s_low.contains(t.as_str())).count() as f64;
                if matched > 0.0 {
                    hits.push(SessionSearchHit {
                        session_id: sess.id.clone(),
                        session_title: sess.title.clone(),
                        profile: sess.profile.clone(),
                        seq: None,
                        role: "compacted_summary".to_string(),
                        snippet: summary.chars().take(240).collect(),
                        score: (matched / terms.len() as f64) + title_bonus,
                        tainted,
                    });
                }
            }

            for ev in &sess.events {
                let c_low = ev.content.to_ascii_lowercase();
                let matched = terms.iter().filter(|t| c_low.contains(t.as_str())).count() as f64;
                if matched > 0.0 {
                    hits.push(SessionSearchHit {
                        session_id: sess.id.clone(),
                        session_title: sess.title.clone(),
                        profile: sess.profile.clone(),
                        seq: Some(ev.seq),
                        role: ev.role.clone(),
                        snippet: ev.content.chars().take(240).collect(),
                        score: (matched / terms.len() as f64) + title_bonus,
                        tainted,
                    });
                }
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        hits.truncate(max_hits);
        hits
    }

    #[must_use]
    pub fn get(&self, session_id: &str) -> Option<HarnessSession> {
        self.sessions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(session_id)
            .cloned()
    }

    #[must_use]
    pub fn list(&self) -> Vec<SessionSummary> {
        self.list_for(MemoryChoice::All)
    }

    #[must_use]
    pub fn list_for(&self, choice: MemoryChoice) -> Vec<SessionSummary> {
        let mut out: Vec<SessionSummary> = self
            .sessions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|s| choice.reads(s.memory_area.saves_as()))
            .map(|s| SessionSummary {
                id: s.id.clone(),
                title: s.title.clone(),
                profile: s.profile.clone(),
                memory_area: s.memory_area,
                parent_session_id: s.parent_session_id.clone(),
                forked_at_seq: s.forked_at_seq,
                event_count: s.events.len(),
                compacted_up_to_seq: s.compacted_up_to_seq,
                updated_at: s.updated_at,
            })
            .collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
        out
    }
}

impl Default for SessionLogStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_survive_reload_without_copying_source_metadata() {
        let store = SessionLogStore::new();
        let session = store.create("fixture", "general", MemoryChoice::All);
        let event = store
            .append(
                &session.id,
                SessionEventInput {
                    role: "assistant".into(),
                    content: "answer".into(),
                    memory_citations: vec![
                        "[mem:abc12345|trust:user|src:source-marker]".into(),
                        "[mem:invalid!|trust:user|src:source-marker]".into(),
                    ],
                    ..SessionEventInput::default()
                },
            )
            .expect("append");
        let mut json = serde_json::to_value(event).expect("serialize");
        assert_eq!(json["memory_refs"], serde_json::json!(["abc12345"]));
        assert!(!json.to_string().contains("source-marker"));
        json.as_object_mut().expect("map").remove("memory_refs");
        let legacy: SessionEvent = serde_json::from_value(json).expect("legacy");
        assert!(legacy.memory_refs.is_empty());
        let export = store.export_sharegpt(&session.id).expect("export");
        assert!(!export.to_string().contains("abc12345"));
    }

    #[test]
    fn session_supports_append_fork_compaction_and_sharegpt_export() {
        let store = SessionLogStore::new();
        let s = store.create("Rust debug session", "coder", MemoryChoice::All);
        for i in 1..=6 {
            store.append(
                &s.id,
                SessionEventInput {
                    role: if i % 2 == 1 { "user" } else { "assistant" }.to_string(),
                    content: format!("turn content {i} {}", "x".repeat(220)),
                    reasoning_content: if i % 2 == 0 {
                        Some(format!("internal chain-of-thought step {i}"))
                    } else {
                        None
                    },
                    ..SessionEventInput::default()
                },
            );
        }

        // DeepSeek dsh-style fork at seq 3
        let fork = store.fork(&s.id, Some(3), None).expect("fork");
        assert_eq!(fork.parent_session_id.as_deref(), Some(s.id.as_str()));
        assert_eq!(fork.forked_at_seq, Some(3));
        assert_eq!(fork.events.len(), 3);

        // Hermes-style compaction keeping last 2 turns
        let rep = store.compact(&s.id, 2).expect("compact");
        assert_eq!(rep.events_compacted, 4);
        assert_eq!(rep.events_remaining, 2);
        assert!(rep.chars_saved > 0);

        // ShareGPT export preserves remaining reasoning in <think> tags + compacted summary
        let exp = store.export_sharegpt(&s.id).expect("sharegpt");
        assert_eq!(exp["format"], "sharegpt-nero-v1");
        assert_eq!(exp["conversations"].as_array().expect("arr").len(), 3);

        // Hermes cross-session recall search finds matches in both original and forked sessions
        let hits = store.search("Rust debug turn content", MemoryChoice::All, 10);
        assert!(hits.iter().any(|h| h.session_id == s.id));
        assert!(hits.iter().any(|h| h.session_id == fork.id));
    }
}
