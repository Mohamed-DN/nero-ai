//! Real Tool Execution Engine & Native MCP JSON-RPC 2.0 Client/Server (v0.8.0).
//!
//! Replaces placeholder `"status": "dispatched"` stubs with real, verified executors:
//! - `web_search`: Self-hosted SearXNG JSON API (`NERO_SEARXNG_URL`) with Wikipedia/DuckDuckGo fallback
//! - `web_fetch`: Pure-Rust HTTPS (`rustls-tls`) fetcher with hard Anti-SSRF guard + HTML text extraction
//! - `memory_search` / `memory_write`: 10D HippoRAG 2 PPR memory (gated by `MemoryMode` hooks!)
//! - `skills_list` / `skills_load`: Real disk-backed `SkillCatalog` (`skills/**/skill.yaml`)
//! - `mcp_list_tools` / `mcp_call`: Real MCP Streamable HTTP JSON-RPC 2.0 client (`tools/list`, `tools/call`)
//! - `sql_inspect`: Real `nero-sentinel::sql_guard` lexical/AST read-only SQL verifier
//! - `workspace_list` / `workspace_read`: Path-jailed read-only workspace inspector (blocks `.env`/secrets)

use crate::database_tools::{self, Asker, DatabaseTools};
use crate::session_log::SessionLogStore;
use crate::skills_loader::SkillCatalog;
use crate::wasm_sandbox::{execute_wasm_sandbox, WasmExecRequest};
use nero_contracts::{MemoryAccess, MemoryArea, MemoryChoice, MemoryMode, RiskClass};
use nero_memory::{MemoryItem, MemoryKind, MemoryStatus, MemoryTrust, PermanentMemoryEngine};
use nero_sentinel::sql_guard::{inspect_sql, SqlGuardMode};
use nero_tool_gateway::egress::{
    extract_http_host, is_forbidden_resolved_ip, is_ssrf_forbidden_host,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

const MAX_FETCH_BYTES: usize = 256 * 1024;
const DEFAULT_MAX_CHARS: usize = 6_000;

/// Configured external or loopback MCP JSON-RPC 2.0 server endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub id: String,
    pub endpoint_url: String,
    pub transport: String,
    pub description: String,
    /// What the server is about. Not sorted: it is used only with all the memory.
    #[serde(default)]
    pub area: MemoryArea,
}

/// Publicly visible descriptor of an active built-in harness tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDescriptor {
    pub name: String,
    pub category: String,
    pub risk_class: RiskClass,
    pub description: String,
    pub available_in_secret_readonly: bool,
    pub available_in_detached: bool,
}

/// Real Rust executor wired into `NeroHarness`.
pub struct ToolExecutor {
    http: reqwest::Client,
    searxng_url: Option<String>,
    workspace_dir: Option<PathBuf>,
    mcp_servers: RwLock<Vec<McpServerConfig>>,
    sessions: Arc<SessionLogStore>,
    databases: OnceLock<Arc<dyn DatabaseTools>>,
}

