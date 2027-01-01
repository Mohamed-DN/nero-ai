//! Diagnosis of an alert: checks it again, gathers the facts and the notes, asks the local model.

use crate::library::search_library;
use crate::pg_store::PgStore;
use crate::sentinel_inventory::{require_admin, ApiError};
use crate::sentinel_notes::search_notes;
use crate::NeroControlPlane;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nero_contracts::MemoryChoice;
use nero_model_router::ChatCompletionRequest;
use nero_sentinel::{
    alerts::{Alert, AlertSource},
    diagnosis::{self, Diagnosis, Recheck, ScriptHint, Verdict},
    fleet::{audit_database_5_pillars, DbEngine, TargetState},
    notes::{Note, NoteEngine},
};
use serde::Deserialize;
use std::sync::Arc;

/// One day at the usual pace of a check every five minutes.
const HISTORY: i64 = 288;
const MAX_NOTES: usize = 2;
const MAX_SCRIPTS: usize = 3;
const MAX_ANSWER_TOKENS: u32 = 2000;

#[derive(Debug, Deserialize)]
pub(crate) struct DiagnoseParams {
    /// Language of the model's texts: `en` or `it`.
    lang: Option<String>,
}

pub(crate) async fn diagnose_alert(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(params): Query<DiagnoseParams>,
) -> Result<Json<Diagnosis>, ApiError> {
    require_admin(&st, &headers)?;
    let language = match params.lang.as_deref() {
        Some("it") => "Italian",
        _ => "English",
    };
    st.diagnose(&id, language).await.map(Json)
}

pub(crate) async fn list_diagnoses(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Diagnosis>>, ApiError> {
    st.pg
        .load_diagnoses(&id)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))
}

impl NeroControlPlane {
    fn find_alert(&self, id: &str) -> Option<Alert> {
        let alerts = &self.sentinel.alerts;
        alerts
            .active()
            .into_iter()
            .chain(alerts.recent_resolved())
            .find(|a| a.id == id)
    }

    async fn diagnose(&self, id: &str, language: &str) -> Result<Diagnosis, ApiError> {
        if self.gateway.kill_switch_enabled() {
            return Err((
                StatusCode::CONFLICT,
                "the kill switch is on: no database is contacted".to_string(),
            ));
        }
        // The model serves one question at a time.
        let _one = self.diagnosing.try_lock().map_err(|_| {
            (
                StatusCode::CONFLICT,
                "another diagnosis is running".to_string(),
            )
        })?;
        let missing = || (StatusCode::NOT_FOUND, format!("there is no alert '{id}'"));
        let alert = self.find_alert(id).ok_or_else(missing)?;
        let recheck = self.check_again(&alert).await;
        // The check may have changed it.
        let alert = self.find_alert(id).ok_or_else(missing)?;

        let asset = self.sentinel.fleet.get(&alert.target);
        let engine = asset.as_ref().map(|a| match a.config.engine {
            DbEngine::Oracle => NoteEngine::Oracle,
            _ => NoteEngine::Postgresql,
        });
        let history = match &asset {
            Some(_) => self
                .pg
                .load_sentinel_observations(&alert.target, HISTORY)
                .await
                .unwrap_or_default(),
            None => Vec::new(),
        };
        let earlier: Vec<Alert> = self
            .sentinel
            .alerts
            .recent_resolved()
            .into_iter()
            .filter(|a| a.target == alert.target && a.code == alert.code && a.id != alert.id)
            .collect();
        let facts = diagnosis::collect_facts(
            &alert,
            recheck,
            asset.as_ref().map(|a| &a.reading),
            &history,
            &earlier,
        );
        let notes: Vec<Note> = search_notes(
            &self.sentinel.notes,
            &self.pg,
            &self.router,
            &format!("{} {}", alert.code, alert.message),
            engine,
            MAX_NOTES,
        )
        .await
        .0
        .into_iter()
        .map(|found| found.note)
        .collect();

        let mut result = diagnosis::judge_by_rules(&alert, recheck, facts, &notes);
        // Nothing is left to explain when the check passes.
        if result.verdict != Verdict::Over {
            let about = notes.first().map_or("", |n| n.title.as_str());
            let query = format!("{about} {}", alert.message);
            result.scripts = self.related_scripts(&query, engine).await;
            self.ask_model(&mut result, &notes, language).await;
        }
        self.save_alerts().await;
        let saved = self.pg.save_diagnosis(&result).await;
        let _ = self.pg.record_write("sentinel.save_diagnosis", saved);
        Ok(result)
    }

