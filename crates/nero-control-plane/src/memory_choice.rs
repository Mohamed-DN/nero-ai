//! All the memory, only work, or only personal: the operator's choice and the sorting of memories
//! (ADR-0036).

use crate::pg_store::PgStore;
use crate::sentinel_inventory::ApiError;
use crate::NeroControlPlane;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    Json,
};
use nero_contracts::{MemoryArea, MemoryChoice};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, RwLock};
use uuid::Uuid;

/// Memories moved by one request.
const MAX_SORTED_AT_ONCE: usize = 500;

/// The choice in force. Empty until it is known: a server that could not read it must not guess,
/// because the guess could open what the operator had closed.
#[derive(Debug, Default)]
pub(crate) struct ChoiceInForce(RwLock<Option<MemoryChoice>>);

impl ChoiceInForce {
    fn get(&self) -> Option<MemoryChoice> {
        *self.0.read().unwrap_or_else(|e| e.into_inner())
    }

    fn set(&self, choice: MemoryChoice) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Some(choice);
    }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct AreaQuery {
    pub(crate) memory_area: Option<MemoryChoice>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct ChoiceBody {
    memory_area: MemoryChoice,
}

#[derive(Debug, Serialize)]
pub(crate) struct ChoiceState {
    memory_area: MemoryChoice,
    work: usize,
    personal: usize,
    unsorted: usize,
}

#[derive(Debug, Deserialize)]
pub(crate) struct SortReq {
    ids: Vec<String>,
    area: MemoryArea,
}

impl NeroControlPlane {
    /// The choice in force, read again from PostgreSQL when the start could not read it.
    pub(crate) async fn memory_choice(&self) -> Result<MemoryChoice, ApiError> {
        if let Some(choice) = self.choice.get() {
            return Ok(choice);
        }
        let choice = self.pg.load_memory_choice().await.map_err(|e| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                format!("memory choice unknown: {e}"),
            )
        })?;
        self.choice.set(choice);
        Ok(choice)
    }

    /// The choice for one request. A chat keeps the one it started with, whatever is asked.
    pub(crate) async fn memory_choice_for(
        &self,
        asked: Option<MemoryChoice>,
        session_id: Option<&str>,
    ) -> Result<MemoryChoice, ApiError> {
        if let Some(session) = session_id.and_then(|id| self.harness.sessions.get(id)) {
            let fixed = session.memory_area;
            return match asked {
                Some(other) if other != fixed => Err((
                    StatusCode::CONFLICT,
                    format!(
                        "this chat uses {} memory: start a new one to change it",
                        fixed.as_str()
                    ),
                )),
                _ => Ok(fixed),
            };
        }
        match asked {
            Some(choice) => Ok(choice),
            None => self.memory_choice().await,
        }
    }

    /// Stores what tools and goal runs wrote in RAM. What PostgreSQL refuses waits for next time.
    pub(crate) async fn store_unsaved_memories(&self) {
        let _writing = self.memory_write_lock.lock().await;
        for (item, replaced) in self.memory.take_unsaved() {
            let written = self.pg.persist_memory_item(&item, &replaced).await;
            if self.pg.record_write("unsaved_memory", written).is_err() {
                self.memory.keep_unsaved(item.id);
            }
        }
    }
}

pub(crate) async fn get_choice(
    State(st): State<Arc<NeroControlPlane>>,
) -> Result<Json<ChoiceState>, ApiError> {
    let memory_area = st.memory_choice().await?;
    let items = st.memory.list_items();
    let count = |area| items.iter().filter(|i| i.area == area).count();
    Ok(Json(ChoiceState {
        memory_area,
        work: count(MemoryArea::Work),
        personal: count(MemoryArea::Personal),
        unsorted: count(MemoryArea::Unsorted),
    }))
}

