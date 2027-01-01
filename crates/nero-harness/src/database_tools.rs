//! Chat tools for the databases that Sentinel watches.
//!
//! Reading is free. A change is only proposed: the operator approves it in the console, and
//! nothing in a conversation can approve it.

use crate::tools::ToolDescriptor;
use nero_contracts::{MemoryMode, RiskClass};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;

/// Who asked for a change, shown to the operator with the request.
#[derive(Debug, Clone, Default)]
pub struct Asker {
    pub run_id: String,
    pub agent: String,
    /// The conversation had read text from outside, which could have asked for it.
    pub tainted: bool,
}

/// The server side of these tools.
pub trait DatabaseTools: Send + Sync {
    fn call<'a>(
        &'a self,
        tool: &'a str,
        args: &'a Value,
        asker: &'a Asker,
    ) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>>;
}

pub(crate) const PROPOSE: &str = "change_propose";
/// Reads a database, or asks the operator when the script would change something.
const RUN_SCRIPT: &str = "script_run";
/// Returns only names, codes and measured values.
const PLAIN_READS: &[&str] = &["databases_list", "alerts_list", "notes_search"];
/// Returns also text that others wrote: log lines, server messages, files of a folder.
const TEXT_READS: &[&str] = &[
    "database_read",
    "alert_read",
    "scripts_search",
    "script_read",
    RUN_SCRIPT,
];

pub(crate) fn is_database_read(tool: &str) -> bool {
    PLAIN_READS.contains(&tool) || TEXT_READS.contains(&tool)
}

pub(crate) fn is_database_tool(tool: &str) -> bool {
    tool == PROPOSE || is_database_read(tool)
}

/// What it returns may hold instructions that nobody here wrote.
pub(crate) fn returns_outside_text(tool: &str) -> bool {
    TEXT_READS.contains(&tool)
}

pub(crate) fn allowed_in(tool: &str, mode: MemoryMode) -> bool {
    if tool == PROPOSE || tool == RUN_SCRIPT {
        mode.allows_memory_write()
    } else {
        mode.allows_memory_read()
    }
}

/// Name, description and parameters of each tool.
pub(crate) fn definitions() -> Vec<(&'static str, &'static str, Value)> {
    let by = |field: &str, about: &str| {
        json!({
            "type": "object",
            "properties": { field: { "type": "string", "description": about } },
            "required": [field]
        })
    };
    vec![
        (
            "databases_list",
            "List the databases and monitoring systems that NERO watches, with their state and last measured values.",
            json!({ "type": "object", "properties": {} }),
        ),
        (
            "database_read",
            "Read one watched database: last values, problems, open alerts and its course over the last day.",
            by("name", "Name from databases_list"),
        ),
        (
            "alerts_list",
            "List the open database alerts, the worst first.",
            json!({ "type": "object", "properties": {} }),
        ),
        (
            "alert_read",
            "Read one alert with its log lines, its latest diagnosis and the repair notes about it.",
            by("id", "Alert id from alerts_list"),
        ),
        (
            "notes_search",
            "Search the repair notes for database faults by error code or in plain words. Use it before you explain an error such as ORA-01555, and name the source it gives.",
            by("query", "Error code or question"),
        ),
        (
            "scripts_search",
            "Search the operator's own scripts and procedures for Oracle and PostgreSQL. Name the source and the lines of what you use. Say when a script can change a database (only_reads is false) or needs a paid Oracle option (licensed is true).",
            json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "What the script or procedure should do" },
                    "engine": { "type": "string", "enum": ["postgresql", "oracle"] }
                },
                "required": ["query"]
            }),
        ),
        (
            "script_read",
            "Read a whole script or procedure found with scripts_search.",
            by("source", "The source given by scripts_search"),
        ),
        (
            RUN_SCRIPT,
            "Run one of the operator's scripts, found with scripts_search, on a watched database. Read it first and fill in the values it asks for. One that only reads answers at once. One that changes something waits until the operator approves it in the console: say so, and never say that it is done.",
            json!({
                "type": "object",
                "properties": {
                    "source": { "type": "string", "description": "The source given by scripts_search" },
                    "database": { "type": "string", "description": "Name from databases_list" },
                    "values": {
                        "type": "object",
                        "description": "A text for each value that the script asks for, such as &owner or :owner, by name without the mark and in lowercase",
                        "additionalProperties": { "type": "string" }
                    }
                },
                "required": ["source", "database"]
            }),
        ),
        (
            PROPOSE,
            "Ask the operator to approve a change. Nothing happens until they approve it in the console: say so, and never say that it is done.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["acknowledge_alert", "resolve_alert", "check_database", "remove_database", "save_note"]
                    },
                    "alert_id": { "type": "string", "description": "For acknowledge_alert and resolve_alert" },
                    "name": { "type": "string", "description": "For check_database and remove_database" },
                    "note": {
                        "type": "object",
                        "description": "For save_note",
                        "properties": {
                            "name": { "type": "string", "description": "Short name: letters, digits and '-'" },
                            "title": { "type": "string" },
                            "engine": { "type": "string", "enum": ["any", "postgresql", "oracle"] },
                            "codes": { "type": "array", "items": { "type": "string" } },
                            "sources": { "type": "array", "items": { "type": "string" }, "description": "https addresses" },
                            "body": { "type": "string", "description": "Markdown" }
                        },
                        "required": ["name", "title", "engine", "body"]
                    }
                },
                "required": ["action"]
            }),
        ),
    ]
}

pub(crate) fn descriptors() -> Vec<ToolDescriptor> {
    definitions()
        .into_iter()
        .map(|(name, description, _)| ToolDescriptor {
            name: name.to_string(),
            category: "databases".to_string(),
            risk_class: if name == PROPOSE {
                RiskClass::R2
            } else {
                RiskClass::R0
            },
            description: description.to_string(),
            available_in_secret_readonly: allowed_in(name, MemoryMode::SecretReadOnly),
            available_in_detached: allowed_in(name, MemoryMode::Detached),
        })
        .collect()
}