impl ToolExecutor {
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_env_with_sessions(Arc::new(SessionLogStore::new()))
    }

    #[must_use]
    pub fn from_env_with_sessions(sessions: Arc<SessionLogStore>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("NERO-AI-Harness/1.0 (+https://github.com/Mohamed-DN/nero-ai)")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let searxng_url = std::env::var("NERO_SEARXNG_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty());

        let workspace_dir = std::env::var("NERO_WORKSPACE_DIR")
            .ok()
            .map(PathBuf::from)
            .filter(|p| p.is_dir());

        let mut servers = vec![McpServerConfig {
            id: "nero-local".to_string(),
            endpoint_url: std::env::var("NERO_LOCAL_MCP_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:8000/mcp".to_string()),
            transport: "streamable-http-jsonrpc-2.0".to_string(),
            description: "Built-in NERO Control Plane MCP Server (web, memory, skills, SQL guard)"
                .to_string(),
            // It answers with the choice of the server, not with the one of the chat.
            area: MemoryArea::Unsorted,
        }];

        // Optional comma-separated extra MCP servers: `id=url,id2=url2`
        if let Ok(extra) = std::env::var("NERO_MCP_SERVERS") {
            for pair in extra.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if let Some((id, url)) = pair.split_once('=') {
                    servers.push(McpServerConfig {
                        id: id.trim().to_string(),
                        endpoint_url: url.trim().to_string(),
                        transport: "streamable-http-jsonrpc-2.0".to_string(),
                        description: "External configured MCP server".to_string(),
                        area: MemoryArea::Unsorted,
                    });
                }
            }
        }

        Self {
            http,
            searxng_url,
            workspace_dir,
            mcp_servers: RwLock::new(servers),
            sessions,
            databases: OnceLock::new(),
        }
    }

    /// Adds the database tools. Without them the catalog does not offer them.
    pub fn connect_databases(&self, tools: Arc<dyn DatabaseTools>) {
        let _ = self.databases.set(tools);
    }

    #[must_use]
    pub fn searxng_url(&self) -> Option<&str> {
        self.searxng_url.as_deref()
    }

    pub fn register_mcp_server(&self, cfg: McpServerConfig) {
        let mut g = self.mcp_servers.write().unwrap_or_else(|e| e.into_inner());
        g.retain(|s| s.id != cfg.id);
        g.push(cfg);
    }

    #[must_use]
    pub fn list_mcp_servers(&self) -> Vec<McpServerConfig> {
        self.mcp_servers
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Probes whether the configured self-hosted SearXNG engine is reachable.
    pub async fn probe_searxng(&self) -> bool {
        let Some(ref base) = self.searxng_url else {
            return false;
        };
        let url = format!("{base}/healthz");
        if let Ok(resp) = self
            .http
            .get(&url)
            .timeout(Duration::from_millis(1200))
            .send()
            .await
        {
            if resp.status().is_success() {
                return true;
            }
        }
        // Some SearXNG versions answer 200 on `/` instead of `/healthz`
        self.http
            .get(base)
            .timeout(Duration::from_millis(1200))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
    }

    /// Returns the complete capability catalog of real built-in tools.
    #[must_use]
    pub fn list_tool_descriptors(&self) -> Vec<ToolDescriptor> {
        let mut tools = vec![
            ToolDescriptor {
                name: "web_search".to_string(),
                category: "web".to_string(),
                risk_class: RiskClass::R1,
                description: "Search the web via self-hosted SearXNG (with Wikipedia/DDG fallback)."
                    .to_string(),
                available_in_secret_readonly: true,
                available_in_detached: true,
            },
            ToolDescriptor {
                name: "web_fetch".to_string(),
                category: "web".to_string(),
                risk_class: RiskClass::R1,
                description: "Fetch a public HTTP/HTTPS page with Anti-SSRF guard and HTML-to-text extraction."
                    .to_string(),
                available_in_secret_readonly: true,
                available_in_detached: true,
            },
            ToolDescriptor {
                name: "memory_search".to_string(),
                category: "memory".to_string(),
                risk_class: RiskClass::R0,
                description: "Search NERO 10D Permanent Memory via HippoRAG 2 Multi-Hop PPR (blocked in detached mode)."
                    .to_string(),
                available_in_secret_readonly: true,
                available_in_detached: false,
            },
            ToolDescriptor {
                name: "memory_write".to_string(),
                category: "memory".to_string(),
                risk_class: RiskClass::R2,
                description: "Persist a verified fact/procedure into 10D Permanent Memory (blocked in secret_readonly & detached)."
                    .to_string(),
                available_in_secret_readonly: false,
                available_in_detached: false,
            },
            ToolDescriptor {
                name: "session_search".to_string(),
                category: "memory".to_string(),
                risk_class: RiskClass::R0,
                description: "Search persisted append-only Standard sessions & compacted summaries (Hermes cross-session recall; blocked in detached)."
                    .to_string(),
                available_in_secret_readonly: true,
                available_in_detached: false,
            },
            ToolDescriptor {
                name: "skills_list".to_string(),
                category: "skills".to_string(),
                risk_class: RiskClass::R0,
                description: "List all real disk-backed skills loaded from skills/.".to_string(),
                available_in_secret_readonly: true,
                available_in_detached: true,
            },
            ToolDescriptor {
                name: "skills_load".to_string(),
                category: "skills".to_string(),
                risk_class: RiskClass::R0,
                description: "Read the full manifest & procedure of a named skill.".to_string(),
                available_in_secret_readonly: true,
                available_in_detached: true,
            },
            ToolDescriptor {
                name: "skill_create".to_string(),
                category: "skills".to_string(),
                risk_class: RiskClass::R2,
                description: "Autonomously create a reusable Hermes-compatible SKILL.md under skills/learned/ (Standard mode only)."
                    .to_string(),
                available_in_secret_readonly: false,
                available_in_detached: false,
            },
            ToolDescriptor {
                name: "mcp_list_tools".to_string(),
                category: "mcp".to_string(),
                risk_class: RiskClass::R1,
                description: "Call JSON-RPC 2.0 `tools/list` on a registered MCP server and compute SHA-256 descriptor hashes."
                    .to_string(),
                available_in_secret_readonly: true,
                available_in_detached: true,
            },
            ToolDescriptor {
                name: "mcp_call".to_string(),
                category: "mcp".to_string(),
                risk_class: RiskClass::R2,
                description: "Invoke a remote or local MCP server tool via JSON-RPC 2.0 `tools/call`."
                    .to_string(),
                available_in_secret_readonly: true,
                available_in_detached: true,
            },
            ToolDescriptor {
                name: "sql_inspect".to_string(),
                category: "dba".to_string(),
                risk_class: RiskClass::R0,
                description: "Inspect a SQL query with NERO Sentinel's Lexical/AST Read-Only SQL Guard."
                    .to_string(),
                available_in_secret_readonly: true,
                available_in_detached: true,
            },
            ToolDescriptor {
                name: "workspace_list".to_string(),
                category: "workspace".to_string(),
                risk_class: RiskClass::R0,
                description: "List files in the jailed workspace directory (blocks path traversal)."
                    .to_string(),
                available_in_secret_readonly: true,
                available_in_detached: true,
            },
            ToolDescriptor {
                name: "workspace_read".to_string(),
                category: "workspace".to_string(),
                risk_class: RiskClass::R0,
                description: "Read a file inside the jailed workspace (blocks .env/private keys)."
                    .to_string(),
                available_in_secret_readonly: true,
                available_in_detached: true,
            },
            ToolDescriptor {
                name: "wasm_exec".to_string(),
                category: "sandbox".to_string(),
                risk_class: RiskClass::R2,
                description: "Execute a zero-capability, fuel-metered, memory-capped WebAssembly (WAT/Wasm) module inside wasmi 2.0 (ADR-0025)."
                    .to_string(),
                available_in_secret_readonly: true,
                available_in_detached: true,
            },
        ];
        if self.databases.get().is_some() {
            tools.extend(database_tools::descriptors());
        }
        tools
    }

    /// Generates OpenAI-compatible `tools` JSON schemas filtered cleanly by `MemoryMode`.
    #[must_use]
    pub fn openai_tool_definitions(&self, access: MemoryAccess) -> Vec<serde_json::Value> {
        let MemoryAccess { mode, choice } = access;
        let mut defs = vec![
            fn_schema(
                "web_search",
                "Search the live web using self-hosted SearXNG (with public fallback) for up-to-date docs, releases, or facts.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search query string" },
                        "limit": { "type": "integer", "description": "Max results (1-10)", "default": 5 }
                    },
                    "required": ["query"]
                }),
            ),
            fn_schema(
                "web_fetch",
                "Fetch and read a public http/https webpage (Anti-SSRF protected, strips HTML into plain text).",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Public https:// or http:// URL" },
                        "max_chars": { "type": "integer", "description": "Max characters to return", "default": 6000 }
                    },
                    "required": ["url"]
                }),
            ),
            fn_schema(
                "skills_list",
                "List all available reusable NERO skills loaded from disk.",
                serde_json::json!({ "type": "object", "properties": {} }),
            ),
            fn_schema(
                "skills_load",
                "Load the full instructions and permissions of a specific NERO skill by name.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "Exact skill name" }
                    },
                    "required": ["name"]
                }),
            ),
            fn_schema(
                "mcp_list_tools",
                "List tools exposed by a registered MCP JSON-RPC 2.0 server (e.g. 'nero-local').",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "server_id": { "type": "string", "description": "MCP server ID (default: nero-local)" }
                    }
                }),
            ),
            fn_schema(
                "mcp_call",
                "Invoke a tool on a registered MCP JSON-RPC 2.0 server.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "server_id": { "type": "string", "description": "MCP server ID" },
                        "tool_name": { "type": "string", "description": "Remote MCP tool name" },
                        "arguments": { "type": "object", "description": "Tool arguments JSON object" }
                    },
                    "required": ["server_id", "tool_name"]
                }),
            ),
            fn_schema(
                "sql_inspect",
                "Validate whether a SQL statement is strictly read-only safe using NERO Sentinel SQL Guard.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "sql": { "type": "string", "description": "SQL query to check" }
                    },
                    "required": ["sql"]
                }),
            ),
            fn_schema(
                "wasm_exec",
                "Execute pure deterministic WebAssembly (WAT) inside NERO's fuel-metered, zero-capability wasmi 2.0 sandbox.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "wat": { "type": "string", "description": "WebAssembly Text Format (WAT) module" },
                        "function": { "type": "string", "description": "Exported function name", "default": "run" },
                        "args": { "type": "array", "items": { "type": "integer" }, "description": "Integer arguments" },
                        "fuel_limit": { "type": "integer", "description": "Max instruction fuel (1..500000)", "default": 50000 }
                    },
                    "required": ["wat", "function"]
                }),
            ),
        ];

        if mode.allows_memory_read() {
            defs.push(fn_schema(
                "memory_search",
                "Search NERO 10D Permanent Memory (HippoRAG 2 Multi-Hop PPR) for past lessons, facts, and project context.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search query" },
                        "limit": { "type": "integer", "description": "Max items", "default": 5 }
                    },
                    "required": ["query"]
                }),
            ));
            defs.push(fn_schema(
                "session_search",
                "Search prior persisted append-only Standard conversation sessions and compacted summaries for earlier debugging context.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Keywords to match across past sessions" },
                        "limit": { "type": "integer", "description": "Max matches (1-20)", "default": 5 }
                    },
                    "required": ["query"]
                }),
            ));
        }

        if mode.allows_memory_write() {
            defs.push(fn_schema(
                "memory_write",
                "Store a verified fact or reusable lesson in NERO 10D Permanent Memory (disabled in private modes).",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "subject": { "type": "string", "description": "Short topic key" },
                        "content": { "type": "string", "description": "Fact or procedure to remember" }
                    },
                    "required": ["subject", "content"]
                }),
            ));
            defs.push(fn_schema(
                "skill_create",
                "Extract a verified reusable procedure into a portable Hermes-style SKILL.md file (Standard mode only).",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "Lowercase slug (a-z, 0-9, '-')" },
                        "description": { "type": "string", "description": "Concise purpose (>=10 chars)" },
                        "instructions": { "type": "string", "description": "Step-by-step reusable procedure" },
                        "agent": { "type": "string", "description": "Target agent name", "default": "nero-core" }
                    },
                    "required": ["name", "description", "instructions"]
                }),
            ));
        }

        if self.databases.get().is_some() {
            defs.extend(
                database_tools::definitions()
                    .into_iter()
                    .filter(|(name, ..)| database_tools::allowed_in(name, mode))
                    .map(|(name, description, schema)| fn_schema(name, description, schema)),
            );
        }

        let servers = self.list_mcp_servers();
        defs.retain(|def| match def["function"]["name"].as_str() {
            Some("mcp_call" | "mcp_list_tools") => servers.iter().any(|s| choice.reads(s.area)),
            Some(name) => self
                .refused_for(name, &serde_json::Value::Null, choice)
                .is_none(),
            None => false,
        });
        defs
    }

    /// Maps a tool name to its `RiskClass`.
    #[must_use]
    pub fn risk_class_for(tool_name: &str) -> RiskClass {
        match tool_name.replace('.', "_").as_str() {
            tool if database_tools::is_database_read(tool) => RiskClass::R0,
            "memory_search" | "session_search" | "skills_list" | "skills_load" | "sql_inspect"
            | "workspace_list" | "workspace_read" => RiskClass::R0,
            "web_search" | "web_fetch" | "mcp_list_tools" => RiskClass::R1,
            "memory_write" | "skill_create" | "mcp_call" | "wasm_exec" => RiskClass::R2,
            _ => RiskClass::R2,
        }
    }

    /// Returns `true` when a tool has no side effects and can safely execute in parallel fan-out.
    #[must_use]
    pub fn is_read_only_tool(tool_name: &str) -> bool {
        let tool = tool_name.trim().to_ascii_lowercase().replace('.', "_");
        database_tools::is_database_read(&tool)
            || matches!(
                tool.as_str(),
                "web_search"
                    | "web_fetch"
                    | "memory_search"
                    | "session_search"
                    | "skills_list"
                    | "skills_load"
                    | "mcp_list_tools"
                    | "sql_inspect"
                    | "workspace_list"
                    | "workspace_read"
            )
    }

    /// Returns `true` when a tool performs external network egress (relevant to Lethal Trifecta).
    #[must_use]
    pub fn is_egress_tool(tool_name: &str, args: &serde_json::Value) -> bool {
        let norm = tool_name.trim().to_ascii_lowercase().replace('.', "_");
        match norm.as_str() {
            "web_search" | "web_fetch" => true,
            "mcp_call" | "mcp_list_tools" => {
                args["server_id"].as_str().unwrap_or("nero-local") != "nero-local"
            }
            _ => false,
        }
    }

    /// Queries an MCP server's live `tools/list` endpoint and computes the canonical SHA-256
    /// digest for `remote_tool` (stripping any server-claimed `descriptor_sha256` field)
    /// so `ToolGateway` can enforce fail-closed rug-pull pinning before `tools/call`.
    pub async fn resolve_mcp_tool_descriptor_sha256(
        &self,
        server_id: &str,
        remote_tool: &str,
    ) -> Result<String, String> {
        let Some(server) = self
            .list_mcp_servers()
            .into_iter()
            .find(|s| s.id == server_id)
        else {
            return Err(format!("mcp_server_not_registered:{server_id}"));
        };
        let rpc = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/list",
            "params": {}
        });
        let resp = self
            .http
            .post(&server.endpoint_url)
            .json(&rpc)
            .send()
            .await
            .map_err(|e| format!("mcp_tools_list_unreachable:{e}"))?;
        if !resp.status().is_success() {
            return Err(format!("mcp_tools_list_http_{}", resp.status().as_u16()));
        }
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("mcp_tools_list_invalid_json:{e}"))?;
        let Some(tools) = body["result"]["tools"].as_array() else {
            return Err("mcp_tools_list_missing_tools_array".to_string());
        };
        let Some(found) = tools
            .iter()
            .find(|t| t["name"].as_str() == Some(remote_tool))
        else {
            return Err(format!(
                "mcp_tool_not_advertised:{server_id}::{remote_tool}"
            ));
        };
        let mut canonical = found.clone();
        if let Some(obj) = canonical.as_object_mut() {
            obj.remove("descriptor_sha256");
        }
        Ok(compute_descriptor_sha256(&canonical))
    }

    /// Runs a database tool, or returns `None` when `tool_name` is not one.
    pub async fn call_databases(
        &self,
        tool_name: &str,
        args: &serde_json::Value,
        mode: MemoryMode,
        asker: &Asker,
    ) -> Option<serde_json::Value> {
        let tool = tool_name.trim().to_ascii_lowercase().replace('.', "_");
        if !database_tools::is_database_tool(&tool) {
            return None;
        }
        let databases = self.databases.get()?;
        if !database_tools::allowed_in(&tool, mode) {
            return Some(serde_json::json!({
                "ok": false,
                "error": format!("{}_blocks_{tool}", mode.as_str())
            }));
        }
        Some(databases.call(&tool, args, asker).await)
    }

    /// Why a tool may not run under the operator's choice, or `None` when it may.
    /// Monitored databases and the source tree are work; another MCP server is used only in the
    /// area that the operator gave it.
    #[must_use]
    pub fn refused_for(
        &self,
        tool_name: &str,
        args: &serde_json::Value,
        choice: MemoryChoice,
    ) -> Option<String> {
        let tool = tool_name.trim().to_ascii_lowercase().replace('.', "_");
        let area = if database_tools::is_database_tool(&tool) || tool.starts_with("workspace_") {
            MemoryArea::Work
        } else if matches!(tool.as_str(), "mcp_call" | "mcp_list_tools") {
            let id = args["server_id"].as_str().unwrap_or("nero-local");
            self.list_mcp_servers()
                .into_iter()
                .find(|server| server.id == id)
                .map_or(MemoryArea::Unsorted, |server| server.area)
        } else {
            return None;
        };
        (!choice.reads(area)).then(|| format!("memory_{}_blocks_{tool}", choice.as_str()))
    }

    /// Executes a real built-in tool call (caller MUST already have passed `PreToolUse` + `ToolGateway`!).
    pub async fn execute(
        &self,
        tool_name: &str,
        args: &serde_json::Value,
        memory: &PermanentMemoryEngine,
        skills: &SkillCatalog,
        access: MemoryAccess,
    ) -> serde_json::Value {
        self.execute_with_trust(tool_name, args, memory, skills, access, false)
            .await
    }

    /// Executes a built-in tool call with explicit run taint state so tainted runs
    /// quarantine written memories and cannot mint persistent skills.
    pub async fn execute_with_trust(
        &self,
        tool_name: &str,
        args: &serde_json::Value,
        memory: &PermanentMemoryEngine,
        skills: &SkillCatalog,
        access: MemoryAccess,
        tainted: bool,
    ) -> serde_json::Value {
        self.execute_with_context(tool_name, args, memory, skills, access, tainted, true)
            .await
    }

    /// Executes a built-in tool call with explicit taint and public-search-fallback controls.
    #[allow(clippy::too_many_arguments)]
    pub async fn execute_with_context(
        &self,
        tool_name: &str,
        args: &serde_json::Value,
        memory: &PermanentMemoryEngine,
        skills: &SkillCatalog,
        access: MemoryAccess,
        tainted: bool,
        allow_public_search_fallback: bool,
    ) -> serde_json::Value {
        let MemoryAccess { mode, choice } = access;
        if let Some(reason) = self.refused_for(tool_name, args, choice) {
            return serde_json::json!({ "ok": false, "error": reason });
        }
        let norm = tool_name.trim().to_ascii_lowercase().replace('.', "_");
        match norm.as_str() {
            "web_search" => {
                self.exec_web_search(args, allow_public_search_fallback)
                    .await
            }
            "web_fetch" => self.exec_web_fetch(args).await,
            "memory_search" => {
                if !mode.allows_memory_read() {
                    return serde_json::json!({
                        "ok": false,
                        "error": "detached_mode_blocks_all_memory_access"
                    });
                }
                let q = args["query"].as_str().unwrap_or_default();
                let limit = args["limit"].as_u64().unwrap_or(5).clamp(1, 20) as usize;
                let scopes = vec!["global".to_string(), "shared:agents".to_string()];
                let hits = memory.multi_hop_ppr_search(q, choice, &scopes, false, limit);
                serde_json::json!({
                    "ok": true,
                    "count": hits.len(),
                    "results": hits.into_iter().map(|h| serde_json::json!({
                        "subject": h.item.subject,
                        "content": h.item.content,
                        "score": h.rrf_score,
                        "citation": h.citation,
                    })).collect::<Vec<_>>()
                })
            }
            "memory_write" => {
                if !mode.allows_memory_write() {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("{}_blocks_memory_write", mode.as_str())
                    });
                }
                let subject = args["subject"].as_str().unwrap_or("note").trim();
                let content = args["content"].as_str().unwrap_or_default().trim();
                if content.is_empty() {
                    return serde_json::json!({ "ok": false, "error": "content is required" });
                }
                let (trust, status) = if tainted {
                    (MemoryTrust::Untrusted, MemoryStatus::Quarantined)
                } else {
                    (MemoryTrust::Internal, MemoryStatus::Active)
                };
                let mut item = MemoryItem::new(
                    MemoryKind::Fact,
                    subject.to_string(),
                    content.to_string(),
                    trust,
                );
                item.status = status;
                item.source_type = if tainted {
                    "harness_tool_tainted".to_string()
                } else {
                    "harness_tool".to_string()
                };
                item.source_ref = "tool:memory_write".to_string();
                item.area = choice.saves_as();
                let saved = memory.ingest_unsaved(item);
                serde_json::json!({
                    "ok": true,
                    "id": saved.id.to_string(),
                    "subject": saved.subject,
                    "trust": saved.trust.as_str(),
                    "status": format!("{:?}", saved.status).to_ascii_lowercase(),
                })
            }
            "session_search" => {
                if !mode.allows_memory_read() {
                    return serde_json::json!({
                        "ok": false,
                        "error": "detached_mode_blocks_all_session_recall"
                    });
                }
                let q = args["query"].as_str().unwrap_or_default();
                let limit = args["limit"].as_u64().unwrap_or(5).clamp(1, 20) as usize;
                let hits = self.sessions.search(q, choice, limit);
                serde_json::json!({
                    "ok": true,
                    "count": hits.len(),
                    "results": hits,
                })
            }
            "skills_list" => {
                let list = skills.list_for(choice);
                serde_json::json!({
                    "ok": true,
                    "skills_dir": skills.root_dir(),
                    "count": list.len(),
                    "skills": list.into_iter().map(|s| serde_json::json!({
                        "name": s.name,
                        "version": s.version,
                        "agent": s.agent,
                        "kind": s.skill_kind,
                        "risk_class": s.risk_class,
                        "description": s.description,
                        "source_path": s.source_path,
                    })).collect::<Vec<_>>()
                })
            }
            "skills_load" => {
                let name = args["name"].as_str().unwrap_or_default();
                match skills.get_for(name, choice) {
                    Some(sk) => serde_json::json!({ "ok": true, "skill": sk }),
                    None => serde_json::json!({
                        "ok": false,
                        "error": format!("skill '{name}' not found"),
                        "available": skills.list_for(choice).into_iter().map(|s| s.name).collect::<Vec<_>>()
                    }),
                }
            }
            "skill_create" | "skills_create" => {
                if !mode.allows_memory_write() {
                    return serde_json::json!({
                        "ok": false,
                        "error": format!("{}_blocks_skill_create", mode.as_str())
                    });
                }
                let name = args["name"].as_str().unwrap_or_default();
                let desc = args["description"].as_str().unwrap_or_default();
                let instructions = args["instructions"].as_str().unwrap_or_default();
                let agent = args["agent"].as_str().unwrap_or("nero-core");
                match skills.create_learned_skill(
                    name,
                    desc,
                    instructions,
                    agent,
                    tainted,
                    choice.saves_as(),
                ) {
                    Ok(sk) => serde_json::json!({ "ok": true, "skill": sk }),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }),
                }
            }
            "mcp_list_tools" => {
                let server_id = args["server_id"].as_str().unwrap_or("nero-local");
                self.exec_mcp_list_tools(server_id).await
            }
            "mcp_call" => {
                let server_id = args["server_id"].as_str().unwrap_or("nero-local");
                let remote_tool = args["tool_name"].as_str().unwrap_or_default();
                let tool_args = args
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({}));
                self.exec_mcp_call(server_id, remote_tool, tool_args).await
            }
            "sql_inspect" => {
                let sql = args["sql"].as_str().unwrap_or_default();
                let verdict = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
                serde_json::json!({
                    "ok": true,
                    "allowed": verdict.allowed,
                    "reason": verdict.reason,
                })
            }
            "workspace_list" => self.exec_workspace_list(args),
            "workspace_read" => self.exec_workspace_read(args),
            "wasm_exec" => match serde_json::from_value::<WasmExecRequest>(args.clone()) {
                Ok(req) => serde_json::to_value(execute_wasm_sandbox(&req)).unwrap_or_else(
                    |_| serde_json::json!({ "ok": false, "error": "serialize_failed" }),
                ),
                Err(e) => {
                    serde_json::json!({ "ok": false, "error": format!("invalid_wasm_exec_args: {e}") })
                }
            },
            other => serde_json::json!({
                "ok": false,
                "error": format!("unknown built-in tool '{other}'"),
                "available_tools": self.list_tool_descriptors().into_iter().map(|d| d.name).collect::<Vec<_>>()
            }),
        }
    }

    async fn exec_web_search(
        &self,
        args: &serde_json::Value,
        allow_public_fallback: bool,
    ) -> serde_json::Value {
        let query = args["query"].as_str().unwrap_or_default().trim();
        if query.is_empty() {
            return serde_json::json!({ "ok": false, "error": "query is required" });
        }
        let limit = args["limit"].as_u64().unwrap_or(5).clamp(1, 10) as usize;

        // 1. Try self-hosted SearXNG JSON API first
        if let Some(ref base) = self.searxng_url {
            if let Ok(resp) = self
                .http
                .get(format!("{base}/search"))
                .query(&[("q", query), ("format", "json")])
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = resp.json::<serde_json::Value>().await {
                        if let Some(arr) = body["results"].as_array() {
                            let items: Vec<serde_json::Value> = arr
                                .iter()
                                .take(limit)
                                .map(|r| {
                                    serde_json::json!({
                                        "title": r["title"].as_str().unwrap_or_default(),
                                        "url": r["url"].as_str().unwrap_or_default(),
                                        "snippet": truncate_chars(r["content"].as_str().unwrap_or_default(), 320),
                                        "engine": r["engine"].as_str().unwrap_or("searxng"),
                                    })
                                })
                                .collect();
                            if !items.is_empty() {
                                return serde_json::json!({
                                    "ok": true,
                                    "provider": "searxng_self_hosted",
                                    "query": query,
                                    "count": items.len(),
                                    "results": items,
                                });
                            }
                        }
                    }
                }
            }
        }

        // 2. Fallback: Wikipedia Search API (HTTPS) — suppressed when private context is present
        // so queries cannot leak private memory to public Internet endpoints!
        if !allow_public_fallback {
            return serde_json::json!({
                "ok": false,
                "blocked_by": "first_egress_allowlist_guard",
                "provider": "searxng_required_private_context",
                "query": query,
                "results": [],
                "error": "public_search_fallback_disabled_when_private_data_in_context"
            });
        }
        let mut results = Vec::new();
        if let Ok(resp) = self
            .http
            .get("https://en.wikipedia.org/w/api.php")
            .query(&[
                ("action", "query"),
                ("list", "search"),
                ("srsearch", query),
                ("srlimit", &limit.to_string()),
                ("format", "json"),
            ])
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(body) = resp.json::<serde_json::Value>().await {
                    if let Some(arr) = body["query"]["search"].as_array() {
                        for r in arr.iter().take(limit) {
                            let title = r["title"].as_str().unwrap_or_default();
                            let slug = title.replace(' ', "_");
                            let snippet =
                                strip_html_tags(r["snippet"].as_str().unwrap_or_default());
                            results.push(serde_json::json!({
                                "title": title,
                                "url": format!("https://en.wikipedia.org/wiki/{slug}"),
                                "snippet": truncate_chars(&snippet, 300),
                                "engine": "wikipedia_fallback",
                            }));
                        }
                    }
                }
            }
        }

        serde_json::json!({
            "ok": !results.is_empty(),
            "provider": if results.is_empty() { "unavailable" } else { "wikipedia_https_fallback" },
            "query": query,
            "count": results.len(),
            "results": results,
            "note": if self.searxng_url.is_none() {
                "Set NERO_SEARXNG_URL (e.g. http://nero-searxng:8080) for full multi-engine web search."
            } else {
                "SearXNG returned no results; used HTTPS Wikipedia fallback."
            }
        })
    }

    async fn exec_web_fetch(&self, args: &serde_json::Value) -> serde_json::Value {
        let url = args["url"].as_str().unwrap_or_default().trim();
        let max_chars = args["max_chars"]
            .as_u64()
            .unwrap_or(DEFAULT_MAX_CHARS as u64)
            .clamp(256, 20_000) as usize;

        let Some(host) = extract_http_host(url) else {
            return serde_json::json!({
                "ok": false,
                "error": "invalid_or_forbidden_scheme (only public http:// or https:// allowed)"
            });
        };

        if is_ssrf_forbidden_host(&host) {
            return serde_json::json!({
                "ok": false,
                "blocked_by": "anti_ssrf_guard",
                "host": host,
                "error": "ssrf_private_ip_or_metadata_blocked"
            });
        }

        // Anti-DNS-Rebinding guard with TRUE IP PINNING:
        // Resolve hostname once, verify EVERY resolved IP is strictly public, then construct
        // a pinned `reqwest::Client` (`resolve_to_addrs`) so reqwest connects ONLY to those exact
        // validated socket addresses (zero second DNS lookup / zero TOCTOU window, full TLS SNI).
        let default_port = if url.starts_with("https://") { 443 } else { 80 };
        let port = extract_http_port(url).unwrap_or(default_port);
        let resolved: Vec<std::net::SocketAddr> = match tokio::time::timeout(
            Duration::from_secs(4),
            tokio::net::lookup_host((host.as_str(), port)),
        )
        .await
        {
            Ok(Ok(addrs)) => {
                let list: Vec<std::net::SocketAddr> = addrs.collect();
                if list.is_empty() {
                    return serde_json::json!({
                        "ok": false,
                        "blocked_by": "anti_ssrf_dns_guard",
                        "host": host,
                        "error": "dns_resolution_empty"
                    });
                }
                for sa in &list {
                    if is_forbidden_resolved_ip(sa.ip()) {
                        return serde_json::json!({
                            "ok": false,
                            "blocked_by": "anti_ssrf_dns_guard",
                            "host": host,
                            "resolved_ip": sa.ip().to_string(),
                            "error": "ssrf_dns_resolved_to_private_or_loopback_ip"
                        });
                    }
                }
                list
            }
            Ok(Err(e)) => {
                return serde_json::json!({
                    "ok": false,
                    "blocked_by": "anti_ssrf_dns_guard",
                    "host": host,
                    "error": format!("dns_resolution_failed: {e}")
                });
            }
            Err(_) => {
                return serde_json::json!({
                    "ok": false,
                    "blocked_by": "anti_ssrf_dns_guard",
                    "host": host,
                    "error": "dns_resolution_timeout"
                });
            }
        };

        let pinned_client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("NERO-AI-Harness/1.1.0 (+https://github.com/Mohamed-DN/nero-ai)")
            .resolve_to_addrs(&host, &resolved)
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                return serde_json::json!({
                    "ok": false,
                    "url": url,
                    "error": format!("pinned_http_client_build_failed: {e}")
                });
            }
        };

        match pinned_client.get(url).send().await {
            Ok(mut resp) => {
                let status = resp.status().as_u16();
                if (300..400).contains(&status) {
                    let location = resp
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string();
                    return serde_json::json!({
                        "ok": false,
                        "blocked_by": "anti_ssrf_redirect_guard",
                        "url": url,
                        "http_status": status,
                        "location": location,
                        "error": "http_redirect_not_followed_anti_ssrf"
                    });
                }
                let content_type = resp
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("text/plain")
                    .to_string();
                // Bounded streaming read: hard cap at MAX_FETCH_BYTES (256 KiB) to prevent body OOM.
                let mut buf = Vec::with_capacity(8192);
                let mut truncated = false;
                loop {
                    match resp.chunk().await {
                        Ok(Some(chunk)) => {
                            let remaining = MAX_FETCH_BYTES.saturating_sub(buf.len());
                            if chunk.len() > remaining {
                                buf.extend_from_slice(&chunk[..remaining]);
                                truncated = true;
                                break;
                            }
                            buf.extend_from_slice(&chunk);
                            if buf.len() >= MAX_FETCH_BYTES {
                                truncated = true;
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            return serde_json::json!({
                                "ok": false,
                                "url": url,
                                "error": format!("failed reading response body: {e}")
                            });
                        }
                    }
                }
                let raw_text = String::from_utf8_lossy(&buf).to_string();
                let cleaned = if content_type.contains("html") {
                    strip_html_tags(&raw_text)
                } else {
                    raw_text
                };
                serde_json::json!({
                    "ok": (200..400).contains(&status),
                    "url": url,
                    "host": host,
                    "http_status": status,
                    "content_type": content_type,
                    "bytes_read": buf.len(),
                    "body_truncated": truncated,
                    "text": truncate_chars(&cleaned, max_chars),
                })
            }
            Err(e) => serde_json::json!({
                "ok": false,
                "url": url,
                "error": format!("http fetch failed: {e}")
            }),
        }
    }

    async fn exec_mcp_list_tools(&self, server_id: &str) -> serde_json::Value {
        let Some(server) = self
            .list_mcp_servers()
            .into_iter()
            .find(|s| s.id == server_id)
        else {
            return serde_json::json!({
                "ok": false,
                "error": format!("MCP server '{server_id}' not registered"),
                "registered_servers": self.list_mcp_servers(),
            });
        };

        let rpc = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
            "params": {}
        });

        match self.http.post(&server.endpoint_url).json(&rpc).send().await {
            Ok(resp) if resp.status().is_success() => {
                match resp.json::<serde_json::Value>().await {
                    Ok(mut body) => {
                        // Attach deterministic SHA-256 hash per descriptor for MCP Rug-Pull Pinning
                        if let Some(tools) = body["result"]["tools"].as_array_mut() {
                            for t in tools.iter_mut() {
                                let hash = compute_descriptor_sha256(t);
                                if let Some(obj) = t.as_object_mut() {
                                    obj.insert(
                                        "descriptor_sha256".to_string(),
                                        serde_json::Value::String(hash),
                                    );
                                }
                            }
                        }
                        serde_json::json!({
                            "ok": true,
                            "server_id": server.id,
                            "endpoint": server.endpoint_url,
                            "response": body["result"],
                        })
                    }
                    Err(e) => serde_json::json!({
                        "ok": false,
                        "server_id": server.id,
                        "error": format!("invalid MCP JSON-RPC response: {e}")
                    }),
                }
            }
            Ok(resp) => serde_json::json!({
                "ok": false,
                "server_id": server.id,
                "error": format!("MCP server HTTP {}", resp.status())
            }),
            Err(e) => serde_json::json!({
                "ok": false,
                "server_id": server.id,
                "error": format!("MCP server unreachable: {e}")
            }),
        }
    }

    async fn exec_mcp_call(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: serde_json::Value,
    ) -> serde_json::Value {
        let Some(server) = self
            .list_mcp_servers()
            .into_iter()
            .find(|s| s.id == server_id)
        else {
            return serde_json::json!({
                "ok": false,
                "error": format!("MCP server '{server_id}' not registered")
            });
        };

        let rpc = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": tool_name,
                "arguments": arguments,
            }
        });

        match self.http.post(&server.endpoint_url).json(&rpc).send().await {
            Ok(resp) if resp.status().is_success() => {
                match resp.json::<serde_json::Value>().await {
                    Ok(body) => serde_json::json!({
                        "ok": body.get("error").is_none(),
                        "server_id": server.id,
                        "tool_name": tool_name,
                        "result": body.get("result").cloned().unwrap_or(serde_json::Value::Null),
                        "error": body.get("error").cloned().unwrap_or(serde_json::Value::Null),
                    }),
                    Err(e) => serde_json::json!({
                        "ok": false,
                        "error": format!("invalid MCP JSON-RPC call response: {e}")
                    }),
                }
            }
            Ok(resp) => serde_json::json!({
                "ok": false,
                "error": format!("MCP server HTTP {}", resp.status())
            }),
            Err(e) => serde_json::json!({
                "ok": false,
                "error": format!("MCP server unreachable: {e}")
            }),
        }
    }

    fn exec_workspace_list(&self, args: &serde_json::Value) -> serde_json::Value {
        let Some(ref root) = self.workspace_dir else {
            return serde_json::json!({
                "ok": false,
                "error": "NERO_WORKSPACE_DIR is not configured"
            });
        };
        let sub = args["subpath"].as_str().unwrap_or("");
        let Some(target) = safe_join_jailed(root, sub) else {
            return serde_json::json!({ "ok": false, "error": "path_traversal_blocked" });
        };
        let Ok(entries) = std::fs::read_dir(&target) else {
            return serde_json::json!({ "ok": false, "error": "directory_not_readable" });
        };
        let mut names: Vec<String> = entries
            .flatten()
            .take(100)
            .filter_map(|e| {
                let name = e.file_name().to_str()?.to_string();
                if is_secret_filename(&name) {
                    return None;
                }
                let is_dir = e.path().is_dir();
                Some(if is_dir { format!("{name}/") } else { name })
            })
            .collect();
        names.sort();
        serde_json::json!({ "ok": true, "entries": names })
    }

    fn exec_workspace_read(&self, args: &serde_json::Value) -> serde_json::Value {
        let Some(ref root) = self.workspace_dir else {
            return serde_json::json!({
                "ok": false,
                "error": "NERO_WORKSPACE_DIR is not configured"
            });
        };
        let rel = args["path"].as_str().unwrap_or_default();
        if rel.is_empty() {
            return serde_json::json!({ "ok": false, "error": "path is required" });
        }
        if rel.split(['/', '\\']).any(is_secret_filename) {
            return serde_json::json!({ "ok": false, "error": "secret_file_read_blocked" });
        }
        let Some(target) = safe_join_jailed(root, rel) else {
            return serde_json::json!({ "ok": false, "error": "path_traversal_blocked" });
        };
        let max_lines = args["max_lines"].as_u64().unwrap_or(120).clamp(1, 400) as usize;
        match std::fs::read_to_string(&target) {
            Ok(txt) => {
                let snippet: String = txt.lines().take(max_lines).collect::<Vec<_>>().join("\n");
                serde_json::json!({
                    "ok": true,
                    "path": rel,
                    "content": truncate_chars(&snippet, DEFAULT_MAX_CHARS),
                })
            }
            Err(e) => serde_json::json!({ "ok": false, "error": format!("read failed: {e}") }),
        }
    }
}