pub(crate) async fn put_choice(
    State(st): State<Arc<NeroControlPlane>>,
    Json(body): Json<ChoiceBody>,
) -> Result<StatusCode, ApiError> {
    let written = st.pg.save_memory_choice(body.memory_area).await;
    st.pg
        .record_write("memory_choice", written)
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    st.choice.set(body.memory_area);
    Ok(StatusCode::NO_CONTENT)
}

/// Gives an area to memories. Nothing else moves a memory from one area to another.
pub(crate) async fn sort_memories(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<SortReq>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if req.ids.is_empty() || req.ids.len() > MAX_SORTED_AT_ONCE {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("between 1 and {MAX_SORTED_AT_ONCE} memories at once"),
        ));
    }
    let ids: Vec<Uuid> = req
        .ids
        .iter()
        .map(|id| Uuid::parse_str(id))
        .collect::<Result<_, _>>()
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e.to_string()))?;
    let _writing = st.memory_write_lock.lock().await;
    let written = st.pg.set_memory_area(&ids, req.area).await;
    st.pg
        .record_write("sort_memories", written)
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    let moved = st.memory.set_area(&req.ids, req.area);
    Ok(Json(serde_json::json!({ "moved": moved })))
}

pub(crate) async fn list_memory(
    State(st): State<Arc<NeroControlPlane>>,
    Query(query): Query<AreaQuery>,
) -> Result<Json<Vec<nero_memory::MemoryItem>>, ApiError> {
    let choice = st.memory_choice_for(query.memory_area, None).await?;
    Ok(Json(st.memory.list_items_for(choice)))
}

impl PgStore {
    async fn load_memory_choice(&self) -> Result<MemoryChoice, String> {
        if !self.is_configured() {
            return Ok(MemoryChoice::All);
        }
        let rows = self
            .rows(
                "load memory choice",
                "SELECT memory_area FROM memory.choice",
                &[],
            )
            .await?;
        match rows.first() {
            None => Ok(MemoryChoice::All),
            Some(row) => {
                let stored: String = row.get(0);
                MemoryChoice::from_stored(&stored)
                    .ok_or_else(|| format!("unknown memory choice '{stored}'"))
            }
        }
    }