    async fn related_scripts(&self, query: &str, engine: Option<NoteEngine>) -> Vec<ScriptHint> {
        let choice = MemoryChoice::Work;
        search_library(&self.pg, &self.router, choice, query, engine, MAX_SCRIPTS)
            .await
            .map(|found| if found.far { Vec::new() } else { found.parts })
            .unwrap_or_default()
            .into_iter()
            .map(|part| ScriptHint {
                source: part.source,
                title: part.title,
                first_line: part.first_line,
                only_reads: part.only_reads,
                licensed: part.licensed,
            })
            .collect()
    }

    async fn check_again(&self, alert: &Alert) -> Recheck {
        if alert.source == AlertSource::Log {
            return Recheck::NotRepeatable;
        }
        let unmeasured = if let Some(asset) = self.sentinel.fleet.get(&alert.target) {
            self.check_and_record(asset.config).await;
            self.sentinel.fleet.get(&alert.target).is_none_or(|asset| {
                let report = audit_database_5_pillars(&asset);
                asset.reading.state == TargetState::Unknown
                    || (asset.reading.state == TargetState::Offline && alert.code != "unreachable")
                    || [&report.performance, &report.capacity, &report.replication]
                        .iter()
                        .any(|p| p.not_measured.contains(&alert.code))
            })
        } else if let Some(monitor) = self.sentinel.monitors.get(&alert.target) {
            self.read_monitor(monitor.config).await;
            self.sentinel
                .monitors
                .get(&alert.target)
                .is_none_or(|monitor| {
                    monitor.reading.state == TargetState::Unknown
                        || (monitor.reading.state == TargetState::Offline
                            && alert.code != "unreachable")
                })
        } else {
            true
        };
        let still_open = self
            .sentinel
            .alerts
            .active()
            .iter()
            .any(|a| a.target == alert.target && a.code == alert.code);
        match (unmeasured, still_open) {
            (true, _) => Recheck::NotMeasured,
            (false, true) => Recheck::StillThere,
            (false, false) => Recheck::Passed,
        }
    }

    async fn ask_model(&self, result: &mut Diagnosis, notes: &[Note], language: &str) {
        let (system, user) = diagnosis::prompt(result, notes, language);
        let request = ChatCompletionRequest {
            model: "general".to_string(),
            messages: vec![
                serde_json::json!({ "role": "system", "content": system }),
                serde_json::json!({ "role": "user", "content": user }),
            ],
            temperature: Some(0.1),
            max_tokens: Some(MAX_ANSWER_TOKENS),
            tools: None,
            tool_choice: None,
            reasoning_effort: None,
            no_cache: true,
        };
        match self.router.route_chat_completion(&request).await {
            Ok(answer) => {
                let content = answer["choices"][0]["message"]["content"]
                    .as_str()
                    .unwrap_or_default();
                let model = answer["model"].as_str().unwrap_or("general");
                diagnosis::apply_answer(result, notes, content, model);
            }
            Err((_, reason)) => {
                eprintln!("[sentinel] diagnosis without the model: {reason}");
                result.problem = Some("the model does not answer".to_string());
            }
        }
    }
}

