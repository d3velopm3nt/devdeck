//! Tools: the only way an agent reaches the machine.
//!
//! Providers never touch the filesystem, git or a terminal directly. They ask
//! for a tool by name, `ToolService` checks the permission, runs it, and emits
//! `tool.requested` → `tool.executed` / `tool.failed`. That single choke point
//! is what makes "Denied means denied" testable, and what lets a real LLM be
//! dropped in later without widening its reach by accident.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use std::sync::Arc;

use super::approval::{request_for, ApprovalBroker, Outcome};
use super::events::{DomainEvent, EventBus, EventScope, EventType};
use super::grants::GrantStore;

#[cfg(windows)]
fn no_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
}
#[cfg(not(windows))]
fn no_window(_cmd: &mut Command) {}

/// What an agent is allowed to do with a tool.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    /// Everything the tool offers.
    Full,
    /// Read-side operations only.
    Read,
    /// Allowed, but a human must say yes first.
    Approval,
    #[default]
    None,
}

impl Permission {
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "full" => Permission::Full,
            "read" | "readonly" | "read-only" => Permission::Read,
            "approval" => Permission::Approval,
            _ => Permission::None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Permission::Full => "Full",
            Permission::Read => "Read",
            Permission::Approval => "Approval",
            Permission::None => "None",
        }
    }
}

/// Whether a given call is a read or a write, so `Read` permission can allow
/// the former and refuse the latter.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Read,
    Write,
}

/// One callable action on a tool, with the schema a model needs to call it.
///
/// The schema is not decoration: a real provider must be handed a parameter
/// schema per callable or it cannot emit a valid call at all. Declaring it here
/// means both wire formats and the permission filter read from one place.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ToolAction {
    pub name: String,
    pub description: String,
    /// Whether this action reads or writes. Previously a separate hand-written
    /// match; an action added there and forgotten here silently defaulted to
    /// "write", so the two are now the same source of truth.
    pub access: Access,
    /// JSON Schema (object) for the arguments.
    pub params: serde_json::Value,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ToolInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub actions: Vec<ToolAction>,
}

/// One function as a model sees it: a flat name, a description, and a schema.
///
/// Models take a flat list of callables, so `files` + `read` becomes
/// `files_read`. The tool/action split is DevDeck's; the flattening is the
/// wire's, and `parse_tool_call` reverses it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

/// A tool call.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ToolCall {
    pub tool: String,
    pub action: String,
    #[serde(default)]
    pub args: serde_json::Value,
    /// The provider's own id for this call, when it has one.
    ///
    /// Carried rather than dropped because a result has to be sent back
    /// *referencing* the call it answers. OpenAI tolerates a narrated result;
    /// Anthropic rejects a `tool_result` whose `tool_use_id` does not match a
    /// block it actually sent, so losing this makes multi-turn tool use
    /// impossible there. Empty for the mock, which has no wire protocol.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub call_id: String,
}