    async fn save_memory_choice(&self, choice: MemoryChoice) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.rows(
            "save memory choice",
            "INSERT INTO memory.choice (memory_area) VALUES ($1) \
             ON CONFLICT (only_row) DO UPDATE \
               SET memory_area = EXCLUDED.memory_area, changed_at = now()",
            &[&choice.as_str()],
        )
        .await
        .map(|_| ())
    }

    async fn set_memory_area(&self, ids: &[Uuid], area: MemoryArea) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.rows_in(
            MemoryChoice::All,
            "sort memories",
            "UPDATE memory.items SET area = $2 WHERE id = ANY($1)",
            &[&ids, &area.as_str()],
        )
        .await
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_router, GpuResourceManager, ModelRouter, ToolGateway};
    use axum::{routing::post, Router};
    use nero_contracts::{AlignmentVariant, InferenceEngine};
    use nero_memory::{MemoryItem, MemoryKind, MemoryTrust};
    use nero_model_router::{BackendTarget, ProfileRoute};
    use serde_json::{json, Value};
    use std::future::IntoFuture;
    use std::sync::Mutex;

    /// Invented, and alike on purpose: only the area tells them apart.
    const WORK: &str = "The renewal meeting is on Tuesday with Acme Lathes";
    const PERSONAL: &str = "The renewal meeting is on Thursday with Doctor Quince";
    const UNSORTED: &str = "The renewal meeting is on Friday with Uncle Bramble";

    /// A model that first calls every tool that could bring something back, then answers.
    /// Keeps all it was given.
    async fn with_curious_model() -> (Arc<NeroControlPlane>, Arc<Mutex<Vec<String>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(request): Json<Value>| async move {
                let first = request["messages"]
                    .as_array()
                    .is_some_and(|m| m.iter().all(|m| m["role"] != "tool"));
                log.lock().expect("log").push(request.to_string());
                let call = |name: &str, args: Value| {
                    json!({ "id": format!("call-{name}"), "type": "function",
                            "function": { "name": name, "arguments": args.to_string() } })
                };
                let calls = json!([
                    call(
                        "memory_search",
                        json!({ "query": "renewal meeting", "limit": 20 })
                    ),
                    call(
                        "session_search",
                        json!({ "query": "renewal meeting", "limit": 20 })
                    ),
                    call("skills_list", json!({})),
                    call("skills_load", json!({ "name": "book-the-doctor" })),
                    call("databases_list", json!({})),
                ]);
                Json(if first {
                    json!({ "choices": [{ "message": { "content": "", "tool_calls": calls } }] })
                } else {
                    json!({ "choices": [{ "message": { "content": "Noted." } }] })
                })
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
        let st = Arc::new(NeroControlPlane::new(
            Arc::new(ToolGateway::new()),
            Arc::new(GpuResourceManager::for_rtx_5070_ti(true)),
            Arc::new(router),
        ));
        for (text, area) in [
            (WORK, MemoryArea::Work),
            (PERSONAL, MemoryArea::Personal),
            (UNSORTED, MemoryArea::Unsorted),
        ] {
            let mut item =
                MemoryItem::new(MemoryKind::Fact, "renewal meeting", text, MemoryTrust::User);
            item.area = area;
            st.memory.ingest(item);
        }
        (st, seen)
    }

    async fn send(
        st: &Arc<NeroControlPlane>,
        method: &str,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port");
        let address = listener.local_addr().expect("address");
        let server =
            tokio::spawn(axum::serve(listener, build_router(Arc::clone(st))).into_future());
        let method = reqwest::Method::from_bytes(method.as_bytes()).expect("method");
        let response = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("client")
            .request(method, format!("http://{address}{path}"))
            .json(&body)
            .send()
            .await
            .expect("answer");
        let status = response.status();
        let text = response.text().await.expect("body");
        server.abort();
        (
            status,
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        )
    }

    async fn ask(st: &Arc<NeroControlPlane>, extra: Value) -> (StatusCode, Value) {
        let mut body = json!({ "message": "When is the renewal meeting?", "profile": "general" });
        for (key, value) in extra.as_object().expect("object") {
            body[key] = value.clone();
        }
        send(st, "POST", "/api/v1/chat", body).await
    }

    #[tokio::test]
    async fn nothing_of_the_other_area_reaches_the_model_or_the_answer() {
        let (st, seen) = with_curious_model().await;
        for (choice, text) in [
            (MemoryChoice::Work, WORK),
            (MemoryChoice::Personal, PERSONAL),
            (MemoryChoice::All, UNSORTED),
        ] {
            // An earlier chat of each area, which session_search could bring back.
            let chat = st
                .harness
                .sessions
                .create("renewal meeting", "general", choice);
            st.harness.sessions.append(
                &chat.id,
                nero_harness::SessionEventInput {
                    role: "user".into(),
                    content: format!("renewal meeting: {text}"),
                    ..Default::default()
                },
            );
        }

        for (choice, own, others) in [
            ("work", WORK, [PERSONAL, UNSORTED]),
            ("personal", PERSONAL, [WORK, UNSORTED]),
        ] {
            seen.lock().expect("log").clear();
            let (status, answer) = ask(&st, json!({ "memory_area": choice })).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            let to_model = seen.lock().expect("log").join("\n");
            assert!(to_model.contains(own), "{choice}: its own memory is used");
            for other in others {
                assert!(
                    !to_model.contains(other),
                    "{choice}: {other} reached the model"
                );
                assert!(
                    !answer.to_string().contains(other),
                    "{choice}: {other} came back"
                );
            }
            assert_eq!(answer["memory_area"], choice);
        }
        seen.lock().expect("log").clear();
        let (_, answer) = ask(&st, json!({ "memory_area": "all" })).await;
        let to_model = seen.lock().expect("log").join("\n");
        for text in [WORK, PERSONAL, UNSORTED] {
            assert!(
                to_model.contains(text),
                "all: {text} is missing in {answer}"
            );
        }
    }

    #[tokio::test]
    async fn what_is_said_is_saved_in_the_area_of_the_choice() {
        let (st, _) = with_curious_model().await;
        for (choice, area) in [
            ("work", MemoryArea::Work),
            ("personal", MemoryArea::Personal),
            ("all", MemoryArea::Unsorted),
        ] {
            let message = format!("remember the word kumquat{choice}");
            let (status, _) = ask(
                &st,
                json!({ "memory_area": choice, "message": message.clone() }),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            let saved = st.memory.list_items();
            let episode = saved
                .iter()
                .find(|i| i.content.contains(&message))
                .expect("the chat is remembered");
            assert_eq!(episode.area, area);
        }
        // Each chat stays: a later one does not take its place.
        let found = st.memory.hybrid_search(
            "kumquatwork",
            MemoryChoice::Work,
            &["global".to_string()],
            false,
            None,
            5,
        );
        assert!(found
            .iter()
            .any(|hit| hit.item.content.contains("kumquatwork")));
    }

    #[tokio::test]
    async fn a_reply_written_after_outside_text_is_not_remembered() {
        for path in ["/api/v1/chat", "/api/v1/chat/stream"] {
            for tainted in [false, true] {
                let (st, _) = with_curious_model().await;
                let chats = &st.harness.sessions;
                let chat = chats.create("renewal", "general", MemoryChoice::All);
                let read = nero_harness::SessionEventInput {
                    role: "assistant".into(),
                    content: "what a page said".into(),
                    tainted,
                    ..Default::default()
                };
                chats.append(&chat.id, read);
                let body = json!({ "message": "and kumquat?", "profile": "general",
                    "session_id": chat.id });
                let (status, _) = send(&st, "POST", path, body).await;
                assert_eq!(status, StatusCode::OK);
                let items = st.memory.list_items();
                let episode = items
                    .iter()
                    .find(|item| item.content.contains("and kumquat?"))
                    .expect("the question is remembered");
                assert_eq!(episode.trust, MemoryTrust::Internal);
                assert_eq!(episode.content.contains("Noted."), !tainted, "{path}");
            }
        }
    }

    #[tokio::test]
    async fn a_request_without_a_choice_uses_the_one_in_force() {
        let (st, seen) = with_curious_model().await;
        let (status, _) = send(
            &st,
            "PUT",
            "/api/v1/memory/choice",
            json!({ "memory_area": "work" }),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        ask(&st, json!({})).await;
        assert!(!seen.lock().expect("log").join("\n").contains(PERSONAL));

        for path in ["/api/v1/memory/search", "/api/v1/memory/ppr-search"] {
            let (_, hits) = send(&st, "POST", path, json!({ "query": "renewal meeting" })).await;
            let hits = hits.to_string();
            assert!(hits.contains(WORK) && !hits.contains(PERSONAL), "{path}");
        }
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "memory_search", "arguments": { "query": "renewal meeting" } } });
        let (_, mcp) = send(&st, "POST", "/mcp", call).await;
        let mcp = mcp.to_string();
        assert!(mcp.contains(WORK) && !mcp.contains(PERSONAL), "{mcp}");
    }

    #[tokio::test]
    async fn a_chat_keeps_its_area_and_so_does_its_copy() {
        let (st, seen) = with_curious_model().await;
        let new = json!({ "title": "Plans", "memory_area": "personal" });
        let (_, chat) = send(&st, "POST", "/api/v1/harness/sessions", new).await;
        let id = chat["id"].as_str().expect("id").to_string();

        let (status, _) = ask(&st, json!({ "session_id": id, "memory_area": "work" })).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(
            seen.lock().expect("log").is_empty(),
            "the model was not asked"
        );
        let (status, answer) = ask(&st, json!({ "session_id": id })).await;
        assert_eq!(
            (status, &answer["memory_area"]),
            (StatusCode::OK, &json!("personal"))
        );

        let path = format!("/api/v1/harness/sessions/{id}/fork");
        let (_, copy) = send(&st, "POST", &path, json!({})).await;
        assert_eq!(copy["memory_area"], "personal");
        let (_, work) = send(
            &st,
            "GET",
            "/api/v1/harness/sessions?memory_area=work",
            json!({}),
        )
        .await;
        assert_eq!(work, json!([]));
    }

    #[tokio::test]
    async fn a_history_kept_by_the_page_is_read_only_in_its_own_area() {
        let (st, seen) = with_curious_model().await;
        let turn = |text: &str, area: Value| json!({ "role": "user", "content": text, "memory_area": area });
        ask(
            &st,
            json!({ "memory_area": "work", "memory_mode": "secret_readonly", "history": [
                turn("said at work", json!("work")),
                turn("said at home", json!("personal")),
                turn("said under all", json!("all")),
                { "role": "user", "content": "said who knows where" },
            ] }),
        )
        .await;
        let to_model = seen.lock().expect("log").join("\n");
        assert!(to_model.contains("said at work"));
        for other in ["said at home", "said under all", "said who knows where"] {
            assert!(!to_model.contains(other), "{other}");
        }
    }

    #[tokio::test]
    async fn work_tools_do_not_exist_for_personal_memory() {
        let (st, seen) = with_curious_model().await;
        ask(&st, json!({ "memory_area": "personal" })).await;
        let first = seen.lock().expect("log")[0].clone();
        assert!(first.contains("memory_search"));
        for tool in [
            "databases_list",
            "workspace_read",
            "mcp_call",
            "change_propose",
        ] {
            assert!(!first.contains(tool), "{tool} is offered");
            let (_, result) = send(
                &st,
                "POST",
                "/api/v1/harness/tools/execute",
                json!({ "tool_name": tool, "memory_area": "personal", "arguments": {} }),
            )
            .await;
            assert_eq!(result["allowed"], false, "{tool}");
            assert_eq!(result["blocked_by"], "memory_area_guard", "{tool}");
        }
    }

    #[tokio::test]
    async fn a_memory_changes_area_only_when_the_operator_sorts_it() {
        let (st, _) = with_curious_model().await;
        let (_, list) = send(
            &st,
            "GET",
            "/api/v1/memory/items?memory_area=personal",
            json!({}),
        )
        .await;
        assert!(!list.to_string().contains(UNSORTED));
        let id = st
            .memory
            .list_items()
            .into_iter()
            .find(|i| i.content == UNSORTED)
            .expect("seeded")
            .id;
        let body = json!({ "ids": [id], "area": "personal" });
        let (_, moved) = send(&st, "POST", "/api/v1/memory/sort", body).await;
        assert_eq!(moved["moved"], 1);
        let (_, list) = send(
            &st,
            "GET",
            "/api/v1/memory/items?memory_area=personal",
            json!({}),
        )
        .await;
        assert!(list.to_string().contains(UNSORTED));
        let (status, _) = send(
            &st,
            "POST",
            "/api/v1/memory/sort",
            json!({ "ids": [], "area": "work" }),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn a_server_that_cannot_read_the_choice_does_not_guess() {
        let mut st = NeroControlPlane::new(
            Arc::new(ToolGateway::new()),
            Arc::new(GpuResourceManager::for_rtx_5070_ti(true)),
            Arc::new(ModelRouter::new(3, std::time::Duration::from_secs(5))),
        );
        st.pg = Arc::new(PgStore::new(Some(
            "postgres://nobody@127.0.0.1:1/none".into(),
        )));
        let refused = st.memory_choice_for(None, None).await.expect_err("unknown");
        assert_eq!(refused.0, StatusCode::SERVICE_UNAVAILABLE);
        let named = st.memory_choice_for(Some(MemoryChoice::Work), None).await;
        assert_eq!(named.expect("named"), MemoryChoice::Work);
    }
}