impl PgStore {
    async fn save_diagnosis(&self, diagnosis: &Diagnosis) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        let json = serde_json::to_value(diagnosis).map_err(|e| e.to_string())?;
        self.rows(
            "save sentinel.diagnoses",
            "INSERT INTO sentinel.diagnoses (id, alert_id, made_at, diagnosis) \
             VALUES ($1, $2, ($3::jsonb->>'made_at')::timestamptz, $3)",
            &[&diagnosis.id, &diagnosis.alert_id, &json],
        )
        .await
        .map(|_| ())
    }

    /// Diagnoses of one alert, newest first.
    pub(crate) async fn load_diagnoses(&self, alert_id: &str) -> Result<Vec<Diagnosis>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.rows(
            "load sentinel.diagnoses",
            "SELECT diagnosis FROM sentinel.diagnoses WHERE alert_id = $1 \
             ORDER BY made_at DESC LIMIT 10",
            &[&alert_id],
        )
        .await?
        .iter()
        .map(|row| serde_json::from_value(row.get(0)).map_err(|e| format!("diagnosis: {e}")))
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GpuResourceManager, ModelRouter, ToolGateway};
    use axum::{routing::post, Router};
    use nero_contracts::{AlignmentVariant, InferenceEngine};
    use nero_model_router::{BackendTarget, ProfileRoute};
    use nero_sentinel::diagnosis::DecidedBy;
    use serde_json::{json, Value};

    /// A model that always gives `answer`, and a control plane that uses it.
    async fn with_model(answer: &'static str) -> (Arc<NeroControlPlane>, HeaderMap) {
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(request): Json<Value>| async move {
                let facts = request["messages"][1]["content"].as_str().unwrap_or("");
                assert!(facts.contains("F1: ") && facts.contains("<note title="));
                Json(json!({ "model": "stand-in",
                             "choices": [{ "message": { "content": answer } }] }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port");
        let port = listener.local_addr().expect("address").port();
        tokio::spawn(async move { axum::serve(listener, app).await });
        let router = ModelRouter::new(3, std::time::Duration::from_secs(5));
        router.register_route(ProfileRoute {
            profile: "general".into(),
            primary: BackendTarget {
                backend_id: "stand-in".into(),
                model_id: "stand-in".into(),
                engine: InferenceEngine::LlamaCpp,
                alignment_variant: AlignmentVariant::Stock,
                base_url: format!("http://127.0.0.1:{port}/v1"),
                requires_gpu: false,
            },
            fallback: None,
        });
        control_plane(router)
    }

    fn control_plane(router: ModelRouter) -> (Arc<NeroControlPlane>, HeaderMap) {
        let gateway = ToolGateway::new().with_admin_token("test-token");
        let st = NeroControlPlane::new(
            Arc::new(gateway),
            Arc::new(GpuResourceManager::for_rtx_5070_ti(true)),
            Arc::new(router),
        );
        let mut headers = HeaderMap::new();
        headers.insert("x-nero-admin-token", "test-token".parse().expect("header"));
        (Arc::new(st), headers)
    }

    async fn run(
        st: &Arc<NeroControlPlane>,
        headers: &HeaderMap,
        id: &str,
    ) -> Result<Diagnosis, ApiError> {
        diagnose_alert(
            State(Arc::clone(st)),
            headers.clone(),
            Path(id.to_string()),
            Query(DiagnoseParams { lang: None }),
        )
        .await
        .map(|Json(d)| d)
    }

    const FALSE_ALARM: &str = r#"{"verdict": "false_alarm", "reason": "Nothing was found.",
        "facts": ["F2"], "cause": null, "steps": []}"#;

    #[tokio::test]
    async fn a_harmless_log_line_is_judged_and_its_alert_stays_open() {
        let (st, headers) = with_model(FALSE_ALARM).await;
        st.sentinel
            .watch_logs("orders", &["LOG: no corruption found".to_string()]);
        let id = st.sentinel.alerts.active()[0].id.clone();

        let refused = run(&st, &HeaderMap::new(), &id)
            .await
            .expect_err("no token");
        assert_eq!(refused.0, StatusCode::UNAUTHORIZED);
        let d = run(&st, &headers, &id).await.expect("diagnosis");
        assert_eq!(
            (d.verdict, d.decided_by),
            (Verdict::FalseAlarm, DecidedBy::Model)
        );
        assert_eq!(d.notes[0], "corruption");
        assert_eq!(st.sentinel.alerts.active().len(), 1);

        st.gateway.set_kill_switch(true);
        let refused = run(&st, &headers, &id).await.expect_err("kill switch");
        assert_eq!(refused.0, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn a_server_that_is_still_down_is_a_real_fault_whatever_the_model_says() {
        let (st, headers) = with_model(FALSE_ALARM).await;
        let config = serde_json::from_value(json!({
            "name": "orders", "engine": "postgresql", "host": "127.0.0.1", "port": 1,
            "environment": "lab", "username": "nero_monitor", "tls": "disable"
        }))
        .expect("target");
        st.sentinel.fleet.register(config).expect("registered");
        st.check_database("orders").await.expect("checked");
        let id = st.sentinel.alerts.active()[0].id.clone();
        let d = run(&st, &headers, &id).await.expect("diagnosis");
        assert_eq!((d.verdict, d.recheck), (Verdict::Real, Recheck::StillThere));
        assert!(d.problem.is_some());
        assert_eq!(d.notes[0], "unreachable");
    }

    #[tokio::test]
    async fn without_a_model_the_rules_and_the_note_remain() {
        let (st, headers) = control_plane(ModelRouter::new(3, std::time::Duration::from_secs(5)));
        st.sentinel
            .watch_logs("orders", &["ORA-01555: snapshot too old".to_string()]);
        let id = st.sentinel.alerts.active()[0].id.clone();
        let d = run(&st, &headers, &id).await.expect("diagnosis");
        assert_eq!(d.verdict, Verdict::Unclear);
        assert_eq!(d.problem.as_deref(), Some("the model does not answer"));
        assert_eq!(d.notes[0], "oracle-snapshot-too-old");
    }
}