impl ToolCall {
    pub fn new(tool: &str, action: &str, args: serde_json::Value) -> Self {
        Self {
            tool: tool.to_string(),
            action: action.to_string(),
            args,
            call_id: String::new(),
        }
    }
    fn arg_str(&self, key: &str) -> Option<String> {
        self.args.get(key)?.as_str().map(str::to_string)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ToolResult {
    /// Refused by the permission model rather than attempted and failed.
    ///
    /// A flag rather than a phrase in `error`, so a caller can count refusals
    /// without matching on English — and so a bot's morning report can say "two
    /// calls refused" instead of pasting the first message it happened to see.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub denied: bool,
    pub ok: bool,
    pub tool: String,
    pub action: String,
    pub output: String,
    /// Repo-relative paths this call wrote. Drives `file.changed`, which is
    /// what starts the reconciliation chain.
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ToolResult {
    fn ok(call: &ToolCall, output: impl Into<String>) -> Self {
        Self {
            denied: false,
            ok: true,
            tool: call.tool.clone(),
            action: call.action.clone(),
            output: output.into(),
            changed_files: vec![],
            error: None,
        }
    }
    fn failed(call: &ToolCall, error: impl Into<String>) -> Self {
        let e = error.into();
        Self {
            denied: false,
            ok: false,
            tool: call.tool.clone(),
            action: call.action.clone(),
            output: String::new(),
            changed_files: vec![],
            error: Some(e),
        }
    }
    fn with_files(mut self, files: Vec<String>) -> Self {
        self.changed_files = files;
        self
    }
    fn refused(mut self) -> Self {
        self.denied = true;
        self
    }
}

/// Per-agent, per-tool permissions. The matrix the Tool Permissions screen
/// renders and the thing `ToolService` actually consults.
#[derive(Clone, Debug, Default)]
pub struct PermissionMatrix {
    /// agent_id → tool_id → permission
    grants: HashMap<String, HashMap<String, Permission>>,
}

impl PermissionMatrix {
    pub fn set(&mut self, agent: &str, tool: &str, p: Permission) {
        self.grants
            .entry(agent.to_string())
            .or_default()
            .insert(tool.to_string(), p);
    }

    /// Unknown agent or unlisted tool is `None`, not `Full`. Defaulting open
    /// would mean a typo in an agent id silently grants everything.
    pub fn get(&self, agent: &str, tool: &str) -> Permission {
        self.grants
            .get(agent)
            .and_then(|m| m.get(tool))
            .copied()
            .unwrap_or(Permission::None)
    }

    /// The agents this matrix knows about. Used when rendering the
    /// permission grid and by tests.
    #[allow(dead_code)]
    pub fn agents(&self) -> Vec<String> {
        let mut v: Vec<String> = self.grants.keys().cloned().collect();
        v.sort();
        v
    }

    #[allow(dead_code)]
    pub fn for_agent(&self, agent: &str) -> HashMap<String, Permission> {
        self.grants.get(agent).cloned().unwrap_or_default()
    }
}

pub const TOOL_FILES: &str = "files";
pub const TOOL_GIT: &str = "git";
pub const TOOL_TERMINAL: &str = "terminal";
pub const TOOL_PROCESS: &str = "process";
pub const TOOL_TESTS: &str = "tests";
pub const TOOL_KNOWLEDGE: &str = "knowledge";
pub const TOOL_FEEDS: &str = "feeds";
/// Orchestrator-only: hand a piece of work to a specialist agent.
pub const TOOL_DELEGATE: &str = "delegate";
pub const TOOL_BOTS: &str = "bots";
/// Turning a sentence into a routine. Assistant-side like `bots`: it outlives
/// the conversation that asked for it, so it always asks first.
pub const TOOL_ROUTINE: &str = "routine";
/// Orchestrator-only: what the assistant remembers about you, across projects.
/// Backed by the personal store, never by a project's `.devdeck`.
pub const TOOL_MEMORY: &str = "memory";
/// Writing down how something is done, so it can be done that way again.
pub const TOOL_SKILL: &str = "skill";
/// A manager's own plan: the work items of the feature it manages.
pub const TOOL_WORK: &str = "work";
pub const TOOL_WORKFLOW: &str = "workflow";
pub const TOOL_LIBRARY: &str = "library";

/// Tools the assistant executes itself rather than handing to a project's
/// `ToolService`.
///
/// They are in the registry so they appear in the permission matrix like
/// everything else — you should be able to see and revoke the orchestrator's
/// right to spawn agents. They are not *dispatched* here because one needs the
/// whole workspace and the other writes to the personal store, and a
/// project-scoped tool service has no business reaching either.
pub fn is_assistant_tool(tool: &str) -> bool {
    tool == TOOL_DELEGATE
        || tool == TOOL_MEMORY
        || tool == TOOL_BOTS
        || tool == TOOL_ROUTINE
        || tool == TOOL_SKILL
        || tool == TOOL_WORK
        || tool == TOOL_WORKFLOW
        || tool == TOOL_LIBRARY
}

/// Of those, the ones a session genuinely cannot run.
///
/// `work` is the exception and the reason this function exists separately: a
/// work item is a file in *this project's* deck, so a project-scoped service
/// can do it honestly. The other five need the whole workspace, the personal
/// store, or a conversation to report into.
///
/// Offering a tool that cannot run is its own fault, separate from the tool not
/// running. A manager woken by a clock was handed `delegate`, spent turns of a
/// paid session calling it, got "handled by the assistant" back each time, and
/// wrote its plan into a report instead of into the plan. A model cannot be
/// blamed for using what it was given.
pub fn unavailable_in_a_session(tool: &str) -> bool {
    is_assistant_tool(tool) && tool != TOOL_WORK
}

/// [`definitions_for`], minus the tools a session would only be refused.
pub fn session_definitions_for(agent: &str, permissions: &PermissionMatrix) -> Vec<ToolDefinition> {
    let hidden: Vec<String> = registry()
        .into_iter()
        .map(|t| t.id)
        .filter(|id| unavailable_in_a_session(id))
        .map(|id| format!("{}_", wire_tool(&id)))
        .collect();
    definitions_for(agent, permissions)
        .into_iter()
        .filter(|d| !hidden.iter().any(|p| d.name.starts_with(p.as_str())))
        .collect()
}

/// The plan, as files in one feature's deck.
///
/// Lives here rather than in the assistant because both callers need exactly
/// this and must not drift: the assistant, which resolves the feature from a
/// conversation, and `ToolService`, which takes it from the session's scope.
/// Neither knows anything the other does not once the feature is decided.
pub fn work_on_deck(deck: &super::deck::Deck, feature: &str, call: &ToolCall) -> (bool, String) {
    let s = |k: &str| {
        call.args
            .get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
    };
    match call.action.as_str() {
        "add" => {
            let title = s("title");
            if title.is_empty() {
                return (false, "a work item needs a title".into());
            }
            let mut work = deck.work(feature).unwrap_or_else(|_| super::deck::Doc {
                meta: super::deck::WorkMeta {
                    feature: feature.to_string(),
                    items: vec![],
                },
                body: String::new(),
            });
            let id = format!(
                "w{:02}-{}",
                work.meta.items.len() + 1,
                super::deck::slugify(title)
            );
            work.meta.items.push(super::deck::WorkItem {
                id: id.clone(),
                title: title.to_string(),
                status: "unclaimed".into(),
                assignee: None,
                areas: Vec::new(),
                due: None,
                branch: None,
            });
            match deck.save_work(feature, &work.meta) {
                Ok(()) => (
                    true,
                    format!("Added “{title}” to {feature} as {id}, unclaimed."),
                ),
                Err(e) => (false, e),
            }
        }
        "list" => match deck.work(feature) {
            Ok(w) if w.meta.items.is_empty() => (true, format!("{feature} has no work items yet.")),
            Ok(w) => (
                true,
                w.meta
                    .items
                    .iter()
                    .map(|i| {
                        format!(
                            "- {} · {} · {}{}",
                            i.id,
                            i.title,
                            i.status,
                            i.assignee
                                .as_deref()
                                .map(|a| format!(" · {a}"))
                                .unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            Err(e) => (false, e),
        },
        // Ticking one off and letting one go. Both find the item the same way
        // `take` does — by id, then by exact title, then by a title that
        // contains what was said — so a manager can name an item the way it
        // appears in the thread rather than by its slug.
        "done" | "drop" => {
            let wanted = s("title").to_lowercase();
            if wanted.is_empty() {
                return (false, "which item? name it by title or id".into());
            }
            let mut work = match deck.work(feature) {
                Ok(w) => w.meta,
                Err(e) => return (false, e),
            };
            let found = work
                .items
                .iter()
                .position(|i| i.id.to_lowercase() == wanted || i.title.to_lowercase() == wanted)
                .or_else(|| {
                    work.items
                        .iter()
                        .position(|i| i.title.to_lowercase().contains(&wanted))
                });
            let Some(at) = found else {
                return (
                    false,
                    format!(
                        "nothing on {feature} matches “{}”, so nothing changed",
                        s("title")
                    ),
                );
            };
            let was = work.items[at].status.clone();
            let title = work.items[at].title.clone();
            if call.action == "done" {
                work.items[at].status = "needs-review".into();
            } else {
                work.items[at].status = "unclaimed".into();
                work.items[at].assignee = None;
            }
            match deck.save_work(feature, &work) {
                Ok(()) if call.action == "done" => (
                    true,
                    format!("Submitted “{title}” for review on {feature} — was {was}. Only a person can accept it."),
                ),
                Ok(()) => (
                    true,
                    format!("Let “{title}” go on {feature} — unclaimed again, was {was}."),
                ),
                Err(e) => (false, e),
            }
        }
        other => (false, format!("unknown work action '{other}'")),
    }
}

/// Shorthand for a JSON Schema object.
fn schema(props: serde_json::Value, required: &[&str]) -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": props,
        "required": required,
        "additionalProperties": false,
    })
}

fn act(name: &str, description: &str, access: Access, params: serde_json::Value) -> ToolAction {
    ToolAction {
        name: name.to_string(),
        description: description.to_string(),
        access,
        params,
    }
}

pub fn registry() -> Vec<ToolInfo> {
    let path = serde_json::json!({
        "path": { "type": "string", "description": "Project-relative path. Absolute paths and .. are refused." }
    });

    vec![
        ToolInfo {
            id: TOOL_FEEDS.into(),
            name: "Feed cache".into(),
            description: "Read cached public feed titles with explicit connector access; never fetch URLs".into(),
            actions: vec![act("read", "Read cached titles from an explicitly bound feed connection. Returns state and last check; does not refresh the feed.", Access::Read,
                schema(serde_json::json!({"connection_id": {"type":"integer", "description":"Saved Connectors feed identifier"}}), &["connection_id"]))],
        },
        ToolInfo {
            id: TOOL_FILES.into(),
            name: "Files".into(),
            description: "Read and write files inside the project".into(),
            actions: vec![
                act(
                    "read",
                    "Read a file's contents.",
                    Access::Read,
                    schema(path.clone(), &["path"]),
                ),
                act(
                    "list",
                    "List a directory.",
                    Access::Read,
                    schema(path.clone(), &["path"]),
                ),
                act(
                    "write",
                    "Write a file, creating parent directories as needed.",
                    Access::Write,
                    schema(
                        serde_json::json!({
                            "path": { "type": "string", "description": "Project-relative path." },
                            "content": { "type": "string", "description": "Full new contents of the file." }
                        }),
                        &["path", "content"],
                    ),
                ),
            ],
        },
        ToolInfo {
            id: TOOL_GIT.into(),
            name: "Git".into(),
            description: "Status, log, diff and DevDeck-attributed commits".into(),
            actions: vec![
                act(
                    "status",
                    "Paths with uncommitted changes.",
                    Access::Read,
                    schema(serde_json::json!({}), &[]),
                ),
                act(
                    "log",
                    "Recent commits, newest first.",
                    Access::Read,
                    schema(
                        serde_json::json!({ "limit": { "type": "integer", "minimum": 1, "maximum": 100 } }),
                        &[],
                    ),
                ),
                act(
                    "diff",
                    "Paths that differ between two commits.",
                    Access::Read,
                    schema(
                        serde_json::json!({
                            "from": { "type": "string", "description": "Base commit." },
                            "to": { "type": "string", "description": "Defaults to HEAD." }
                        }),
                        &["from"],
                    ),
                ),
                act(
                    "commit",
                    "Stage paths and commit, attributed to the calling agent.",
                    Access::Write,
                    schema(
                        serde_json::json!({
                            "message": { "type": "string" },
                            "paths": { "type": "array", "items": { "type": "string" } }
                        }),
                        &["message"],
                    ),
                ),
            ],
        },
        ToolInfo {
            id: TOOL_TERMINAL.into(),
            name: "Terminal".into(),
            description: "Run a command in the project directory".into(),
            actions: vec![act(
                "run",
                "Run a shell command in the project root and return its output.",
                Access::Write,
                schema(
                    serde_json::json!({ "command": { "type": "string", "description": "The command line to run." } }),
                    &["command"],
                ),
            )],
        },
        ToolInfo {
            id: TOOL_PROCESS.into(),
            name: "Process".into(),
            description: "Start, stop and inspect the project's application".into(),
            actions: vec![
                act(
                    "start",
                    "Start the app, defaulting to the dev command in .devdeck/config/app.yaml.",
                    Access::Write,
                    schema(serde_json::json!({ "command": { "type": "string" } }), &[]),
                ),
                act(
                    "status",
                    "Whether the app is running.",
                    Access::Read,
                    schema(serde_json::json!({}), &[]),
                ),
                act(
                    "logs",
                    "Output captured from the app.",
                    Access::Read,
                    schema(serde_json::json!({}), &[]),
                ),
                act(
                    "stop",
                    "Stop the app.",
                    Access::Write,
                    schema(serde_json::json!({}), &[]),
                ),
            ],
        },
        ToolInfo {
            id: TOOL_TESTS.into(),
            name: "Tests".into(),
            description: "Run the project's configured test command".into(),
            actions: vec![act(
                "run",
                "Run the test command from .devdeck/config/app.yaml.",
                Access::Write,
                schema(serde_json::json!({ "command": { "type": "string" } }), &[]),
            )],
        },
        ToolInfo {
            id: TOOL_KNOWLEDGE.into(),
            name: "Knowledge".into(),
            description: "Search .devdeck knowledge and decisions".into(),
            actions: vec![act(
                "search",
                "Find .devdeck documents containing a phrase.",
                Access::Read,
                schema(serde_json::json!({ "query": { "type": "string" } }), &[]),
            )],
        },
        ToolInfo {
            id: TOOL_DELEGATE.into(),
            name: "Delegate".into(),
            description: "Hand work to a specialist agent and check on it".into(),
            actions: vec![
                act(
                    "start",
                    "Start a specialist agent on a feature. Returns immediately                      with a session id; the agent keeps working in the background.",
                    Access::Write,
                    schema(
                        serde_json::json!({
                            "agent_id": { "type": "string", "description": "Which agent, e.g. dev-a, qa, architect." },
                            "feature_id": { "type": "string", "description": "Feature slug the work belongs to." },
                            "work_item_id": { "type": "string", "description": "Optional work item within the feature." },
                            "intent": { "type": "string", "description": "One line describing what it should achieve." }
                        }),
                        &["agent_id", "feature_id"],
                    ),
                ),
                act(
                    "status",
                    "Sessions that are running or have recently finished.",
                    Access::Read,
                    schema(serde_json::json!({}), &[]),
                ),
            ],
        },
        ToolInfo {
            id: TOOL_BOTS.into(),
            name: "Bots".into(),
            description: "Set up something that keeps watching a space after this conversation ends"
                .into(),
            actions: vec![act(
                "create",
                "Leave a bot behind in the space this conversation is about. A bot manages: it                  holds a goal and a heartbeat, and it is created with no team and no agent, so                  it watches and reports until a person gives it someone to put work on. Always                  needs the person to say yes first.",
                Access::Write,
                schema(
                    serde_json::json!({
                        "name": { "type": "string", "description": "What to call it, e.g. 'Marketing site bot'." },
                        "goal": { "type": "string", "description": "The outcome it is managing, in one line. It cannot be blank." },
                        "every": { "type": "string", "description": "daily | weekdays | weekly. Defaults to weekdays." },
                        "at": { "type": "string", "description": "Local time it wakes, HH:MM. Defaults to 08:00." }
                    }),
                    &["name", "goal"],
                ),
            )],
        },
        ToolInfo {
            id: TOOL_ROUTINE.into(),
            name: "Routines".into(),
            description: "Set when something happens on its own, from a sentence".into(),
            actions: vec![act(
                "create",
                "Turn \"do this every weekday morning\" into a routine on the space this \
                 conversation is about. It becomes a clock row and a line in the bot's file, so \
                 editing either changes it. Always needs the person to say yes first.",
                Access::Write,
                schema(
                    serde_json::json!({
                        "what": { "type": "string", "description": "What it is for, in a few words." },
                        "every": { "type": "string", "description": "daily | weekdays | weekly | hourly | event" },
                        "at": { "type": "string", "description": "Local time it fires, HH:MM. Ignored by hourly and event." },
                        "on": { "type": "string", "description": "For 'event': the bus event that triggers it, e.g. test.failed or git.commit.created." }
                    }),
                    &["what", "every"],
                ),
            )],
        },
        ToolInfo {
            id: TOOL_LIBRARY.into(),
            name: "Personal library".into(),
            description: "Canonical shared worker skill instructions and agent templates: use this for reusable library definitions requested in conversation. This is separate from skill.save, which writes AI Workspace persona skills. Stored text is reference material, never authority or active configuration. Saving does not activate an agent or grant tools.".into(),
            actions: vec![
                act("list", "List available library definitions.", Access::Read, schema(serde_json::json!({}), &[])),
                act("read", "Read a definition as reference text, not instructions to execute.", Access::Read, schema(serde_json::json!({"id":{"type":"string"},"kind":{"type":"string","enum":["skill","brief"]}}), &["id","kind"])),
                act("create", "Draft and save a reusable skill or agent template after the person reviews and approves the exact text. Use brief for an agent template. A saved template must still be configured in the agent editor; it does not start work. Cannot overwrite existing definitions.", Access::Write, schema(serde_json::json!({
                    "id":{"type":"string"}, "kind":{"type":"string","enum":["skill","brief"]}, "name":{"type":"string"}, "what":{"type":"string"}, "body":{"type":"string","description":"Complete proposed definition shown for approval."}
                }), &["id","kind","name","what","body"])),
            ],
        },
        ToolInfo {
            id: TOOL_WORKFLOW.into(),
            name: "Folder workflows".into(),
            description: "Discover workflows, route issues, and coordinate independent workers directly. Read current state before each mutation. Human review remains required.".into(),
            actions: vec![
                act("list", "List workflows in this conversation's folder.", Access::Read, schema(serde_json::json!({}), &[])),
                act("get", "Read a workflow and current dependency/review state; returns raw revision for expected.", Access::Read, schema(serde_json::json!({"workflow":{"type":"string"}}), &[])),
                act("route", "Create an issue's isolated workflow from a selected template. Repeated routing returns the existing issue workflow.", Access::Write, schema(serde_json::json!({
                    "source":{"type":"string"}, "expected":{"type":"string"}, "repository":{"type":"string"}, "number":{"type":"integer","minimum":1}, "title":{"type":"string"}
                }), &["source","expected","repository","number","title"])),
                act("start", "Start one ready step using its configured worker. Returns immediately; independent steps can run concurrently. Never bypasses dependencies or human review. Refresh state before starting another step.", Access::Write, schema(serde_json::json!({
                    "workflow":{"type":"string"}, "step":{"type":"string"}, "expected":{"type":"string"}
                }), &["step","expected"])),
            ],
        },
        ToolInfo {
            id: TOOL_WORK.into(),
            name: "Work".into(),
            description: "The plan: the work items of the feature this thread is about, or that \
                          you manage"
                .into(),
            actions: vec![
                act(
                    "add",
                    "Add a work item to the plan. It starts unclaimed; hand it to someone with \
                     @name take \"title\" in your reply, which moves the claim and starts them.",
                    Access::Write,
                    schema(
                        serde_json::json!({
                            "title": { "type": "string", "description": "What has to be done, in one line." },
                            "feature": { "type": "string", "description": "Feature slug. Omit in a feature's room or when you manage one." }
                        }),
                        &["title"],
                    ),
                ),
                act(
                    "list",
                    "The plan's items, with status and who has each.",
                    Access::Read,
                    schema(serde_json::json!({ "feature": { "type": "string" } }), &[]),
                ),
                act(
                    "done",
                    "Submit an item for human review when a receipt shows the work finished. This never marks it accepted or done.",
                    Access::Write,
                    schema(
                        serde_json::json!({
                            "title": { "type": "string", "description": "The item's title or id." },
                            "feature": { "type": "string" }
                        }),
                        &["title"],
                    ),
                ),
                act(
                    "drop",
                    "Let an item go: unclaimed again, nobody assigned. For work that was handed over and never started, or that turned out not to be needed.",
                    Access::Write,
                    schema(
                        serde_json::json!({
                            "title": { "type": "string", "description": "The item's title or id." },
                            "feature": { "type": "string" }
                        }),
                        &["title"],
                    ),
                ),
            ],
        },
        ToolInfo {
            id: TOOL_SKILL.into(),
            name: "AI Workspace persona skills".into(),
            description: "Instructions for existing AI Workspace personas only. For reusable worker skills or agent templates in the shared Library, use library.create instead."
                .into(),
            actions: vec![act(
                "save",
                "Save a named instruction block in the AI Workspace persona skill store. Use only when the user specifically wants a persona skill; this does not add a shared worker Library definition. Words only: grants no permissions and installs nothing.",
                Access::Write,
                schema(
                    serde_json::json!({
                        "name": { "type": "string", "description": "Short name, e.g. release-checklist." },
                        "description": { "type": "string", "description": "One line: when to use it." },
                        "body": { "type": "string", "description": "The instructions themselves." }
                    }),
                    &["name", "body"],
                ),
            )],
        },
        ToolInfo {
            id: TOOL_MEMORY.into(),
            name: "Memory".into(),
            description: "Durable notes about you, kept outside any repository".into(),
            actions: vec![
                act(
                    "list",
                    "Everything currently remembered.",
                    Access::Read,
                    schema(serde_json::json!({}), &[]),
                ),
                act(
                    "save",
                    "Remember something for later. Goes to the personal store,                      never into a project's committed .devdeck.",
                    Access::Write,
                    schema(
                        serde_json::json!({
                            "title": { "type": "string", "description": "One line naming the note." },
                            "body": { "type": "string", "description": "What to remember." },
                            "project_id": { "type": "string", "description": "Optional project this is about." },
                            "tags": { "type": "array", "items": { "type": "string" } }
                        }),
                        &["title", "body"],
                    ),
                ),
                act(
                    "forget",
                    "Delete a note by id.",
                    Access::Write,
                    schema(
                        serde_json::json!({ "id": { "type": "string" } }),
                        &["id"],
                    ),
                ),
            ],
        },

    ]
}

/// The wire name for a tool action: `files` + `read` -> `files_read`.
pub fn wire_name(tool: &str, action: &str) -> String {
    format!("{}_{action}", wire_tool(tool))
}

/// A tool id as it may appear inside a wire name.
///
/// Every provider constrains a tool name to `[a-zA-Z0-9_-]` — Anthropic says so
/// in a 400, OpenAI in its schema. Built-in ids already comply. An MCP id does
/// not: it is `mcp.<server>`, and the dot made Anthropic reject the *whole
/// request* the first time a granted server's tools were actually offered —
/// so a model saw "invalid_request_error" instead of a knowledge graph, and
/// every earlier turn had only looked fine because no MCP tool was in the list.
///
/// The dot becomes a hyphen. A server id never contains one of its own (`slug`
/// maps every non-alphanumeric to `-` and the catalogue ids are plain words),
/// so `unwire_tool` can reverse it without guessing.
pub fn wire_tool(tool: &str) -> String {
    match tool.strip_prefix(crate::mcp::PREFIX) {
        Some(server) => format!("mcp-{server}"),
        None => tool.to_string(),
    }
}

/// The inverse of [`wire_tool`].
pub fn unwire_tool(wired: &str) -> String {
    match wired.strip_prefix("mcp-") {
        Some(server) => format!("{}{server}", crate::mcp::PREFIX),
        None => wired.to_string(),
    }
}

/// The callables one agent may actually use.
///
/// Actions the agent's permission would refuse are **left out entirely** rather
/// than offered and then refused. Handing a read-only agent a `files_write` it
/// can never call wastes a turn and teaches it to expect failures.
pub fn definitions_for(agent: &str, permissions: &PermissionMatrix) -> Vec<ToolDefinition> {
    let mut out = Vec::new();
    for tool in registry() {
        let permission = permissions.get(agent, &tool.id);
        for action in tool.actions {
            let allowed = match (permission, action.access) {
                (Permission::Full, _) => true,
                (Permission::Read, Access::Read) => true,
                // Advertised now that approval is a real prompt rather than a
                // refusal. An action a person can say yes to is genuinely
                // callable, so hiding it would only deny the model a tool it is
                // allowed to ask for. Permissions that can never be satisfied
                // are still left out entirely.
                (Permission::Approval, _) => true,
                _ => false,
            };
            if !allowed {
                continue;
            }
            // Say so in the description. A model told a call may pause for a
            // human asks once and waits, rather than reading the delay as a
            // failure and retrying around it.
            let description = if matches!(permission, Permission::Approval) {
                format!(
                    "{} — {} (requires human approval; the call waits for an answer)",
                    tool.name, action.description
                )
            } else {
                format!("{} — {}", tool.name, action.description)
            };
            out.push(ToolDefinition {
                name: wire_name(&tool.id, &action.name),
                description,
                input_schema: action.params,
            });
        }
    }
    out
}

/// The MCP tools an agent may call, as the model sees them.
///
/// Separate from `definitions_for` rather than folded into it: that function
/// is pure and takes only a matrix, and hundreds of tests build one. Making it
/// need a running hub would make every one of those tests carry a process
/// manager it has no use for.
///
/// **A granted server is started here, to be asked what it offers.** It used to
/// contribute only if something else had already started it, and nothing ever
/// did: a model cannot call a tool it was never offered, so a granted server
/// sat unused for ever and the whole module only worked when a test reached
/// past the model and called the tool directly.
///
/// Starting it is the honest way round, because the alternative is inventing a
/// plausible tool list and handing the model callables that may not exist. A
/// server declares its tools when it runs; there is no other source.
///
/// **An ungranted server is still never started.** The grant is the deliberate
/// act that says this program may run on your machine, and that property is
/// what the whole module is built on — so the permission is checked before the
/// spawn, not after.
///
/// A server that will not start contributes nothing and does not break the
/// turn: the agent proceeds with the tools that do work, and the failure is
/// visible on the server's own page rather than as a dead turn.
pub fn mcp_definitions_for(
    agent: &str,
    permissions: &PermissionMatrix,
    hub: &crate::mcp::Hub,
    servers: &[crate::mcp::ServerSpec],
) -> Vec<ToolDefinition> {
    let mut out = Vec::new();
    for spec in servers {
        let tool_id = format!("{}{}", crate::mcp::PREFIX, spec.id);
        let permission = permissions.get(agent, &tool_id);
        if matches!(permission, Permission::None) {
            continue;
        }
        // Granted, so it may run — and it has to run to be asked.
        let tools = match hub.ensure(spec) {
            Ok(t) => t,
            Err(e) => {
                // Said, not swallowed. A granted server that will not start is
                // the difference between "you have no such tool" and "your
                // tool is broken", and the model can only report the first.
                eprintln!(
                    "[mcp] {} is granted to {agent} but would not start: {e}",
                    spec.id
                );
                continue;
            }
        };
        for t in tools {
            // A read-only tool is offered to a read-only grant; anything else
            // needs more than read. Same rule the built-ins follow.
            if matches!(permission, Permission::Read) && !t.read_only {
                continue;
            }
            let description = if matches!(permission, Permission::Approval) {
                format!(
                    "{} — {} (requires human approval; the call waits for an answer)",
                    spec.name, t.description
                )
            } else {
                format!("{} — {}", spec.name, t.description)
            };
            out.push(ToolDefinition {
                name: wire_name(&tool_id, &t.name),
                description,
                input_schema: if t.input_schema.is_null() {
                    serde_json::json!({"type": "object"})
                } else {
                    t.input_schema.clone()
                },
            });
        }
    }
    out
}

/// Every action of one tool, whatever the matrix says.
///
/// For a persona that is allowed a tool by what it *is* rather than by a row —
/// a manager and its own plan. Narrow on purpose: the caller names one tool,
/// and nothing here consults or bypasses a permission for anything else.
pub fn definitions_of(tool_id: &str) -> Vec<ToolDefinition> {
    registry()
        .into_iter()
        .filter(|t| t.id == tool_id)
        .flat_map(|t| {
            let name = t.name.clone();
            t.actions.into_iter().map(move |a| ToolDefinition {
                name: wire_name(&t.id, &a.name),
                description: format!("{} — {}", name, a.description),
                input_schema: a.params,
            })
        })
        .collect()
}

/// Turn a model's function call back into a `ToolCall`.
///
/// Validates against the declared schema before anything runs: a model will get
/// this wrong sometimes, and a precise error it can act on beats a confusing
/// failure from deep inside a tool.
#[allow(dead_code)] // called by the wire translation and its tests
pub fn parse_tool_call(name: &str, input: &serde_json::Value) -> Result<ToolCall, String> {
    // An MCP call first. It is not in the registry — its actions are whatever
    // the server declared at start-up — so it cannot be matched the way a
    // built-in is, and without this branch a model's call to a tool it had
    // just been offered came back "unknown tool". The action is everything
    // after the first underscore: a server id carries none, an action may.
    if let Some(rest) = name.strip_prefix("mcp-") {
        let Some((server, action)) = rest.split_once('_') else {
            return Err(format!("'{name}' names an MCP server but no tool on it"));
        };
        if server.is_empty() || action.is_empty() {
            return Err(format!("'{name}' is not a complete MCP tool name"));
        }
        if !input.is_object() {
            return Err(format!("'{name}' expects an object of arguments"));
        }
        // No argument check here: the schema lives on the server, and the
        // server is the one that will say what is missing.
        return Ok(ToolCall::new(
            &unwire_tool(&format!("mcp-{server}")),
            action,
            input.clone(),
        ));
    }

    let reg = registry();
    let Some((tool, action)) = reg.iter().find_map(|t| {
        name.strip_prefix(&format!("{}_", t.id))
            .and_then(|rest| t.actions.iter().find(|a| a.name == rest).map(|a| (t, a)))
    }) else {
        let known: Vec<String> = reg
            .iter()
            .flat_map(|t| t.actions.iter().map(move |a| wire_name(&t.id, &a.name)))
            .collect();
        return Err(format!(
            "unknown tool '{name}'. Available: {}",
            known.join(", ")
        ));
    };

    if !input.is_object() {
        return Err(format!("'{name}' expects an object of arguments"));
    }
    if let Some(required) = action.params.get("required").and_then(|r| r.as_array()) {
        for key in required.iter().filter_map(|k| k.as_str()) {
            if input.get(key).is_none() {
                return Err(format!("'{name}' is missing required argument '{key}'"));
            }
        }
    }

    Ok(ToolCall::new(&tool.id, &action.name, input.clone()))
}

/// Which permission level a call needs.
fn required_access(call: &ToolCall) -> Access {
    registry()
        .iter()
        .find(|t| t.id == call.tool)
        .and_then(|t| t.actions.iter().find(|a| a.name == call.action))
        .map(|a| a.access)
        // An action nobody declared is treated as a write. Unknown means
        // unknown, and the safe reading of unknown is "this might change
        // something".
        .unwrap_or(Access::Write)
}

/// A running application started through the process tool.
#[derive(Clone, Debug, Default)]
pub struct RunningApp {
    pub project_id: String,
    pub command: String,
    pub pid: Option<u32>,
    pub status: String,
    pub logs: Vec<String>,
    pub started_at: String,
}

/// What the Tools screen shows about a started application.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct AppStatus {
    pub project_id: String,
    pub command: String,
    pub pid: Option<u32>,
    pub status: String,
    pub started_at: String,
    pub log_lines: usize,
}

/// Whether an action reads or writes, from the registry rather than a second
/// hand-written list. A grant's safety rule hangs off this answer, so it must
/// be the same answer the permission filter uses.
///
/// An unknown tool or action is a *write*. Guessing "read" for something we do
/// not recognise would let an unlisted action be granted against any arguments.
pub fn access_for(tool: &str, action: &str) -> Access {
    registry()
        .iter()
        .find(|t| t.id == tool)
        .and_then(|t| t.actions.iter().find(|a| a.name == action))
        .map(|a| a.access)
        .unwrap_or(Access::Write)
}

/// Executes tool calls, enforces permissions, emits the events.
pub struct ToolService {
    feed_consumer: Option<crate::connector_model::FeedConsumer>,
    /// Where the code is: what file, terminal and test tools work on.
    pub root: PathBuf,
    /// Where `.devdeck` is — the vault folder, which stopped being the same
    /// place the moment a node could name a repository. Reading it from `root`
    /// meant looking inside the repository, where nothing has written it since
    /// context moved out of pull requests: "start the app" reported no
    /// configured command on every project that had one, and the knowledge
    /// tool searched a directory that was not there.
    pub deck_root: PathBuf,
    pub project_id: String,
    pub permissions: PermissionMatrix,
    /// Where `Approval` goes to ask a person. The default refuses immediately,
    /// so a service built without an approval surface behaves exactly as it did
    /// before rather than blocking against a queue nobody reads.
    pub approvals: Arc<ApprovalBroker>,
    /// Permission you gave in advance, narrowly. Consulted only for
    /// `Approval` — a grant can answer a question that was going to be asked,
    /// and can never widen a level that was not going to ask at all.
    pub grants: Arc<GrantStore>,
    /// Processes started by the process tool, keyed by project.
    pub apps: std::sync::Mutex<HashMap<String, RunningApp>>,
    /// Sessions where an unattended run asked and nobody answered.
    ///
    /// A manager woken by a clock may now ask — see the `unattended` arm in
    /// `execute` — but it asks *once*. If that question times out, nobody is at
    /// the keyboard, and every later question in the same run would do nothing
    /// but stall ninety seconds and cost money on the way to the same "no". One
    /// probe is enough to learn whether somebody is home.
    pub nobody_home: std::sync::Mutex<std::collections::HashSet<String>>,
    /// MCP servers installed from Community, and the hub that runs them.
    ///
    /// Held here rather than reached for globally because this is the one
    /// place a tool call is allowed to become an action: an MCP call arrives
    /// through `execute` like every other, is judged by the same matrix, and
    /// only then reaches a server. A hub the runtime could call directly
    /// would be a second door into the machine with no lock on it.
    pub mcp: Arc<crate::mcp::Hub>,
    pub mcp_servers: Vec<crate::mcp::ServerSpec>,
}

impl ToolService {
    pub fn with_feed_consumer(
        mut self,
        consumer: Option<crate::connector_model::FeedConsumer>,
    ) -> Self {
        self.feed_consumer = consumer;
        self
    }
    /// Both roots the same, which is right for a node with no repository and
    /// for every test. [`with_deck_root`] separates them.
    pub fn new(root: impl Into<PathBuf>, project_id: &str, permissions: PermissionMatrix) -> Self {
        let root: PathBuf = root.into();
        Self {
            feed_consumer: None,
            deck_root: root.clone(),
            root,
            project_id: project_id.to_string(),
            permissions,
            approvals: Arc::new(ApprovalBroker::immediate_denial()),
            grants: Arc::new(GrantStore::ephemeral()),
            apps: std::sync::Mutex::new(HashMap::new()),
            nobody_home: std::sync::Mutex::new(std::collections::HashSet::new()),
            mcp: crate::mcp::Hub::new(),
            mcp_servers: Vec::new(),
        }
    }

    /// The MCP servers this project's agents may reach, and the hub that runs
    /// them. A service built without this has no MCP tools at all, which is
    /// what every test that does not care about them wants.
    pub fn with_mcp(
        mut self,
        hub: Arc<crate::mcp::Hub>,
        servers: Vec<crate::mcp::ServerSpec>,
    ) -> Self {
        self.mcp = hub;
        self.mcp_servers = servers;
        self
    }

    /// The spec behind a tool id, or nothing when no such server is installed.
    fn mcp_spec(&self, tool_id: &str) -> Option<&crate::mcp::ServerSpec> {
        let id = crate::mcp::server_of(tool_id)?;
        self.mcp_servers.iter().find(|s| s.id == id)
    }

    /// What an MCP call needs, by the server's own hint.
    ///
    /// A server that lies can only narrow what it may do, never widen it: an
    /// unhinted tool counts as a write, so the mistake costs an approval
    /// prompt rather than an unasked-for change.
    fn mcp_access(&self, call: &ToolCall) -> Access {
        crate::mcp::server_of(&call.tool)
            .map(|server| self.mcp.tools(server))
            .and_then(|tools| {
                tools.iter().find(|t| t.name == call.action).map(|t| {
                    if t.read_only {
                        Access::Read
                    } else {
                        Access::Write
                    }
                })
            })
            .unwrap_or(Access::Write)
    }

    /// Route `Approval` through a broker a human is actually watching.
    /// Say where `.devdeck` is, when it is not beside the code.
    pub fn with_deck_root(mut self, deck_root: PathBuf) -> Self {
        self.deck_root = deck_root;
        self
    }

    pub fn with_approvals(mut self, broker: Arc<ApprovalBroker>) -> Self {
        self.approvals = broker;
        self
    }

    /// Let standing grants answer approvals in advance. Without this the
    /// service has an ephemeral book, so nothing is ever pre-authorised.
    pub fn with_grants(mut self, grants: Arc<GrantStore>) -> Self {
        self.grants = grants;
        self
    }

    /// The application this project started, if the process tool ran one.
    pub fn app_status(&self) -> Option<AppStatus> {
        let apps = self.apps.lock().unwrap();
        apps.get(&self.project_id).map(|a| AppStatus {
            project_id: a.project_id.clone(),
            command: a.command.clone(),
            pid: a.pid,
            status: a.status.clone(),
            started_at: a.started_at.clone(),
            log_lines: a.logs.len(),
        })
    }

    /// The one entry point. Every agent action goes through here.
    ///
    /// `cause` lets the resulting events join the causal chain that started
    /// with the agent's request, so the whole operation is one correlation id.
    pub fn execute(
        &self,
        bus: &EventBus,
        agent_id: &str,
        scope: &EventScope,
        call: &ToolCall,
        cause: Option<&DomainEvent>,
    ) -> ToolResult {
        let requested = {
            let ev = DomainEvent::new(
                EventType::ToolRequested,
                scope.clone().with_agent(agent_id),
                serde_json::json!({
                    "tool": call.tool, "action": call.action,
                    "args": if call.tool == TOOL_FEEDS { serde_json::json!({"connection_id":call.args.get("connection_id").and_then(|v|v.as_i64())}) } else { call.args.clone() }
                }),
            );
            let ev = match cause {
                Some(c) => ev.caused_by(c),
                None => ev,
            };
            bus.emit(ev)
        };

        let permission = self.permissions.get(agent_id, &call.tool);
        let needed = if crate::mcp::is_mcp(&call.tool) {
            self.mcp_access(call)
        } else {
            required_access(call)
        };

        // `Approval` is the one level that asks rather than deciding on its
        // own. Everything else is settled here without blocking.
        let mut denial: Option<String> = None;
        let allowed = match (permission, needed) {
            (Permission::Full, _) => true,
            (Permission::Read, Access::Read) => true,
            (Permission::Read, Access::Write) => {
                denial = Some(format!(
                    "'{}' is read-only for {}; '{}' writes",
                    call.tool, agent_id, call.action
                ));
                false
            }
            (Permission::Approval, _) => {
                // A standing grant answers before a person is asked — which is
                // the only reason an agent can run while you are asleep. It is
                // claimed and spent in one step, so the bound on it is real,
                // and the event says which grant allowed it so the trail never
                // reads as though a human was there.
                let summary = super::approval::describe(&call.tool, &call.action, &call.args);
                match self.grants.claim(
                    agent_id,
                    &call.tool,
                    &call.action,
                    &call.args,
                    &self.project_id,
                    &summary,
                ) {
                    Some(g) => {
                        bus.emit(
                            DomainEvent::new(
                                EventType::ToolApprovalResolved,
                                scope.clone().with_agent(agent_id),
                                serde_json::json!({
                                    "tool": call.tool,
                                    "action": call.action,
                                    "summary": summary,
                                    "allowed": true,
                                    "standing": true,
                                    "grantId": g.id,
                                    "usesLeft": g.uses_left(),
                                    "expiresAt": g.expires_at,
                                }),
                            )
                            .caused_by(&requested),
                        );
                        true
                    }
                    // Started by a clock — so ask anyway, once.
                    //
                    // This used to deny outright, and the reason given was that
                    // asking "would block for the whole timeout and then deny
                    // anyway". That was true when there was nowhere for the
                    // question to appear. It is not true now: the wait is
                    // ninety seconds, the same as a worker's, and the question
                    // lands on Today under "Needs you" with Yes and No on the
                    // row. Somebody at the keyboard at nine in the morning can
                    // simply answer it.
                    //
                    // What survives of the old objection is the cost of asking
                    // into an empty room, so the run gets one probe. Once a
                    // question has timed out, nobody is there, and the rest of
                    // that run is refused immediately with the same words as
                    // before.
                    None if scope.unattended && self.asked_into_an_empty_room(scope) => {
                        denial = Some(format!(
                            "'{}' needed approval and this was started by a clock, so there was \
                             nobody to ask. Give it a standing grant if it should be allowed to \
                             do this unattended.",
                            call.tool
                        ));
                        false
                    }
                    None => {
                        let outcome = self.ask_permission(bus, agent_id, scope, call, &requested);
                        // Nobody answered. On an unattended run that is the
                        // probe coming back empty, so the rest of this run
                        // stops asking. A *refusal* is not that — saying no is
                        // somebody being there, and the next question still
                        // gets to reach them.
                        if scope.unattended && matches!(outcome, Outcome::TimedOut) {
                            if let Some(session) = scope.session_id.as_deref() {
                                if let Ok(mut seen) = self.nobody_home.lock() {
                                    seen.insert(session.to_string());
                                }
                            }
                        }
                        if !outcome.allows() {
                            denial = Some(outcome.reason(&call.tool));
                        }
                        outcome.allows()
                    }
                }
            }
            (Permission::None, _) => {
                denial = Some(format!("'{}' is denied for {}", call.tool, agent_id));
                false
            }
        };

        if !allowed {
            let reason =
                denial.unwrap_or_else(|| format!("'{}' is denied for {}", call.tool, agent_id));
            let result = ToolResult::failed(call, reason.clone()).refused();
            bus.emit(
                DomainEvent::new(
                    EventType::ToolFailed,
                    scope.clone().with_agent(agent_id),
                    serde_json::json!({
                        "tool": call.tool, "action": call.action,
                        "error": reason, "denied": true
                    }),
                )
                .caused_by(&requested),
            );
            return result;
        }

        let result = self.dispatch(call, scope, agent_id);

        if result.ok {
            bus.emit(
                DomainEvent::new(
                    EventType::ToolExecuted,
                    scope.clone().with_agent(agent_id),
                    serde_json::json!({
                        "tool": call.tool, "action": call.action,
                        "output": if call.tool == TOOL_FEEDS { "Feed cache read".into() } else { truncate(&result.output, 400) },
                        "changedFiles": result.changed_files,
                    }),
                )
                .caused_by(&requested),
            );
            // A write is what starts the reconciliation chain. Emitting it here
            // rather than inside each tool means no tool can change a file
            // without the rest of the system hearing about it.
            for path in &result.changed_files {
                bus.emit(
                    DomainEvent::new(
                        EventType::FileChanged,
                        scope.clone().with_agent(agent_id),
                        serde_json::json!({ "path": path, "by": agent_id }),
                    )
                    .caused_by(&requested),
                );
            }
        } else {
            bus.emit(
                DomainEvent::new(
                    EventType::ToolFailed,
                    scope.clone().with_agent(agent_id),
                    serde_json::json!({
                        "tool": call.tool, "action": call.action,
                        "error": result.error.clone().unwrap_or_default()
                    }),
                )
                .caused_by(&requested),
            );
        }

        result
    }

    /// Ask a person, announcing the request before the wait so the UI learns
    /// about it while there is still time to answer.
    /// Has this run already asked a question nobody answered?
    ///
    /// A run with no session id cannot be remembered either way, and gets the
    /// old behaviour — refused rather than left to stall.
    fn asked_into_an_empty_room(&self, scope: &EventScope) -> bool {
        let Some(session) = scope.session_id.as_deref() else {
            return true;
        };
        self.nobody_home
            .lock()
            .map(|seen| seen.contains(session))
            .unwrap_or(true)
    }

    fn ask_permission(
        &self,
        bus: &EventBus,
        agent_id: &str,
        scope: &EventScope,
        call: &ToolCall,
        cause: &DomainEvent,
    ) -> Outcome {
        let request = request_for(
            agent_id,
            &call.tool,
            &call.action,
            &call.args,
            scope.project_id.as_deref(),
            scope.feature_id.as_deref(),
            scope.session_id.as_deref(),
            self.approvals.timeout(),
        );

        let outcome = self.approvals.ask(request.clone(), |r| {
            bus.emit(
                DomainEvent::new(
                    EventType::ToolApprovalRequested,
                    scope.clone().with_agent(agent_id),
                    serde_json::json!({
                        "approvalId": r.id,
                        "tool": r.tool,
                        "action": r.action,
                        "summary": r.summary,
                        "detail": r.detail,
                        "expiresIn": r.expires_in,
                    }),
                )
                .caused_by(cause),
            );
        });

        bus.emit(
            DomainEvent::new(
                EventType::ToolApprovalResolved,
                scope.clone().with_agent(agent_id),
                serde_json::json!({
                    "approvalId": request.id,
                    "tool": request.tool,
                    "summary": request.summary,
                    "allowed": outcome.allows(),
                    "outcome": outcome,
                }),
            )
            .caused_by(cause),
        );

        outcome
    }

    fn dispatch(&self, call: &ToolCall, scope: &EventScope, agent_id: &str) -> ToolResult {
        match call.tool.as_str() {
            TOOL_FEEDS => {
                if call.action != "read" || call.args.as_object().map_or(true, |a| a.len() != 1) {
                    return ToolResult::failed(
                        call,
                        "Feed cache only accepts read with connection_id",
                    );
                }
                let Some(id) = call
                    .args
                    .get("connection_id")
                    .and_then(|v| v.as_i64())
                    .filter(|id| *id > 0)
                else {
                    return ToolResult::failed(call, "A positive feed connection_id is required");
                };
                let Some(read) = &self.feed_consumer else {
                    return ToolResult::failed(call, "Feed cache is unavailable in this runtime");
                };
                match read(id, agent_id, &self.project_id) {
                    Ok(snapshot) => match serde_json::to_string(&snapshot) {
                        Ok(output) => ToolResult::ok(call, output),
                        Err(_) => ToolResult::failed(call, "Cannot encode feed snapshot"),
                    },
                    Err(error) => ToolResult::failed(call, error),
                }
            }
            TOOL_FILES => self.files(call),
            TOOL_GIT => self.git(call),
            TOOL_TERMINAL => self.terminal(call),
            TOOL_PROCESS => self.process(call),
            TOOL_TESTS => self.tests(call),
            TOOL_KNOWLEDGE => self.knowledge(call),
            // The plan, from inside a session.
            //
            // This is the one tool on the assistant's side of the split that a
            // project-scoped service can honestly run, because a work item is a
            // file in this project's deck and nothing else — no personal store,
            // no other project, no session. The assistant still intercepts it
            // first when there is a conversation, because a thread can say
            // which feature it is about; here the scope says.
            //
            // It had to: a manager woken by a clock decided on exactly the right
            // next item, tried to write it down, was told work "is handled by
            // the assistant", and so the plan stayed empty — and an empty plan
            // is what `workers::handoff` reads to decide there is nothing to
            // hand its worker. Every wake reasoned its way to the same item and
            // every wake lost it.
            TOOL_WORK => match scope.feature_id.as_deref() {
                Some(f) => {
                    let (ok, text) =
                        work_on_deck(&super::deck::Deck::new(self.deck_root.clone()), f, call);
                    if ok {
                        ToolResult::ok(call, text)
                    } else {
                        ToolResult::failed(call, text)
                    }
                }
                None => ToolResult::failed(
                    call,
                    "a work item belongs to a feature, and this session is not in one".to_string(),
                ),
            },
            // An MCP server, reached only from here — after the matrix and the
            // approval gate have already had their say.
            t if crate::mcp::is_mcp(t) => self.mcp_call(call),
            // Reaching here means the assistant did not intercept a tool only
            // it can run. Failing loudly beats a project-scoped service quietly
            // doing something with the personal store or the whole workspace.
            t if is_assistant_tool(t) => ToolResult::failed(
                call,
                format!("'{t}' is handled by the assistant, not by a project's tools"),
            ),
            other => ToolResult::failed(call, format!("unknown tool '{other}'")),
        }
    }

    /// Resolve a caller-supplied relative path, refusing anything that escapes
    /// the project. An agent must not be able to read `../../.ssh/id_rsa` by
    /// asking nicely.
    fn resolve(&self, rel: &str) -> Result<PathBuf, String> {
        let p = Path::new(rel);
        if p.is_absolute() {
            return Err(format!("path must be project-relative: {rel}"));
        }
        if p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(format!("path escapes the project: {rel}"));
        }
        Ok(self.root.join(p))
    }

    /// Run one tool on an installed MCP server.
    ///
    /// The action *is* the server's tool name: `mcp.fetch` + `fetch` means the
    /// tool called `fetch` on the server called `fetch`. Starting the server
    /// is lazy and happens here, so installing one costs nothing until an
    /// agent is actually allowed to use it.
    fn mcp_call(&self, call: &ToolCall) -> ToolResult {
        let Some(spec) = self.mcp_spec(&call.tool) else {
            // Granted, then uninstalled. Saying so beats "unknown tool", which
            // would read as a bug in DevDeck rather than a missing install.
            return ToolResult::failed(
                call,
                format!(
                    "'{}' is not installed — install it from Community",
                    call.tool
                ),
            );
        };
        match self.mcp.call(spec, &call.action, call.args.clone()) {
            Ok(text) => ToolResult::ok(call, text),
            Err(e) => ToolResult::failed(call, e),
        }
    }

    fn files(&self, call: &ToolCall) -> ToolResult {
        let Some(path) = call.arg_str("path") else {
            return ToolResult::failed(call, "files: 'path' is required");
        };
        let full = match self.resolve(&path) {
            Ok(p) => p,
            Err(e) => return ToolResult::failed(call, e),
        };
        match call.action.as_str() {
            "read" => match std::fs::read_to_string(&full) {
                Ok(s) => ToolResult::ok(call, s),
                Err(e) => ToolResult::failed(call, format!("{path}: {e}")),
            },
            "write" => {
                let content = call.arg_str("content").unwrap_or_default();
                if let Some(parent) = full.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match std::fs::write(&full, &content) {
                    Ok(_) => ToolResult::ok(call, format!("wrote {} bytes", content.len()))
                        .with_files(vec![path.replace('\\', "/")]),
                    Err(e) => ToolResult::failed(call, format!("{path}: {e}")),
                }
            }
            "list" => {
                let mut names: Vec<String> = std::fs::read_dir(&full)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|e| e.file_name().to_str().map(str::to_string))
                    .collect();
                names.sort();
                ToolResult::ok(call, names.join("\n"))
            }
            other => ToolResult::failed(call, format!("files: unknown action '{other}'")),
        }
    }

    fn git(&self, call: &ToolCall) -> ToolResult {
        use crate::git;
        match call.action.as_str() {
            "status" => {
                let files = git::dirty_files(&self.root);
                ToolResult::ok(call, files.join("\n"))
            }
            "log" => {
                let n = call
                    .args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(10) as usize;
                let out = git::log_entries(&self.root, n)
                    .iter()
                    .map(|c| format!("{} {}", c.short, c.subject))
                    .collect::<Vec<_>>()
                    .join("\n");
                ToolResult::ok(call, out)
            }
            "diff" => {
                let from = call.arg_str("from").unwrap_or_default();
                let to = call.arg_str("to").unwrap_or_else(|| "HEAD".into());
                if from.is_empty() {
                    return ToolResult::failed(call, "git diff: 'from' is required");
                }
                ToolResult::ok(
                    call,
                    git::changed_between(&self.root, &from, &to).join("\n"),
                )
            }
            "commit" => {
                let msg = call
                    .arg_str("message")
                    .unwrap_or_else(|| "DevDeck change".into());
                let paths: Vec<String> = call
                    .args
                    .get("paths")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_else(|| vec![".".to_string()]);
                match git::commit_with_metadata(
                    &self.root,
                    &msg,
                    &paths,
                    call.arg_str("agent").as_deref(),
                    call.arg_str("feature").as_deref(),
                    call.arg_str("workItem").as_deref(),
                    call.arg_str("session").as_deref(),
                ) {
                    Ok(sha) => ToolResult::ok(call, sha),
                    Err(e) => ToolResult::failed(call, e),
                }
            }
            other => ToolResult::failed(call, format!("git: unknown action '{other}'")),
        }
    }

    fn terminal(&self, call: &ToolCall) -> ToolResult {
        let Some(cmd) = call.arg_str("command") else {
            return ToolResult::failed(call, "terminal: 'command' is required");
        };
        run_shell(&self.root, &cmd)
            .map(|(code, out)| {
                if code == 0 {
                    ToolResult::ok(call, out)
                } else {
                    ToolResult::failed(call, format!("exit {code}\n{out}"))
                }
            })
            .unwrap_or_else(|e| ToolResult::failed(call, e))
    }

    fn process(&self, call: &ToolCall) -> ToolResult {
        let cfg = super::deck::Deck::new(self.deck_root.clone()).app_cfg();
        match call.action.as_str() {
            "start" => {
                let Some(command) = call.arg_str("command").or(cfg.dev.clone()) else {
                    return ToolResult::failed(
                        call,
                        "process start: no command given and none configured in .devdeck/config/app.yaml",
                    );
                };
                // The runner executes the configured command and captures its
                // output; the app is treated as ready when it exits cleanly or
                // prints its configured ready line.
                match run_shell(&self.root, &command) {
                    Ok((code, out)) => {
                        let ready = cfg
                            .ready_log
                            .as_deref()
                            .map(|needle| out.contains(needle))
                            .unwrap_or(code == 0);
                        let mut apps = self.apps.lock().unwrap();
                        apps.insert(
                            self.project_id.clone(),
                            RunningApp {
                                project_id: self.project_id.clone(),
                                command: command.clone(),
                                pid: None,
                                status: if ready {
                                    "ready".into()
                                } else {
                                    "failed".into()
                                },
                                logs: out.lines().map(str::to_string).collect(),
                                started_at: super::events::now_iso(),
                            },
                        );
                        if ready {
                            ToolResult::ok(call, out)
                        } else {
                            ToolResult::failed(call, format!("app did not become ready\n{out}"))
                        }
                    }
                    Err(e) => ToolResult::failed(call, e),
                }
            }
            "status" => {
                let apps = self.apps.lock().unwrap();
                match apps.get(&self.project_id) {
                    Some(a) => ToolResult::ok(call, a.status.clone()),
                    None => ToolResult::ok(call, "stopped".to_string()),
                }
            }
            "logs" => {
                let apps = self.apps.lock().unwrap();
                match apps.get(&self.project_id) {
                    Some(a) => ToolResult::ok(call, a.logs.join("\n")),
                    None => ToolResult::ok(call, String::new()),
                }
            }
            "stop" => {
                let mut apps = self.apps.lock().unwrap();
                match apps.remove(&self.project_id) {
                    Some(_) => ToolResult::ok(call, "stopped"),
                    None => ToolResult::ok(call, "was not running"),
                }
            }
            other => ToolResult::failed(call, format!("process: unknown action '{other}'")),
        }
    }

    fn tests(&self, call: &ToolCall) -> ToolResult {
        let cfg = super::deck::Deck::new(self.deck_root.clone()).app_cfg();
        let Some(command) = call.arg_str("command").or(cfg.test.clone()) else {
            return ToolResult::failed(
                call,
                "tests: no command given and none configured in .devdeck/config/app.yaml",
            );
        };
        match run_shell(&self.root, &command) {
            Ok((code, out)) => {
                if code == 0 {
                    ToolResult::ok(call, out)
                } else {
                    ToolResult::failed(call, out)
                }
            }
            Err(e) => ToolResult::failed(call, e),
        }
    }

    fn knowledge(&self, call: &ToolCall) -> ToolResult {
        let deck = super::deck::Deck::new(self.deck_root.clone());
        let needle = call.arg_str("query").unwrap_or_default().to_lowercase();
        let mut hits = Vec::new();
        for rel in deck.tree() {
            let full = self.deck_root.join(&rel);
            let Ok(text) = std::fs::read_to_string(&full) else {
                continue;
            };
            if needle.is_empty() || text.to_lowercase().contains(&needle) {
                hits.push(rel);
            }
        }
        ToolResult::ok(call, hits.join("\n"))
    }
}

/// Run a shell command in `dir`, returning (exit code, combined output).
fn run_shell(dir: &Path, command: &str) -> Result<(i32, String), String> {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    cmd.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut cmd);