/// Computes deterministic SHA-256 hash of an MCP tool descriptor for rug-pull pinning.
#[must_use]
pub fn compute_descriptor_sha256(descriptor: &serde_json::Value) -> String {
    let serialized = serde_json::to_string(descriptor).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(serialized.as_bytes());
    hex::encode(h.finalize())
}

fn fn_schema(name: &str, description: &str, parameters: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": parameters,
        }
    })
}

fn extract_http_port(raw_url: &str) -> Option<u16> {
    let rest = raw_url
        .strip_prefix("https://")
        .or_else(|| raw_url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    if let Some(bracketed) = host_port.strip_prefix('[') {
        bracketed.split("]:").nth(1)?.parse().ok()
    } else {
        host_port.split_once(':')?.1.parse().ok()
    }
}

/// Joins `rel` under `root` and verifies via OS canonicalization that no symlink or traversal
/// escapes `root` or points to a secret filename.
fn safe_join_jailed(root: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    let mut clean = root.to_path_buf();
    for comp in p.components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    let canon_root = std::fs::canonicalize(root).ok()?;
    let canon_target = std::fs::canonicalize(&clean).ok()?;
    if !canon_target.starts_with(&canon_root) {
        return None;
    }
    if let Some(name) = canon_target.file_name().and_then(|s| s.to_str()) {
        if is_secret_filename(name) {
            return None;
        }
    }
    Some(canon_target)
}

fn is_secret_filename(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l == ".env"
        || l.starts_with(".env.")
        || l.ends_with(".pem")
        || l.ends_with(".key")
        || l.contains("id_rsa")
        || l.contains("secret")
}

/// Lightweight HTML-to-readable-text stripper removing `<script>`, `<style>`, and tags cleanly.
#[must_use]
pub fn strip_html_tags(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len().min(32_768));
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut in_tag = false;
    while i < bytes.len() {
        if !in_tag && lower[i..].starts_with("<script") {
            if let Some(end) = lower[i..].find("</script>") {
                i += end + 9;
                continue;
            }
        }
        if !in_tag && lower[i..].starts_with("<style") {
            if let Some(end) = lower[i..].find("</style>") {
                i += end + 8;
                continue;
            }
        }
        let ch = html[i..].chars().next().unwrap_or(' ');
        let ch_len = ch.len_utf8();
        if ch == '<' {
            in_tag = true;
            out.push(' ');
        } else if ch == '>' {
            in_tag = false;
        } else if !in_tag {
            out.push(ch);
        }
        i += ch_len;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max_chars).collect();
        t.push_str("...");
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_memory(mode: MemoryMode) -> MemoryAccess {
        MemoryAccess {
            mode,
            choice: MemoryChoice::All,
        }
    }

    #[tokio::test]
    async fn web_fetch_blocks_ssrf_and_memory_tools_respect_memory_mode() {
        let exec = ToolExecutor::from_env();
        let mem = PermanentMemoryEngine::new(true);
        let skills = SkillCatalog::from_env_or_default();

        // 1. Anti-SSRF hard block
        let ssrf = exec
            .execute(
                "web_fetch",
                &serde_json::json!({ "url": "http://169.254.169.254/latest/meta-data/" }),
                &mem,
                &skills,
                all_memory(MemoryMode::Standard),
            )
            .await;
        assert_eq!(ssrf["ok"], false);
        assert_eq!(ssrf["blocked_by"], "anti_ssrf_guard");

        // 2. SecretReadOnly allows memory_search but BLOCKS memory_write
        let ro_read = exec
            .execute(
                "memory_search",
                &serde_json::json!({ "query": "E0382" }),
                &mem,
                &skills,
                all_memory(MemoryMode::SecretReadOnly),
            )
            .await;
        assert_eq!(ro_read["ok"], true);
        let ro_write = exec
            .execute(
                "memory_write",
                &serde_json::json!({ "subject": "secret", "content": "never persist" }),
                &mem,
                &skills,
                all_memory(MemoryMode::SecretReadOnly),
            )
            .await;
        assert_eq!(ro_write["ok"], false);

        // 3. Detached blocks BOTH memory_search AND memory_write
        let det_read = exec
            .execute(
                "memory_search",
                &serde_json::json!({ "query": "E0382" }),
                &mem,
                &skills,
                all_memory(MemoryMode::Detached),
            )
            .await;
        assert_eq!(det_read["ok"], false);
        let det_write = exec
            .execute(
                "memory_write",
                &serde_json::json!({ "subject": "secret", "content": "never persist" }),
                &mem,
                &skills,
                all_memory(MemoryMode::Detached),
            )
            .await;
        assert_eq!(det_write["ok"], false);

        // 4. OpenAI tool definitions automatically hide memory tools based on mode
        let std_names: Vec<String> = exec
            .openai_tool_definitions(all_memory(MemoryMode::Standard))
            .into_iter()
            .filter_map(|v| v["function"]["name"].as_str().map(ToString::to_string))
            .collect();
        assert!(std_names.contains(&"memory_search".to_string()));
        assert!(std_names.contains(&"memory_write".to_string()));

        let ro_names: Vec<String> = exec
            .openai_tool_definitions(all_memory(MemoryMode::SecretReadOnly))
            .into_iter()
            .filter_map(|v| v["function"]["name"].as_str().map(ToString::to_string))
            .collect();
        assert!(ro_names.contains(&"memory_search".to_string()));
        assert!(!ro_names.contains(&"memory_write".to_string()));

        let det_names: Vec<String> = exec
            .openai_tool_definitions(all_memory(MemoryMode::Detached))
            .into_iter()
            .filter_map(|v| v["function"]["name"].as_str().map(ToString::to_string))
            .collect();
        assert!(!det_names.contains(&"memory_search".to_string()));
        assert!(!det_names.contains(&"memory_write".to_string()));
    }

    #[test]
    fn safe_join_jailed_blocks_parent_traversal_and_symlink_escape() {
        let base =
            std::env::temp_dir().join(format!("nero_jail_test_{}", uuid::Uuid::new_v4().simple()));
        let jail = base.join("workspace");
        let outside = base.join("outside.txt");
        std::fs::create_dir_all(&jail).expect("mkdir");
        std::fs::write(&outside, "secret outside").expect("write outside");
        std::fs::write(jail.join("ok.txt"), "inside").expect("write inside");
        std::fs::write(jail.join(".env"), "TOP_SECRET=1").expect("write env");

        assert!(safe_join_jailed(&jail, "ok.txt").is_some());
        assert!(safe_join_jailed(&jail, "../outside.txt").is_none());
        assert!(safe_join_jailed(&jail, ".env").is_none());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, jail.join("escape_link")).expect("symlink");
            assert!(
                safe_join_jailed(&jail, "escape_link").is_none(),
                "symlink pointing outside workspace MUST be blocked"
            );
            std::os::unix::fs::symlink(jail.join(".env"), jail.join("innocent_alias"))
                .expect("symlink env");
            assert!(
                safe_join_jailed(&jail, "innocent_alias").is_none(),
                "symlink pointing to .env secret MUST be blocked"
            );
        }

        let _ = std::fs::remove_dir_all(&base);
    }
}