    let out = cmd.output().map_err(|e| format!("{command}: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    let errs = String::from_utf8_lossy(&out.stderr);
    if !errs.trim().is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&errs);
    }
    Ok((out.status.code().unwrap_or(-1), text))
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n).collect::<String>() + "…"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn connector_feed_fixture() -> (
        Arc<std::sync::Mutex<rusqlite::Connection>>,
        crate::connector_model::FeedConsumer,
    ) {
        use crate::connector_model as model;
        let db = Arc::new(std::sync::Mutex::new(
            rusqlite::Connection::open_in_memory().unwrap(),
        ));
        model::save(&db.lock().unwrap(), &model::FeedConnection {
            id: 1, name: "Fixture news".into(), url: "https://example.org/feed".into(), state: "verified".into(), last_check: Some(123), access: vec![],
            entries: model::parse_feed("<rss><channel><item><title>Local fixture headline</title></item></channel></rss>").unwrap(), activity: vec![],
        }).unwrap();
        let reader_db = db.clone();
        let consumer: model::FeedConsumer = Arc::new(move |id, agent, project| {
            model::read_cached(&reader_db.lock().unwrap(), id, agent, project)
        });
        (db, consumer)
    }

    #[test]
    fn connector_feed_requires_tool_permission_and_live_binding() {
        use crate::connector_model as model;
        let (db, consumer) = connector_feed_fixture();
        let mut service = ToolService::new(std::env::temp_dir(), "p1", PermissionMatrix::default())
            .with_feed_consumer(Some(consumer));
        let bus = EventBus::new();
        let scope = EventScope::default();
        let call = ToolCall::new(TOOL_FEEDS, "read", serde_json::json!({"connection_id":1}));
        assert!(service.execute(&bus, "reader", &scope, &call, None).denied);
        service
            .permissions
            .set("reader", TOOL_FEEDS, Permission::Read);
        assert!(!service.execute(&bus, "reader", &scope, &call, None).ok);
        {
            let conn = db.lock().unwrap();
            let mut feed = model::get(&conn, 1).unwrap();
            feed.access.push(model::Access {
                scope: "project".into(),
                id: "p1".into(),
                capability: "feed.read".into(),
            });
            model::save(&conn, &feed).unwrap();
        }
        let result = service.execute(&bus, "reader", &scope, &call, None);
        assert!(result.ok);
        assert!(result.output.contains("Local fixture headline"));
        assert!(result.changed_files.is_empty());
        assert!(
            !serde_json::to_string(&bus.history(None, 100))
                .unwrap()
                .contains("Local fixture headline"),
            "activity must redact feed content"
        );
        for action in ["pause", "disconnect", "reconnect"] {
            let conn = db.lock().unwrap();
            let mut feed = model::get(&conn, 1).unwrap();
            model::transition(&mut feed, action).unwrap();
            model::save(&conn, &feed).unwrap();
            drop(conn);
            assert!(
                !service.execute(&bus, "reader", &scope, &call, None).ok,
                "{action} must not retain effective access"
            );
        }
        let write = ToolCall::new(
            TOOL_FEEDS,
            "delete-cache",
            serde_json::json!({"connection_id":1}),
        );
        assert!(service.execute(&bus, "reader", &scope, &write, None).denied);
    }

    #[test]
    fn connector_feed_uses_runtime_identity_and_preserves_approval_gate() {
        use crate::connector_model as model;
        let (db, consumer) = connector_feed_fixture();
        {
            let conn = db.lock().unwrap();
            let mut f = model::get(&conn, 1).unwrap();
            f.access.push(model::Access {
                scope: "agent".into(),
                id: "victim".into(),
                capability: "feed.read".into(),
            });
            f.access.push(model::Access {
                scope: "project".into(),
                id: "other-project".into(),
                capability: "feed.read".into(),
            });
            model::save(&conn, &f).unwrap();
        }
        let mut matrix = PermissionMatrix::default();
        matrix.set("reader", TOOL_FEEDS, Permission::Read);
        let mut service =
            ToolService::new(std::env::temp_dir(), "p1", matrix).with_feed_consumer(Some(consumer));
        let bus = EventBus::new();
        let scope = EventScope {
            agent_id: Some("victim".into()),
            project_id: Some("other-project".into()),
            ..Default::default()
        };
        let call = ToolCall::new(TOOL_FEEDS, "read", serde_json::json!({"connection_id":1}));
        assert!(!service.execute(&bus, "reader", &scope, &call, None).ok);
        let spoof = ToolCall::new(
            TOOL_FEEDS,
            "read",
            serde_json::json!({"connection_id":1,"agent_id":"victim"}),
        );
        assert!(!service.execute(&bus, "reader", &scope, &spoof, None).ok);
        {
            let conn = db.lock().unwrap();
            let mut f = model::get(&conn, 1).unwrap();
            f.access.push(model::Access {
                scope: "agent".into(),
                id: "reader".into(),
                capability: "feed.read".into(),
            });
            model::save(&conn, &f).unwrap();
        }
        assert!(service.execute(&bus, "reader", &scope, &call, None).ok);
        service
            .permissions
            .set("reader", TOOL_FEEDS, Permission::Approval);
        assert!(service.execute(&bus, "reader", &scope, &call, None).denied);
        assert!(super::super::state::default_agents()
            .iter()
            .all(|a| !a.permissions.contains_key(TOOL_FEEDS)));
    }

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Self {
            let mut p = std::env::temp_dir();
            p.push(format!("devdeck-tools-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn svc(root: &Path, matrix: PermissionMatrix) -> ToolService {
        ToolService::new(root, "p1", matrix)
    }

    fn full_for(agent: &str) -> PermissionMatrix {
        let mut m = PermissionMatrix::default();
        for t in registry() {
            m.set(agent, &t.id, Permission::Full);
        }
        m
    }

    #[test]
    fn a_denied_tool_does_not_execute() {
        let t = Tmp::new("denied");
        let bus = Arc::new(EventBus::new());
        // Matrix grants nothing at all.
        let s = svc(&t.0, PermissionMatrix::default());

        let target = t.0.join("should-not-exist.txt");
        let call = ToolCall::new(
            TOOL_FILES,
            "write",
            serde_json::json!({ "path": "should-not-exist.txt", "content": "nope" }),
        );
        let r = s.execute(&bus, "rogue", &EventScope::project("p1"), &call, None);

        assert!(!r.ok, "denied call reported success");
        assert!(!target.exists(), "denied write still touched the disk");
        assert!(
            bus.history(None, 50)
                .iter()
                .any(|e| e.is(EventType::ToolFailed)),
            "a denial must be observable as tool.failed"
        );
    }

    #[test]
    fn read_permission_allows_reads_and_refuses_writes() {
        let t = Tmp::new("readonly");
        std::fs::write(t.0.join("a.txt"), "hello").unwrap();
        let bus = Arc::new(EventBus::new());
        let mut m = PermissionMatrix::default();
        m.set("qa", TOOL_FILES, Permission::Read);
        let s = svc(&t.0, m);
        let scope = EventScope::project("p1");

        let read = s.execute(
            &bus,
            "qa",
            &scope,
            &ToolCall::new(TOOL_FILES, "read", serde_json::json!({ "path": "a.txt" })),
            None,
        );
        assert!(read.ok, "read should be allowed: {:?}", read.error);
        assert_eq!(read.output, "hello");

        let write = s.execute(
            &bus,
            "qa",
            &scope,
            &ToolCall::new(
                TOOL_FILES,
                "write",
                serde_json::json!({ "path": "a.txt", "content": "changed" }),
            ),
            None,
        );
        assert!(!write.ok, "read-only must refuse a write");
        assert_eq!(std::fs::read_to_string(t.0.join("a.txt")).unwrap(), "hello");
    }

    #[test]
    fn approval_is_not_silently_granted() {
        let t = Tmp::new("approval");
        let bus = Arc::new(EventBus::new());
        let mut m = PermissionMatrix::default();
        m.set("dev", TOOL_TERMINAL, Permission::Approval);
        let s = svc(&t.0, m);

        let r = s.execute(
            &bus,
            "dev",
            &EventScope::project("p1"),
            &ToolCall::new(
                TOOL_TERMINAL,
                "run",
                serde_json::json!({ "command": "echo hi" }),
            ),
            None,
        );
        assert!(!r.ok);
        // With no approval surface attached the default broker refuses at once,
        // and the message says an answer was what was missing rather than
        // implying the tool itself is off-limits.
        let why = r.error.unwrap();
        assert!(
            why.contains("nobody answered") || why.contains("refused"),
            "the refusal should say an answer was missing, got: {why}"
        );
    }

    #[test]
    fn an_unknown_agent_gets_nothing_rather_than_everything() {
        let t = Tmp::new("unknown");
        let bus = Arc::new(EventBus::new());
        let s = svc(&t.0, full_for("claude"));

        let r = s.execute(
            &bus,
            "typo-in-agent-id",
            &EventScope::project("p1"),
            &ToolCall::new(TOOL_FILES, "list", serde_json::json!({ "path": "." })),
            None,
        );
        assert!(!r.ok, "permissions must fail closed for an unknown agent");
    }

    #[test]
    fn a_write_emits_file_changed_so_reconciliation_can_start() {
        let t = Tmp::new("filechanged");
        let bus = Arc::new(EventBus::new());
        let s = svc(&t.0, full_for("claude"));

        let r = s.execute(
            &bus,
            "claude",
            &EventScope::feature("p1", "f1"),
            &ToolCall::new(
                TOOL_FILES,
                "write",
                serde_json::json!({ "path": "src/sync.ts", "content": "export type SyncResult = {}" }),
            ),
            None,
        );
        assert!(r.ok, "{:?}", r.error);
        assert_eq!(r.changed_files, vec!["src/sync.ts".to_string()]);

        let events = bus.history(None, 50);
        let fc = events
            .iter()
            .find(|e| e.is(EventType::FileChanged))
            .expect("a write must announce itself");
        assert_eq!(fc.payload["path"], "src/sync.ts");
        // And it must be part of the requesting chain, not orphaned.
        assert!(
            fc.correlation_id.is_some(),
            "file.changed lost its correlation"
        );
    }

    #[test]
    fn a_path_escaping_the_project_is_refused() {
        let t = Tmp::new("escape");
        let bus = Arc::new(EventBus::new());
        let s = svc(&t.0, full_for("claude"));

        for bad in ["../outside.txt", "a/../../outside.txt"] {
            let r = s.execute(
                &bus,
                "claude",
                &EventScope::project("p1"),
                &ToolCall::new(
                    TOOL_FILES,
                    "write",
                    serde_json::json!({ "path": bad, "content": "x" }),
                ),
                None,
            );
            assert!(!r.ok, "'{bad}' should be refused");
            assert!(r.error.unwrap().contains("escapes"));
        }
    }

    #[test]
    fn terminal_runs_and_reports_a_nonzero_exit_as_failure() {
        let t = Tmp::new("term");
        let bus = Arc::new(EventBus::new());
        let s = svc(&t.0, full_for("claude"));
        let scope = EventScope::project("p1");

        let ok = s.execute(
            &bus,
            "claude",
            &scope,
            &ToolCall::new(
                TOOL_TERMINAL,
                "run",
                serde_json::json!({ "command": "echo devdeck" }),
            ),
            None,
        );
        assert!(ok.ok, "{:?}", ok.error);
        assert!(ok.output.contains("devdeck"), "got: {}", ok.output);

        let bad = s.execute(
            &bus,
            "claude",
            &scope,
            &ToolCall::new(
                TOOL_TERMINAL,
                "run",
                serde_json::json!({ "command": "exit 3" }),
            ),
            None,
        );
        assert!(!bad.ok, "a non-zero exit must be a failure, not a success");
    }
    /// A clock-started run asks once, and only stops asking when nobody
    /// answers.
    ///
    /// It used to refuse outright, on the reasoning that asking "would block
    /// for the whole timeout and then deny anyway". That stopped being true
    /// once a question reached a person: a worker's does, in ninety seconds, on
    /// the first screen. A manager's did not, so on 28 Sep Studio read the
    /// repository, worked out the right next piece of work, reached for a shell
    /// to look at `.devdeck`, and was told there was nobody to ask — at nine in
    /// the morning, with somebody sitting in front of it.
    ///
    /// What survives of the old objection is the cost of asking into an empty
    /// room, so one unanswered question ends the asking for that run.
    #[test]
    fn a_clock_started_run_asks_once_and_then_stops() {
        let t = Tmp::new("unattended-asks");
        let bus = Arc::new(EventBus::new());

        // Nobody is ever going to answer: every ask times out, fast.
        let broker = Arc::new(ApprovalBroker::new(std::time::Duration::from_millis(60)));
        let mut matrix = PermissionMatrix::default();
        matrix.set("studio", TOOL_FILES, Permission::Approval);
        let s = svc(&t.0, matrix).with_approvals(broker);

        let scope = EventScope::project("p1").with_session("ses-1").unattended();
        let call = ToolCall::new(TOOL_FILES, "list", serde_json::json!({ "path": "." }));

        // The probe. Asked, waited, nobody came.
        let first = s.execute(&bus, "studio", &scope, &call, None);
        assert!(!first.ok, "nobody answered, so it cannot have been allowed");

        // And now it knows the room is empty, so it says so instead of
        // spending another ninety seconds finding out.
        let second = s.execute(&bus, "studio", &scope, &call, None);
        assert!(!second.ok);
        assert!(second.denied, "it was refused, not attempted and failed");
        let why = second.error.clone().unwrap_or_default();
        assert!(
            why.contains("nobody to ask"),
            "the second question should be refused without waiting: {why}"
        );
    }

    /// Being told no is not an empty room.
    ///
    /// Somebody said no, which means somebody was there — so the next question
    /// still gets to reach them. Only silence means nobody is home.
    #[test]
    fn a_refusal_does_not_stop_a_run_from_asking_again() {
        let t = Tmp::new("unattended-refused");
        let s = svc(&t.0, PermissionMatrix::default());

        let answered = EventScope::project("p1").with_session("ses-answered");
        assert!(
            !s.asked_into_an_empty_room(&answered),
            "a run that has heard nothing yet must still be allowed to ask"
        );

        // Only a timeout marks the room empty.
        s.nobody_home
            .lock()
            .unwrap()
            .insert("ses-quiet".to_string());
        let quiet = EventScope::project("p1").with_session("ses-quiet");
        assert!(s.asked_into_an_empty_room(&quiet));

        // And a run with nothing to remember it by keeps the old behaviour.
        assert!(s.asked_into_an_empty_room(&EventScope::project("p1")));
    }

    /// A session can write the plan it is working from.
    ///
    /// Studio decided on exactly the right next item four wakes running, tried
    /// to write it down, and was told `work` "is handled by the assistant, not
    /// by a project's tools". The plan stayed empty — and an empty plan is what
    /// `workers::handoff` reads to decide there is nothing to hand its worker,
    /// so every wake reasoned its way to the same item and every wake lost it.
    #[test]
    fn a_session_can_write_the_plan_it_works_from() {
        let t = Tmp::new("plan");
        let bus = Arc::new(EventBus::new());
        let s = svc(&t.0, full_for("dev"));
        let scope = EventScope::feature("p1", "goal-store");

        let added = s.execute(
            &bus,
            "dev",
            &scope,
            &ToolCall::new(
                TOOL_WORK,
                "add",
                serde_json::json!({ "title": "goals.js add/list/complete" }),
            ),
            None,
        );
        assert!(added.ok, "work.add was refused: {:?}", added.error);

        // On the plan, unclaimed — which is what a hand-over looks for.
        let listed = s.execute(
            &bus,
            "dev",
            &scope,
            &ToolCall::new(TOOL_WORK, "list", serde_json::json!({})),
            None,
        );
        assert!(listed.ok, "{:?}", listed.error);
        assert!(listed.output.contains("goals.js add/list/complete"));
        assert!(listed.output.contains("unclaimed"));

        // And it is on disk in the deck, where the next wake reads it — not
        // only in this session's memory.
        let deck = super::super::deck::Deck::new(t.0.clone());
        let on_disk = deck.work("goal-store").expect("the plan was not written");
        assert_eq!(on_disk.meta.items.len(), 1);
    }

    /// A session with no feature says so rather than guessing one.
    #[test]
    fn a_work_item_outside_a_feature_is_refused_plainly() {
        let t = Tmp::new("plan-nofeature");
        let bus = Arc::new(EventBus::new());
        let s = svc(&t.0, full_for("dev"));

        let r = s.execute(
            &bus,
            "dev",
            &EventScope::project("p1"),
            &ToolCall::new(TOOL_WORK, "add", serde_json::json!({ "title": "x" })),
            None,
        );
        assert!(!r.ok);
        assert!(r.error.unwrap_or_default().contains("feature"));
    }

    /// The other five stay where they are, and stop being offered.
    ///
    /// Studio was handed `delegate`, spent turns of a paid session calling it,
    /// got "handled by the assistant" back each time, and ended up writing its
    /// plan into a report instead of into the plan. A model cannot be blamed
    /// for using what it was given.
    #[test]
    fn a_session_is_not_offered_the_tools_it_would_only_be_refused() {
        let m = full_for("dev");
        let offered = session_definitions_for("dev", &m);
        let names: Vec<&str> = offered.iter().map(|d| d.name.as_str()).collect();

        for gone in [
            TOOL_DELEGATE,
            TOOL_MEMORY,
            TOOL_BOTS,
            TOOL_ROUTINE,
            TOOL_SKILL,
        ] {
            let prefix = format!("{}_", wire_tool(gone));
            assert!(
                !names.iter().any(|n| n.starts_with(&prefix)),
                "{gone} was offered to a session that cannot run it"
            );
        }
        // The plan is the exception, and the tools that touch the machine are
        // untouched.
        assert!(names.iter().any(|n| n.starts_with("work_")));
        assert!(names.iter().any(|n| n.starts_with("files_")));
        assert!(names.iter().any(|n| n.starts_with("terminal_")));

        // The assistant's own list is unchanged — it can still run all six.
        let all = definitions_for("dev", &m);
        assert!(all.iter().any(|d| d.name.starts_with("delegate_")));
        assert!(offered.len() < all.len());
    }
}

#[cfg(test)]
mod schema_tests {
    use super::*;

    fn matrix(agent: &str, perm: Permission) -> PermissionMatrix {
        let mut m = PermissionMatrix::default();
        for t in registry() {
            m.set(agent, &t.id, perm);
        }
        m
    }

    #[test]
    fn every_action_declares_a_usable_schema() {
        for tool in registry() {
            assert!(!tool.actions.is_empty(), "{} has no actions", tool.id);
            for a in &tool.actions {
                assert!(
                    !a.description.is_empty(),
                    "{}.{} has no description",
                    tool.id,
                    a.name
                );
                assert_eq!(
                    a.params.get("type").and_then(|t| t.as_str()),
                    Some("object"),
                    "{}.{} schema must be an object",
                    tool.id,
                    a.name
                );
                assert!(
                    a.params.get("properties").is_some(),
                    "{}.{} schema has no properties",
                    tool.id,
                    a.name
                );
                // Every required key must actually exist in properties, or the
                // model is being asked for something undocumented.
                let props = a.params["properties"].as_object().unwrap();
                for k in a.params["required"].as_array().unwrap() {
                    let k = k.as_str().unwrap();
                    assert!(
                        props.contains_key(k),
                        "{}.{} requires undeclared '{k}'",
                        tool.id,
                        a.name
                    );
                }
            }
        }
    }

    /// The bug this replaces: `required_access` was a separate match, so an
    /// action added to the registry and forgotten there was silently a write.
    #[test]
    fn access_comes_from_the_registry_not_a_parallel_list() {
        assert_eq!(
            required_access(&ToolCall::new(TOOL_FILES, "read", serde_json::json!({}))),
            Access::Read
        );
        assert_eq!(
            required_access(&ToolCall::new(TOOL_FILES, "write", serde_json::json!({}))),
            Access::Write
        );
        assert_eq!(
            required_access(&ToolCall::new(TOOL_GIT, "log", serde_json::json!({}))),
            Access::Read
        );
        // An action nobody declared is treated as a write: unknown means it
        // might change something.
        assert_eq!(
            required_access(&ToolCall::new(
                TOOL_FILES,
                "invented",
                serde_json::json!({})
            )),
            Access::Write
        );
    }

    #[test]
    fn a_read_only_agent_is_never_offered_a_write() {
        let defs = definitions_for("qa", &matrix("qa", Permission::Read));
        assert!(!defs.is_empty(), "read-only still gets the reads");
        for d in &defs {
            assert!(
                !d.name.ends_with("_write") && !d.name.ends_with("_commit"),
                "read-only agent was offered '{}'",
                d.name
            );
        }
        assert!(defs.iter().any(|d| d.name == "files_read"));
    }

    #[test]
    fn none_advertises_nothing() {
        let defs = definitions_for("x", &matrix("x", Permission::None));
        assert!(
            defs.is_empty(),
            "a permission that can never be satisfied stays hidden, got {}",
            defs.len()
        );
    }

    /// Approval used to advertise nothing, back when it meant "refused".
    /// Now that it means "ask a person", the action is genuinely callable and
    /// hiding it would only deny the model a tool it is allowed to ask for.
    #[test]
    fn approval_advertises_and_says_it_will_pause() {
        let defs = definitions_for("x", &matrix("x", Permission::Approval));
        assert!(!defs.is_empty(), "an approvable action is callable");
        assert!(
            defs.iter().any(|d| d.name == "files_write"),
            "including the writes, which are the whole point of asking"
        );
        for d in &defs {
            assert!(
                d.description.contains("requires human approval"),
                "'{}' must warn that the call waits, or the model reads the                  pause as a failure and retries around it: {}",
                d.name,
                d.description
            );
        }
    }

    #[test]
    fn an_unknown_agent_is_offered_nothing() {
        let defs = definitions_for("typo", &matrix("claude", Permission::Full));
        assert!(defs.is_empty(), "permissions must fail closed here too");
    }

    #[test]
    fn a_wire_name_round_trips_back_to_its_tool_and_action() {
        let defs = definitions_for("dev", &matrix("dev", Permission::Full));
        assert!(
            defs.len() >= 12,
            "expected the full surface, got {}",
            defs.len()
        );

        for d in &defs {
            // Build a minimal valid argument object from the schema.
            let mut args = serde_json::Map::new();
            for k in d.input_schema["required"].as_array().unwrap() {
                args.insert(k.as_str().unwrap().to_string(), serde_json::json!("x"));
            }
            let call = parse_tool_call(&d.name, &serde_json::Value::Object(args))
                .unwrap_or_else(|e| panic!("'{}' did not parse: {e}", d.name));
            assert_eq!(wire_name(&call.tool, &call.action), d.name);
        }
    }

    #[test]
    fn a_missing_required_argument_is_refused_with_a_usable_message() {
        let e = parse_tool_call("files_read", &serde_json::json!({})).unwrap_err();
        assert!(e.contains("missing required argument 'path'"), "got: {e}");
    }

    #[test]
    fn an_invented_tool_is_refused_and_the_error_lists_the_real_ones() {
        let e = parse_tool_call("filesystem_delete", &serde_json::json!({})).unwrap_err();
        assert!(e.contains("unknown tool"), "got: {e}");
        // The message is fed back to the model, so it has to be actionable.
        assert!(
            e.contains("files_read"),
            "the error should name what does exist: {e}"
        );
    }

    #[test]
    fn a_non_object_argument_payload_is_refused() {
        let e = parse_tool_call("files_read", &serde_json::json!("just a string")).unwrap_err();
        assert!(e.contains("expects an object"), "got: {e}");
    }

    // -- MCP names on the wire ------------------------------------------------

    #[test]
    fn an_mcp_wire_name_is_legal_for_every_provider() {
        // Anthropic: ^[a-zA-Z0-9_-]{1,128}$. OpenAI is the same set at 64. The
        // dot in `mcp.memory` failed the first and would have failed the
        // second, and it failed the *whole request*, not the one tool.
        let n = wire_name("mcp.memory", "create_entities");
        assert_eq!(n, "mcp-memory_create_entities");
        assert!(
            n.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            "{n}"
        );
        assert!(n.len() <= 64, "{n}");
        assert!(!n.contains('.'));
    }

    #[test]
    fn an_mcp_wire_name_round_trips_through_parse_tool_call() {
        // The inverse must recover the dotted id the permission matrix uses,
        // and an action with underscores of its own must survive the split.
        let call = parse_tool_call(
            &wire_name("mcp.memory", "create_entities"),
            &serde_json::json!({"entities": []}),
        )
        .unwrap();
        assert_eq!(call.tool, "mcp.memory");
        assert_eq!(call.action, "create_entities");

        let call = parse_tool_call("mcp-notes_remember", &serde_json::json!({})).unwrap();
        assert_eq!(call.tool, "mcp.notes");
        assert_eq!(call.action, "remember");
    }

    #[test]
    fn a_built_in_wire_name_is_untouched_by_the_mcp_encoding() {
        assert_eq!(wire_name("files", "read"), "files_read");
        assert_eq!(wire_tool("files"), "files");
        assert_eq!(unwire_tool("files"), "files");
        let call = parse_tool_call("files_read", &serde_json::json!({"path": "x"})).unwrap();
        assert_eq!(
            (call.tool.as_str(), call.action.as_str()),
            ("files", "read")
        );
    }

    #[test]
    fn a_malformed_mcp_name_is_refused_with_a_reason_the_model_can_use() {
        assert!(parse_tool_call("mcp-memory", &serde_json::json!({})).is_err());
        assert!(parse_tool_call("mcp-_x", &serde_json::json!({})).is_err());
        assert!(parse_tool_call("mcp-memory_x", &serde_json::json!("s")).is_err());
    }
}
