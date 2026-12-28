//! AgentRuntime — the session lifecycle.
//!
//! ```text
//! start session → assemble context → claim work → invoke provider
//!   → execute permitted tools → react to events → checkpoint
//!   → complete → summary
//! ```
//!
//! Every agent goes through this, mock or real. The runtime owns the loop; the
//! provider only ever answers "what next?". That is why swapping in Claude or a
//! local model changes nothing here: the tool execution, permission checks,
//! checkpointing and event emission are all on this side of the seam.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

use super::context::{ChangeSet, ContextService};
use super::deck::{DecisionMeta, Doc};
use super::events::{now_iso, DomainEvent, EventScope, EventType};
use super::provider::{AgentAction, AgentRequest, AgentResponse};
use super::state::{
    new_claim_id, new_session_id, Session, SessionStatus, TestRun, TranscriptEntry, WorkClaim,
    Workspace,
};
use super::tools::TOOL_TESTS;

/// Wall-clock milliseconds. The session record keeps ISO strings; a log row
/// keeps a number, because it is sorted and bucketed by day.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A provider that never says "done" would spin forever; the runtime stops
/// regardless.
///
/// Eight was chosen for the scripted mock — well above its longest script —
/// and it is nowhere near enough for a model doing real work. The first real
/// session under it spent all eight turns reading the repository and stopped
/// mid-investigation with nothing to show, which read as "the agent did
/// nothing" rather than "the agent ran out of room".
const MOCK_TURNS: u32 = 8;
const REAL_TURNS: u32 = 40;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StartAgentCommand {
    pub project_id: String,
    pub feature_id: String,
    pub agent_id: String,
    #[serde(default)]
    pub work_item_id: Option<String>,
    #[serde(default)]
    pub intent: Option<String>,
    /// Areas this agent expects to touch, for claim overlap detection.
    #[serde(default)]
    pub areas: Vec<String>,
    /// Symbols it reads — what makes it go stale when they change.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Started by a clock rather than by you. Anything needing approval is
    /// refused straight away, because there is nobody to ask — only standing
    /// grants get through.
    #[serde(default)]
    pub unattended: bool,
    /// Review points, in words: "before any push".
    ///
    /// Not a permission. Permissions answer "may you", and `git` is one tool —
    /// an agent allowed to commit is allowed to push. This answers the other
    /// question, "not without me", so it stops the call before it happens and
    /// says which rule stopped it. It comes from `stop_at:` in the bot's file,
    /// which is why it is words rather than a tool id.
    #[serde(default)]
    pub stop_at: Vec<String>,
    /// Who this session is running for, in their words — a manager's voice,
    /// when a manager's clock started it.
    ///
    /// A manager has a voice everywhere except where it matters most. Talk to
    /// one in its room and it knows its goal, its standing instructions and who
    /// its worker is, because the room builds all of that from `_bot.md` on
    /// every turn. Wake the same manager on its schedule and none of it
    /// travelled: the wake handed the runtime an agent id and the runtime ran
    /// *the agent's* prompt. Studio, whose file names Smith, woke and reported
    /// "there's no roster I can see" — twice, once after the roster paragraph
    /// had already been written, because the paragraph was written into the
    /// half of the code the clock never reaches.
    ///
    /// A string, not a `Persona`, on purpose: this layer knows nothing about
    /// managers and should not start. It is told who it is working for and
    /// says so; who that is remains `bots.rs`'s business.
    #[serde(default)]
    pub on_behalf_of: Option<String>,
}

/// Free text the model wrote: an argument that *describes* work rather than
/// being any part of doing it.
///
/// A review point must not read these. Studio wrote itself an item ending
/// "npm test green on a branch, **no push**" and then tried to hand it to its
/// worker; `delegate.start` carried that sentence in `intent`, `memory.save`
/// quoted it in `body`, and a rule reading "before any push" stopped them both.
/// The rule fired on a promise not to push. A review point you can only get
/// past by avoiding a word is not a review point, and the failure gets worse
/// the more carefully a model explains itself.
const PROSE_ARGS: &[&str] = &[
    "message",
    "intent",
    "text",
    "summary",
    "title",
    "body",
    "note",
    "reason",
    "description",
    "content",
    "query",
    "goal",
    "why",
];

/// What a call *does*, in words a rule can be matched against: its tool, its
/// action, and every structured argument — a path, a branch, an id, and above
/// all `command`, which is itself an act. Prose is left out.
fn act_of(call: &super::tools::ToolCall) -> String {
    fn render(v: &serde_json::Value, out: &mut String) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, val) in m {
                    if PROSE_ARGS.contains(&k.to_ascii_lowercase().as_str()) {
                        continue;
                    }
                    out.push(' ');
                    out.push_str(k);
                    render(val, out);
                }
            }
            serde_json::Value::Array(a) => a.iter().for_each(|val| render(val, out)),
            serde_json::Value::String(s) => {
                out.push(' ');
                out.push_str(s);
            }
            serde_json::Value::Null => {}
            other => {
                out.push(' ');
                out.push_str(&other.to_string());
            }
        }
    }
    let mut s = format!("{}.{}", call.tool, call.action);
    render(&call.args, &mut s);
    s.to_lowercase()
}

/// Whether a call runs into a review point, and which one.
///
/// Deliberately blunt matching on the words in the rule: "before any push"
/// stops `git.push` and a terminal command containing "push". A rule that
/// matched nothing would be worse than no rule at all — you would believe you
/// had a review point and not have one — so anything that looks like it
/// applies, does.
///
/// Blunt about the *act*, though, and never about the prose around it — see
/// [`PROSE_ARGS`].
pub fn review_point(call: &super::tools::ToolCall, stop_at: &[String]) -> Option<String> {
    if stop_at.is_empty() {
        return None;
    }
    let subject = act_of(call);
    const NOISE: &[&str] = &[
        "before", "any", "the", "a", "an", "all", "every", "stop", "at", "on", "to", "not",
        "without", "me", "first", "ask", "for",
    ];
    stop_at.iter().find_map(|rule| {
        let words: Vec<&str> = rule
            .split_whitespace()
            .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
            .filter(|w| w.len() > 2 && !NOISE.contains(w))
            .collect();
        if words.is_empty() {
            return None;
        }
        words
            .iter()
            .any(|w| subject.contains(&w.to_lowercase()))
            .then(|| rule.clone())
    })
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SessionOutcome {
    pub session_id: String,
    /// Tool calls the permission model refused. Counted rather than inferred
    /// from the summary, because "it ran but was allowed to do nothing" is the
    /// normal result of an unattended run with no standing grants, and a bot's
    /// morning report has to be able to say so plainly.
    #[serde(default)]
    pub refused: usize,
    pub status: String,
    pub turns: u32,
    pub summary: String,
    pub files_touched: Vec<String>,
    pub context_tokens: usize,
    pub conflicts_detected: usize,
}

/// What the work produced, whichever engine did it.
///
/// The two engines learn these in opposite ways — our own loop counts as it
/// goes, a delegated CLI reports at the end — and completion must not care
/// which, or the record of a session would depend on who typed it.
struct Work {
    summary: String,
    turns: u32,
    refused: usize,
    files_touched: Vec<String>,
    failed: Option<String>,
    /// The turn budget, when we were the one counting. `None` for a delegated
    /// run: it has its own limits and running out of ours is not something
    /// that can happen to it, so it must never be reported as if it had.
    budget: Option<u32>,
}

/// A session that has started, taken its checkpoint and claimed its work, but
/// has not yet run its provider loop.
///
/// This exists because agents genuinely overlap in time: Developer B is still
/// working when Developer A changes the interface underneath it. A runtime that
/// could only run a session start-to-finish in one call could never represent
/// that, and "who went stale?" would be unanswerable -- the only live session
/// would always be the one doing the changing.
pub struct LiveSession {
    pub session_id: String,
    cmd: StartAgentCommand,
    agent: super::state::AgentDef,
    scope: EventScope,
    checkpoint: super::context::Checkpoint,
    claim_id: String,
    claimed: DomainEvent,
    started: DomainEvent,
    context: super::context::AssembledContext,
    intent: String,
}

pub struct AgentRuntime;

impl AgentRuntime {
    /// Start a session and leave it live: context assembled, checkpoint taken,
    /// work claimed, status Working. Nothing has been asked of the provider.
    pub fn begin(ws: &Arc<Workspace>, cmd: &StartAgentCommand) -> Result<LiveSession, String> {
        Self::begin_inner(ws, cmd)
    }

    /// Run a live session through to completion.
    ///
    /// Which engine does the work is a property of the agent: an agent pointed
    /// at a CLI runner has its work done by that CLI, and one pointed at a
    /// model provider has it done by the loop below. The two produce the same
    /// `SessionOutcome` and go through the same completion, so every caller —
    /// `hand_over`, `delegate.start`, a thread wake, a bot's clock — is
    /// untouched by the difference.
    pub fn drive(ws: &Arc<Workspace>, live: LiveSession) -> Result<SessionOutcome, String> {
        if super::cli_agent::is_cli_runner(&live.agent.provider) {
            Self::drive_delegated(ws, live)
        } else {
            Self::drive_inner(ws, live, None)
        }
    }

    /// Workflow runs use the same engine with cooperative cancellation.
    /// An in-flight provider request finishes before cancellation is observed;
    /// no subsequent tool action is performed.
    pub fn drive_cancellable(
        ws: &Arc<Workspace>,
        live: LiveSession,
        stop: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<SessionOutcome, String> {
        Self::drive_inner(ws, live, Some(stop))
    }

    /// Run one agent to completion.
    ///
    /// Synchronous on purpose: the demo, the tests and the acceptance chain all
    /// need a deterministic order of events. Concurrency here would buy nothing
    /// and would make "did the conflict fire?" a race.
    pub fn run(ws: &Arc<Workspace>, cmd: &StartAgentCommand) -> Result<SessionOutcome, String> {
        let live = Self::begin_inner(ws, cmd)?;
        Self::drive(ws, live)
    }

    fn begin_inner(ws: &Arc<Workspace>, cmd: &StartAgentCommand) -> Result<LiveSession, String> {
        let Some(project) = ws.project(&cmd.project_id) else {
            return Err(format!("unknown project '{}'", cmd.project_id));
        };
        let Some(agent) = ws.agent(&cmd.agent_id) else {
            return Err(format!("unknown agent '{}'", cmd.agent_id));
        };
        #[cfg(not(test))]
        if agent.provider.is_empty() || agent.provider == "mock" {
            return Err("Set up this agent with a real provider before starting work.".into());
        }
        let deck = project.deck();
        if !deck.feature_md(&cmd.feature_id).is_file() {
            return Err(format!(
                "feature '{}' does not exist in {}",
                cmd.feature_id, cmd.project_id
            ));
        }
        // A scripted agent does not think; it writes the same fixture files
        // and commits them wherever it is pointed. That is a demo in a
        // sandbox and vandalism in a repository other people pull from — it
        // put `packages/sync/types.ts` into this app's own source once. So
        // the mock only runs where nobody else will see the result.
        if agent.provider == super::provider::MockProvider::ID
            && crate::git::has_remote(&project.root)
        {
            return Err(format!(
                "{} is on the mock provider, and a scripted session would commit fixture files into {}, which is a shared repository. Point {} at a real provider under Settings, or hand this to an agent that has one.",
                agent.name,
                project.root.display(),
                agent.id
            ));
        }

        let session_id = new_session_id();
        // Preserve the exact definition beside the run receipt, including before a crash.
        // A new run gets a fresh snapshot; live permission checks remain authoritative.
        let snapshot_dir = deck.feature_sessions(&cmd.feature_id);
        std::fs::create_dir_all(&snapshot_dir).map_err(|e| e.to_string())?;
        let snapshot_path = snapshot_dir.join(format!("{session_id}.agent.json"));
        let snapshot = serde_json::to_vec_pretty(&agent).map_err(|e| e.to_string())?;
        {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(snapshot_path)
                .map_err(|e| e.to_string())?;
            file.write_all(&snapshot).map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
        }

        let mut scope = EventScope::feature(&cmd.project_id, &cmd.feature_id)
            .with_agent(&cmd.agent_id)
            .with_session(&session_id);
        if cmd.unattended {
            scope = scope.unattended();
        }

        // -- 1. start ------------------------------------------------------
        let started = ws.bus.publish(
            EventType::SessionStarted,
            scope.clone(),
            serde_json::json!({
                "sessionId": session_id, "agent": agent.id, "role": agent.role,
                "provider": agent.provider, "model": agent.model,
            }),
        );
        ws.bus.emit(
            DomainEvent::new(
                EventType::AgentStarted,
                scope.clone(),
                serde_json::json!({ "agent": agent.id, "name": agent.name }),
            )
            .caused_by(&started),
        );

        // -- 2. assemble context ------------------------------------------
        let active_lines = ws.active_work_lines(&cmd.project_id, &cmd.feature_id);
        let context = ContextService::assemble(
            &deck,
            &project.root,
            &cmd.project_id,
            &cmd.feature_id,
            cmd.work_item_id.as_deref(),
            &active_lines,
        )?;

        // -- 3. checkpoint -------------------------------------------------
        // Taken before any work: this is the state the agent believes in, and
        // what "stale" is later measured against.
        let checkpoint = ContextService::checkpoint(
            &project.root,
            &session_id,
            &agent.id,
            &cmd.project_id,
            &cmd.feature_id,
            context.total_tokens,
        );
        ws.bus.emit(
            DomainEvent::new(
                EventType::SessionCheckpointed,
                scope.clone(),
                serde_json::json!({
                    "commit": checkpoint.commit, "contextTokens": context.total_tokens
                }),
            )
            .caused_by(&started),
        );

        ws.add_session(Session {
            agent_snapshot: Some(agent.clone()),
            id: session_id.clone(),
            agent_id: agent.id.clone(),
            agent_name: agent.name.clone(),
            role: agent.role.clone(),
            project_id: cmd.project_id.clone(),
            feature_id: cmd.feature_id.clone(),
            work_item_id: cmd.work_item_id.clone(),
            status: SessionStatus::Planning,
            started_at: now_iso(),
            ended_at: None,
            checkpoint: Some(checkpoint.clone()),
            stale: false,
            turns: 0,
            context_tokens: context.total_tokens,
            files_touched: vec![],
            transcript: vec![],
            summary: None,
        });

        // -- 4. claim work -------------------------------------------------
        let intent = cmd
            .intent
            .clone()
            .unwrap_or_else(|| format!("{} work on {}", agent.role, cmd.feature_id));
        let claim = WorkClaim {
            id: new_claim_id(),
            agent_id: agent.id.clone(),
            session_id: session_id.clone(),
            project_id: cmd.project_id.clone(),
            feature_id: cmd.feature_id.clone(),
            work_item_id: cmd.work_item_id.clone(),
            intent: intent.clone(),
            areas: cmd.areas.clone(),
            depends_on: cmd.depends_on.clone(),
            status: "active".into(),
            started_at: now_iso(),
        };
        ws.add_claim(claim.clone());
        let claimed = ws.bus.emit(
            DomainEvent::new(
                EventType::WorkClaimed,
                scope
                    .clone()
                    .with_work_item(cmd.work_item_id.as_deref().unwrap_or(&claim.id)),
                serde_json::json!({
                    "claimId": claim.id, "intent": intent,
                    "areas": claim.areas, "dependsOn": claim.depends_on,
                }),
            )
            .caused_by(&started),
        );

        // Mark the work item claimed in .devdeck — durable, not just in memory.
        if let Some(wi) = &cmd.work_item_id {
            if let Ok(mut work) = deck.work(&cmd.feature_id) {
                if let Some(item) = work.meta.items.iter_mut().find(|i| &i.id == wi) {
                    item.status = "in-progress".into();
                    item.assignee = Some(agent.id.clone());
                }
                let _ = deck.save_work(&cmd.feature_id, &work.meta);
            }
        }

        ws.update_session(&session_id, |s| s.status = SessionStatus::Working);
        ws.bus.emit(
            DomainEvent::new(
                EventType::AgentStatusChanged,
                scope.clone(),
                serde_json::json!({ "status": "working" }),
            )
            .caused_by(&claimed),
        );

        Ok(LiveSession {
            session_id,
            cmd: cmd.clone(),
            agent,
            scope,
            checkpoint,
            claim_id: claim.id,
            claimed,
            started,
            context,
            intent,
        })
    }

    /// The provider loop and everything after it.
    fn drive_inner(
        ws: &Arc<Workspace>,
        live: LiveSession,
        stop: Option<Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<SessionOutcome, String> {
        let LiveSession {
            session_id,
            cmd,
            agent,
            scope,
            checkpoint,
            claim_id,
            claimed,
            started,
            context,
            intent,
        } = live;
        let cmd = &cmd;
        let Some(project) = ws.project(&cmd.project_id) else {
            return Err(format!("unknown project '{}'", cmd.project_id));
        };
        let deck = project.deck();

        // -- 5. the loop ---------------------------------------------------
        let mut observations: Vec<super::provider::Observation> = Vec::new();
        let mut files_touched: Vec<String> = Vec::new();
        let mut summary = String::new();
        let mut turns = 0u32;
        // Refusals across the whole session, so the caller can say "it ran and was
        // allowed to do nothing" without reading the summary for clues.
        let mut refused = 0usize;
        let mut failed: Option<String> = None;

        let budget = if agent.provider == super::provider::MockProvider::ID {
            MOCK_TURNS
        } else {
            REAL_TURNS
        };
        let stopped = || {
            stop.as_ref()
                .is_some_and(|s| s.load(std::sync::atomic::Ordering::Relaxed))
        };
        for turn in 0..budget {
            if stopped() {
                failed = Some("Run stopped or timed out.".into());
                break;
            }
            turns = turn + 1;

            let request = AgentRequest {
                agent_id: agent.id.clone(),
                role: agent.role.clone(),
                model: agent.model.clone(),
                system: Self::voice(&agent, cmd.on_behalf_of.as_deref()),
                context: context.to_prompt(),
                goal: intent.clone(),
                // Filtered by this agent's permissions, so what a provider is
                // offered is exactly what it is allowed to call.
                tools: {
                    // Built-ins, then whatever the installed MCP servers
                    // offer this agent. One list: the model has no idea which
                    // of its callables came from where, and should not.
                    let m = ws.permission_matrix();
                    // Session list, not the assistant's: `delegate`, `memory`,
                    // `bots`, `routine` and `skill` cannot run here, and
                    // offering them only buys turns spent being refused.
                    let mut t = super::tools::session_definitions_for(&agent.id, &m);
                    t.extend(super::tools::mcp_definitions_for(
                        &agent.id,
                        &m,
                        &ws.mcp,
                        &ws.mcp_servers(),
                    ));
                    t
                },
                observations: observations.clone(),
                turn,
                // A goal-driven agent has no conversation to carry.
                history: Vec::new(),
            };

            let started_at = std::time::Instant::now();
            let outcome: Result<AgentResponse, String> = {
                // Cloned out and the lock released before the call: holding
                // it across a model turn serialises every other agent behind
                // this one.
                let p = {
                    let providers = ws.providers.lock().unwrap();
                    providers.get_for(&agent.provider, &agent.id, Some(&project.id))
                };
                let Some(p) = p else {
                    return Err(format!("unknown provider '{}'", agent.provider));
                };
                super::provider_retry::run(
                    || p.run(&request),
                    stopped,
                    |attempt| {
                        ws.update_session(&session_id, |s| {
                            s.transcript.push(TranscriptEntry {
                                at: now_iso(),
                                kind: "retry".into(),
                                text: format!(
                                    "Provider request failed; retrying attempt {attempt} of 3."
                                ),
                            })
                        });
                    },
                )
            };
            // A session is where "it ran and did nothing" happens, so every
            // turn of it is written down: what it was asked, what came back.
            ws.log_call(super::state::CallRecord {
                at: now_ms(),
                speaker: agent.id.clone(),
                speaker_name: agent.name.clone(),
                kind: "agent".into(),
                runs_as: agent.id.clone(),
                provider: agent.provider.clone(),
                model: agent.model.clone(),
                project_id: cmd.project_id.clone(),
                project_name: project.name.clone(),
                feature: cmd.feature_id.clone(),
                conversation: String::new(),
                session: session_id.clone(),
                turn,
                ms: started_at.elapsed().as_millis() as i64,
                ok: outcome.is_ok(),
                error: outcome.as_ref().err().cloned().unwrap_or_default(),
                prompt: format!(
                    "# system\n{}\n\n# context\n{}\n\n# goal\n{}",
                    request.system, request.context, request.goal
                ),
                reply: outcome
                    .as_ref()
                    .map(|r| r.message.clone())
                    .unwrap_or_default(),
                tools: request.tools.len(),
                usage: outcome.as_ref().ok().and_then(|r| r.usage),
            });
            let response: AgentResponse = match outcome {
                Ok(r) => r,
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            };

            if stopped() {
                failed = Some("Run stopped or timed out.".into());
                break;
            }
            if !response.message.is_empty() {
                ws.update_session(&session_id, |s| {
                    s.transcript.push(TranscriptEntry {
                        at: now_iso(),
                        kind: "message".into(),
                        text: response.message.clone(),
                    });
                });
            }

            let mut done = response.complete;
            for action in &response.actions {
                if stopped() {
                    failed = Some("Run stopped or timed out.".into());
                    break;
                }
                match action {
                    AgentAction::Tool(call) => {
                        // A review point stops the call before it happens.
                        // Counted as a refusal, because that is what it is
                        // from the agent's side, and reported in the words the
                        // rule was written in.
                        if let Some(rule) = review_point(call, &cmd.stop_at) {
                            refused += 1;
                            let why = format!(
                                "stopped before {}.{} — you asked to review this: \"{rule}\"",
                                call.tool, call.action
                            );
                            ws.bus.emit(
                                DomainEvent::new(
                                    EventType::ToolFailed,
                                    scope.clone(),
                                    serde_json::json!({
                                        "tool": call.tool,
                                        "action": call.action,
                                        "denied": true,
                                        "reviewPoint": rule,
                                    }),
                                )
                                .caused_by(&claimed),
                            );
                            observations.push(super::provider::Observation {
                                call_id: call.call_id.clone(),
                                tool: call.tool.clone(),
                                action: call.action.clone(),
                                args: call.args.clone(),
                                ok: false,
                                output: why,
                            });
                            continue;
                        }
                        let result =
                            project
                                .tools
                                .execute(&ws.bus, &agent.id, &scope, call, Some(&claimed));
                        if result.denied {
                            refused += 1;
                        }
                        observations.push(super::provider::Observation {
                            // Empty for the mock, which has no wire protocol;
                            // a real provider's calls carry their own id, and
                            // the result has to reference it.
                            call_id: call.call_id.clone(),
                            tool: call.tool.clone(),
                            action: call.action.clone(),
                            args: call.args.clone(),
                            ok: result.ok,
                            output: if result.ok {
                                result.output.clone()
                            } else {
                                result.error.clone().unwrap_or_default()
                            },
                        });
                        ws.update_session(&session_id, |s| {
                            s.transcript.push(TranscriptEntry {
                                at: now_iso(),
                                kind: if result.ok { "tool" } else { "tool-error" }.into(),
                                text: format!("{}.{}", call.tool, call.action),
                            });
                        });

                        for f in &result.changed_files {
                            if !files_touched.contains(f) {
                                files_touched.push(f.clone());
                            }
                        }

                        // A file write is what starts reconciliation. Commit
                        // it first so the repo actually moves -- otherwise every
                        // checkpoint still equals HEAD and nothing is ever stale.
                        if !result.changed_files.is_empty() {
                            let sha = Self::commit_change(
                                ws,
                                &project.root,
                                &scope,
                                &claimed,
                                &agent.id,
                                &cmd.feature_id,
                                cmd.work_item_id.as_deref(),
                                &session_id,
                                &format!("{}: {}", agent.name, intent),
                                &result.changed_files,
                            );
                            Self::reconcile(
                                ws,
                                &cmd.project_id,
                                &cmd.feature_id,
                                &agent.id,
                                &claimed,
                                ChangeSet {
                                    project_id: cmd.project_id.clone(),
                                    feature_id: cmd.feature_id.clone(),
                                    author: agent.id.clone(),
                                    files: result.changed_files.clone(),
                                    decisions: vec![],
                                    symbols: vec![],
                                    from_commit: checkpoint.commit.clone(),
                                    to_commit: sha
                                        .or_else(|| crate::git::head_commit(&project.root)),
                                },
                            );
                        }

                        // Test runs are recorded so the Test Report screen has
                        // something real to show.
                        if call.tool == TOOL_TESTS {
                            let cfg = deck.app_cfg();
                            let run = TestRun {
                                id: super::events::new_id("test"),
                                project_id: cmd.project_id.clone(),
                                feature_id: Some(cmd.feature_id.clone()),
                                agent_id: agent.id.clone(),
                                command: cfg.test.clone().unwrap_or_else(|| "(none)".into()),
                                started_at: now_iso(),
                                ended_at: Some(now_iso()),
                                passed: result.ok,
                                output: result.output.clone(),
                            };
                            ws.add_test_run(run.clone());
                            ws.bus.emit(
                                DomainEvent::new(
                                    if result.ok {
                                        EventType::TestCompleted
                                    } else {
                                        EventType::TestFailed
                                    },
                                    scope.clone(),
                                    serde_json::json!({
                                        "runId": run.id, "passed": run.passed,
                                        "command": run.command,
                                    }),
                                )
                                .caused_by(&claimed),
                            );
                        }
                    }

                    AgentAction::Decision {
                        id,
                        title,
                        body,
                        impacts,
                        supersedes,
                    } => {
                        let doc = Doc {
                            meta: DecisionMeta {
                                id: id.clone(),
                                title: title.clone(),
                                status: "approved".into(),
                                feature: Some(cmd.feature_id.clone()),
                                author: Some(agent.id.clone()),
                                created: Some(now_iso()),
                                impacts: impacts.clone(),
                                supersedes: supersedes.clone(),
                            },
                            body: body.clone(),
                        };
                        match deck.save_decision(Some(&cmd.feature_id), &doc) {
                            Ok(path) => {
                                let rel = deck.rel(&path);
                                let ev = ws.bus.emit(
                                    DomainEvent::new(
                                        EventType::DecisionCreated,
                                        scope.clone(),
                                        serde_json::json!({
                                            "id": id, "title": title, "author": agent.id,
                                            "supersedes": supersedes, "path": rel,
                                        }),
                                    )
                                    .caused_by(&claimed),
                                );
                                let work_view =
                                    ws.work_view(&cmd.project_id, Some(&cmd.feature_id));
                                ws.conflicts.on_decision(&ws.bus, &ev, &work_view);

                                let sha = Self::commit_change(
                                    ws,
                                    &project.root,
                                    &scope,
                                    &claimed,
                                    &agent.id,
                                    &cmd.feature_id,
                                    cmd.work_item_id.as_deref(),
                                    &session_id,
                                    &format!("Decision: {title}"),
                                    std::slice::from_ref(&rel),
                                );
                                Self::reconcile(
                                    ws,
                                    &cmd.project_id,
                                    &cmd.feature_id,
                                    &agent.id,
                                    &claimed,
                                    ChangeSet {
                                        project_id: cmd.project_id.clone(),
                                        feature_id: cmd.feature_id.clone(),
                                        author: agent.id.clone(),
                                        files: vec![rel],
                                        decisions: vec![(id.clone(), title.clone())],
                                        symbols: vec![],
                                        from_commit: checkpoint.commit.clone(),
                                        to_commit: sha
                                            .or_else(|| crate::git::head_commit(&project.root)),
                                    },
                                );
                            }
                            Err(e) => observations.push(super::provider::Observation {
                                call_id: String::new(),
                                tool: "decision".into(),
                                action: "record".into(),
                                // Not a tool call, so there are no arguments
                                // to echo back.
                                args: serde_json::Value::Null,
                                ok: false,
                                output: e,
                            }),
                        }
                    }

                    AgentAction::UpdateContext { body } => {
                        match ContextService::persist(&deck, &project.root, &cmd.feature_id, body) {
                            Ok(_) => {
                                ws.bus.emit(
                                    DomainEvent::new(
                                        EventType::ContextChanged,
                                        scope.clone(),
                                        serde_json::json!({
                                            "featureId": cmd.feature_id,
                                            "by": agent.id,
                                        }),
                                    )
                                    .caused_by(&claimed),
                                );
                            }
                            Err(e) => observations.push(super::provider::Observation {
                                call_id: String::new(),
                                tool: "decision".into(),
                                action: "record".into(),
                                // Not a tool call, so there are no arguments
                                // to echo back.
                                args: serde_json::Value::Null,
                                ok: false,
                                output: e,
                            }),
                        }
                    }

                    AgentAction::SymbolChanged { symbol } => {
                        // The semantic fact, separate from the bytes: this is
                        // what makes another agent's belief wrong.
                        let ev = ws.bus.emit(
                            DomainEvent::new(
                                EventType::ContextChanged,
                                scope.clone(),
                                serde_json::json!({
                                    "symbol": symbol, "by": agent.id,
                                    "featureId": cmd.feature_id,
                                }),
                            )
                            .caused_by(&claimed),
                        );
                        let work_view = ws.work_view(&cmd.project_id, Some(&cmd.feature_id));
                        ws.conflicts
                            .on_symbol_changed(&ws.bus, &ev, symbol, &agent.id, &work_view);

                        Self::reconcile(
                            ws,
                            &cmd.project_id,
                            &cmd.feature_id,
                            &agent.id,
                            &claimed,
                            ChangeSet {
                                project_id: cmd.project_id.clone(),
                                feature_id: cmd.feature_id.clone(),
                                author: agent.id.clone(),
                                files: vec![],
                                decisions: vec![],
                                symbols: vec![symbol.clone()],
                                from_commit: checkpoint.commit.clone(),
                                to_commit: crate::git::head_commit(&project.root),
                            },
                        );
                    }

                    AgentAction::Done { summary: s } => {
                        summary = s.clone();
                        done = true;
                    }
                }
            }

            if done {
                // Subscription providers finish with a message and no tool calls,
                // rather than a synthetic Done action. Keep their actual verdict.
                if summary.is_empty() {
                    summary = response.message.clone();
                }
                break;
            }
        }

        Self::complete(
            ws,
            cmd,
            &agent,
            &scope,
            &checkpoint,
            &claim_id,
            &claimed,
            &started,
            session_id,
            context.total_tokens,
            Work {
                summary,
                turns,
                refused,
                files_touched,
                failed,
                budget: Some(budget),
            },
        )
    }

    /// Hand the work to an external coding CLI and wait for its report.
    ///
    /// Everything before this ran the same way it always did: the context is
    /// assembled, the checkpoint taken, the claim held. What changes is who
    /// does the work — and that we learn what happened from a report rather
    /// than by watching every step.
    fn drive_delegated(ws: &Arc<Workspace>, live: LiveSession) -> Result<SessionOutcome, String> {
        let LiveSession {
            session_id,
            cmd,
            agent,
            scope,
            checkpoint,
            claim_id,
            claimed,
            started,
            context,
            intent,
        } = live;
        let cmd = &cmd;
        let Some(project) = ws.project(&cmd.project_id) else {
            return Err(format!("unknown project '{}'", cmd.project_id));
        };

        let spec = super::cli_agent::RunnerSpec {
            // The program is the runner's own default until there is a place
            // to say otherwise; `resolve_program` finds it on PATH the same
            // way an MCP server's command is found.
            program: String::new(),
            model: agent.model.clone(),
            permission_mode: String::new(),
            // The agent runtime is the older path and is watched by a person
            // in its own window; it keeps the CLI's own tool set and the
            // person's own setup. Workers are the sealed ones.
            tools: Vec::new(),
            sealed: false,
            // No asker on this path: it runs in a window with a person in
            // front of it, so the CLI's own prompt is the right place for a
            // question. Workers are the ones nobody is watching.
            ask_config: String::new(),
            ask_tool: String::new(),
        };
        let prompt = Self::brief(
            &agent,
            &intent,
            &context,
            &cmd.stop_at,
            cmd.on_behalf_of.as_deref(),
        );

        // How a delegated run is watched while it runs. The transcript is the
        // record and the log is the window: without the second, work happening
        // in another process shows no sign of itself until it is over.
        let log_as = format!("{} · {}", agent.name, agent.provider);
        ws.log_line(
            &log_as,
            "system",
            format!("{} in {}", intent, project.root.display()),
        );

        let sid = session_id.clone();
        let bus_ws = ws.clone();
        let bus_scope = scope.clone();
        let log_name = log_as.clone();
        let mut turns = 0u32;
        let outcome = super::cli_agent::run(&spec, &project.root, &prompt, &mut |e| {
            if e.kind == "message" {
                turns += 1;
            }
            bus_ws.log_line(
                &log_name,
                if e.kind == "stderr" {
                    "stderr"
                } else {
                    "stdout"
                },
                match e.kind {
                    "tool" => format!("· {}", e.text),
                    _ => e.text.clone(),
                },
            );
            bus_ws.update_session(&sid, |s| {
                s.transcript.push(TranscriptEntry {
                    at: now_iso(),
                    kind: e.kind.into(),
                    text: e.text.clone(),
                });
            });
            if e.kind == "tool" {
                bus_ws.bus.emit(DomainEvent::new(
                    EventType::ToolExecuted,
                    bus_scope.clone(),
                    serde_json::json!({ "tool": e.text, "by": "runner" }),
                ));
            }
        });

        let work = match outcome {
            Ok(r) => {
                // What it cost and how to reach it again. Recorded on the
                // session rather than dropped: a delegated run spends real
                // money somewhere you cannot see, and the id is the only way
                // back into it.
                let receipt = format!(
                    "{} session {} · {} turns · ${:.4}",
                    agent.provider, r.runner_session_id, r.turns, r.cost_usd
                );
                ws.log_line(
                    &log_as,
                    if r.ok { "system" } else { "stderr" },
                    format!(
                        "{} — {receipt}",
                        if r.ok {
                            "finished"
                        } else {
                            "stopped without finishing"
                        }
                    ),
                );
                ws.update_session(&session_id, |s| {
                    s.transcript.push(TranscriptEntry {
                        at: now_iso(),
                        kind: "runner".into(),
                        text: receipt,
                    });
                });
                Work {
                    turns: if r.turns > 0 { r.turns } else { turns },
                    refused: r.refused,
                    // What the CLI touched is read from the repository, not
                    // from the report — it does not list files, and guessing
                    // from prose would be a worse answer than none. Filling
                    // this in is the reconciliation step, still to come.
                    files_touched: vec![],
                    failed: (!r.ok).then(|| {
                        if r.summary.is_empty() {
                            format!("{} stopped without finishing", agent.name)
                        } else {
                            r.summary.clone()
                        }
                    }),
                    summary: r.summary,
                    budget: None,
                }
            }
            // A runner that could not start is a failed session and says so.
            // The alternative — an empty success — is the update-checker bug.
            Err(e) => {
                ws.log_line(&log_as, "stderr", e.clone());
                Work {
                    summary: String::new(),
                    turns,
                    refused: 0,
                    files_touched: vec![],
                    failed: Some(e),
                    budget: None,
                }
            }
        };

        Self::complete(
            ws,
            cmd,
            &agent,
            &scope,
            &checkpoint,
            &claim_id,
            &claimed,
            &started,
            session_id,
            context.total_tokens,
            work,
        )
    }

    /// The agent's own instructions, and whoever it is working for.
    ///
    /// Both halves or neither: an agent started from a page has no manager
    /// behind it and should not be told it has one.
    fn voice(agent: &super::state::AgentDef, on_behalf_of: Option<&str>) -> String {
        match on_behalf_of.map(str::trim).filter(|v| !v.is_empty()) {
            Some(v) if agent.system.trim().is_empty() => v.to_string(),
            Some(v) => format!("{}\n\n{v}", agent.system.trim()),
            None => agent.system.clone(),
        }
    }

    /// What the CLI is told.
    ///
    /// The assembled context is the whole point of delegating from here rather
    /// than opening a terminal: the CLI arrives knowing the feature, the plan
    /// and the work item, instead of being told "fix the login bug" by someone
    /// who then has to explain the project from scratch.
    fn brief(
        agent: &super::state::AgentDef,
        intent: &str,
        context: &super::context::AssembledContext,
        stop_at: &[String],
        on_behalf_of: Option<&str>,
    ) -> String {
        let mut p = String::new();
        p.push_str("You are ");
        p.push_str(&agent.name);
        p.push_str(", working in this repository as part of DevDeck.\n\n");
        // The CLI is a different engine, not a different job. A manager that
        // woke this session is still the one it answers to.
        if let Some(v) = on_behalf_of.map(str::trim).filter(|v| !v.is_empty()) {
            p.push_str("# Who you are working for\n\n");
            p.push_str(v);
            p.push_str("\n\n");
        }
        p.push_str("# What to do\n\n");
        p.push_str(intent);
        p.push_str("\n\n");
        if !stop_at.is_empty() {
            // Review points are words, not permissions, and the CLI has no
            // notion of ours — so they are said rather than enforced, and the
            // session-level gate is what actually holds.
            p.push_str("# Stop and ask first\n\n");
            for rule in stop_at {
                p.push_str("- ");
                p.push_str(rule);
                p.push('\n');
            }
            p.push('\n');
        }
        p.push_str("# Context\n\n");
        p.push_str(&context.to_prompt());
        p
    }

    /// Everything after the work, whichever engine did it.
    ///
    /// Shared on purpose: the claim, the work item, the durable session record
    /// and the events are DevDeck's account of what happened, and they must not
    /// diverge because the typing was done elsewhere.
    #[allow(clippy::too_many_arguments)]
    fn complete(
        ws: &Arc<Workspace>,
        cmd: &StartAgentCommand,
        agent: &super::state::AgentDef,
        scope: &EventScope,
        checkpoint: &super::context::Checkpoint,
        claim_id: &str,
        claimed: &DomainEvent,
        started: &DomainEvent,
        session_id: String,
        context_tokens: usize,
        work: Work,
    ) -> Result<SessionOutcome, String> {
        let Work {
            mut summary,
            turns,
            refused,
            files_touched,
            mut failed,
            budget,
        } = work;
        if failed.is_none() && summary.is_empty() && budget.is_some_and(|limit| turns >= limit) {
            failed = Some(format!(
                "Turn budget exhausted after {turns} turns; output requires review."
            ));
        }
        let Some(project) = ws.project(&cmd.project_id) else {
            return Err(format!("unknown project '{}'", cmd.project_id));
        };
        let deck = project.deck();
        let scope = scope.clone();

        let conflicts_before = ws.conflicts.open(Some(&cmd.project_id)).len();
        ws.release_claim(
            claim_id,
            if failed.is_some() {
                "released"
            } else {
                "completed"
            },
        );
        ws.bus.emit(
            DomainEvent::new(
                if failed.is_some() {
                    EventType::WorkReleased
                } else {
                    EventType::WorkUpdated
                },
                scope.clone(),
                serde_json::json!({ "claimId": claim_id, "status": if failed.is_some() { "blocked" } else { "needs-review" }, "attention_owner": if cmd.on_behalf_of.as_deref() == Some("Issue intake execution. Complete only this step and return evidence for human review.") { "issue-intake" } else { "runtime" } }),
            )
            .caused_by(claimed),
        );

        if let Some(wi) = &cmd.work_item_id {
            {
                if let Ok(mut work) = deck.work(&cmd.feature_id) {
                    if let Some(item) = work.meta.items.iter_mut().find(|i| &i.id == wi) {
                        item.status = if failed.is_some() {
                            "blocked"
                        } else {
                            "needs-review"
                        }
                        .into();
                    }
                    let _ = deck.save_work(&cmd.feature_id, &work.meta);
                }
            }
        }

        let status = if let Some(e) = &failed {
            ws.bus.emit(
                DomainEvent::new(
                    EventType::AgentFailed,
                    scope.clone(),
                    serde_json::json!({ "error": e }),
                )
                .caused_by(started),
            );
            SessionStatus::Failed
        } else {
            ws.bus.emit(
                DomainEvent::new(
                    EventType::AgentCompleted,
                    scope.clone(),
                    serde_json::json!({ "summary": summary }),
                )
                .caused_by(started),
            );
            SessionStatus::Completed
        };

        if summary.is_empty() {
            summary = match &failed {
                Some(e) => e.clone(),
                // Out of turns is a specific thing that happened, and saying
                // "no summary" for it is the same failure as reporting an
                // unreachable server as up to date.
                None if budget.is_some_and(|b| turns >= b) => format!(
                    "Stopped after {turns} turns without finishing — the turn budget ran out.                      Its last words: {}",
                    ws.session(&session_id)
                        .and_then(|s| s.transcript.iter().rev().find(|t| t.kind == "message").map(|t| t.text.clone()))
                        .unwrap_or_else(|| "nothing".into())
                ),
                None => "Session ended with no summary.".into(),
            };
        }

        ws.update_session(&session_id, |s| {
            s.status = status;
            s.ended_at = Some(now_iso());
            s.turns = turns;
            s.files_touched = files_touched.clone();
            s.summary = Some(summary.clone());
        });

        // Durable session record.
        let _ = deck.save_session(
            &cmd.feature_id,
            &Doc {
                meta: super::deck::SessionMeta {
                    id: session_id.clone(),
                    agent: agent.id.clone(),
                    feature: Some(cmd.feature_id.clone()),
                    work_item: cmd.work_item_id.clone(),
                    started: Some(checkpoint.taken_at.clone()),
                    ended: Some(now_iso()),
                    checkpoint: checkpoint.commit.clone(),
                    status: format!("{status:?}").to_lowercase(),
                },
                body: format!("# Session {session_id}\n\n{summary}\n"),
            },
        );

        ws.bus.emit(
            DomainEvent::new(
                EventType::SessionCompleted,
                scope,
                serde_json::json!({ "summary": summary, "turns": turns }),
            )
            .caused_by(started),
        );

        Ok(SessionOutcome {
            session_id,
            refused,
            status: status.label().to_string(),
            turns,
            summary,
            files_touched,
            context_tokens,
            conflicts_detected: conflicts_before,
        })
    }

    /// Commit an agent's change, attributed to it.
    ///
    /// This is what makes a checkpoint mean something: without a commit the
    /// repo never moves, every checkpoint equals HEAD, and no agent can ever be
    /// behind. Git is the version layer, so a change that is not committed is a
    /// change the rest of the system cannot see.
    #[allow(clippy::too_many_arguments)]
    fn commit_change(
        ws: &Arc<Workspace>,
        project_root: &std::path::Path,
        scope: &EventScope,
        cause: &DomainEvent,
        agent_id: &str,
        feature_id: &str,
        work_item: Option<&str>,
        session_id: &str,
        message: &str,
        paths: &[String],
    ) -> Option<String> {
        if paths.is_empty() {
            return None;
        }
        match crate::git::commit_with_metadata(
            project_root,
            message,
            paths,
            Some(agent_id),
            Some(feature_id),
            work_item,
            Some(session_id),
        ) {
            Ok(sha) => {
                ws.bus.emit(
                    DomainEvent::new(
                        EventType::GitCommitCreated,
                        scope.clone(),
                        serde_json::json!({
                            "sha": sha,
                            "short": crate::git::short_sha(&sha),
                            "message": message,
                            "files": paths,
                        }),
                    )
                    .caused_by(cause),
                );
                Some(sha)
            }
            Err(e) => {
                // Honest: a failed commit is reported, not swallowed. Silently
                // ignoring it would surface much later as "nobody ever goes
                // stale", which is very hard to trace back to here.
                eprintln!("[aiw] commit failed for {agent_id}: {e}");
                None
            }
        }
    }

    /// Reconcile a change into context and announce who it broke.
    ///
    /// This is the middle of the acceptance chain: it turns a raw change into
    /// `context.reconciled` → `context.delta.detected` / `context.stale`, and
    /// hands the stale sessions to the conflict service.
    fn reconcile(
        ws: &Arc<Workspace>,
        project_id: &str,
        feature_id: &str,
        by: &str,
        cause: &DomainEvent,
        change: ChangeSet,
    ) {
        let Some(project) = ws.project(project_id) else {
            return;
        };
        let deck = project.deck();

        let requested = ws.bus.emit(
            DomainEvent::new(
                EventType::ContextReconciliationRequested,
                EventScope::feature(project_id, feature_id).with_agent(by),
                serde_json::json!({ "files": change.files, "symbols": change.symbols }),
            )
            .caused_by(cause),
        );

        let Ok(current) =
            ContextService::assemble(&deck, &project.root, project_id, feature_id, None, &[])
        else {
            return;
        };
        let active = ws.active_work_view(project_id);
        let result = ws.reconciler.reconcile(&current, &change, &active);

        let reconciled = ws.bus.emit(
            DomainEvent::new(
                EventType::ContextReconciled,
                EventScope::feature(project_id, feature_id),
                serde_json::json!({
                    "summary": result.summary,
                    "changes": result.delta.changes,
                    "staleSessions": result.stale_sessions,
                    "reconciler": ws.reconciler.name(),
                }),
            )
            .caused_by(&requested),
        );

        if !result.delta.is_empty() {
            ws.bus.emit(
                DomainEvent::new(
                    EventType::ContextDeltaDetected,
                    EventScope::feature(project_id, feature_id),
                    serde_json::json!({
                        "delta": result.delta,
                        "affectsActiveWork": result.delta.affects_active_work,
                    }),
                )
                .caused_by(&reconciled),
            );
        }

        for session_id in &result.stale_sessions {
            let Some(session) = ws.session(session_id) else {
                continue;
            };
            ws.update_session(session_id, |s| s.stale = true);
            let stale_ev = ws.bus.emit(
                DomainEvent::new(
                    EventType::ContextStale,
                    EventScope::feature(project_id, feature_id)
                        .with_agent(&session.agent_id)
                        .with_session(session_id),
                    serde_json::json!({
                        "sessionId": session_id,
                        "agent": session.agent_id,
                        "checkpoint": session.checkpoint.as_ref().and_then(|c| c.commit.clone()),
                    }),
                )
                .caused_by(&reconciled),
            );
            ws.conflicts
                .on_stale(&ws.bus, &stale_ev, session_id, &session.agent_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aiw::tools::ToolCall;

    fn call(tool: &str, action: &str, args: serde_json::Value) -> ToolCall {
        ToolCall::new(tool, action, args)
    }

    #[test]
    fn a_review_point_written_in_words_stops_the_call_it_is_about() {
        let rules = vec!["before any push".to_string()];
        assert_eq!(
            review_point(&call("git", "push", serde_json::json!({})), &rules).as_deref(),
            Some("before any push")
        );
        // The same rule, reached the other way round.
        assert!(review_point(
            &call(
                "terminal",
                "run",
                serde_json::json!({ "command": "git push origin main" })
            ),
            &rules
        )
        .is_some());
    }

    #[test]
    fn it_leaves_everything_else_alone() {
        let rules = vec!["before any push".to_string()];
        assert!(review_point(
            &call("files", "read", serde_json::json!({ "path": "a.txt" })),
            &rules
        )
        .is_none());
        assert!(review_point(
            &call("git", "commit", serde_json::json!({ "message": "wip" })),
            &rules
        )
        .is_none());
    }

    #[test]
    fn no_rules_stop_nothing() {
        assert!(review_point(&call("git", "push", serde_json::json!({})), &[]).is_none());
    }

    /// A rule made only of filler would match everything, which is worse than
    /// matching nothing: you would believe you had a review point and every
    /// call would stop.
    #[test]
    fn a_rule_with_no_words_in_it_matches_nothing() {
        let rules = vec!["before any".to_string(), "  ".to_string()];
        assert!(review_point(&call("git", "push", serde_json::json!({})), &rules).is_none());
    }

    /// A review point reads what a call does, not what it says about itself.
    ///
    /// Studio decided on an item ending "npm test green on a branch, no push",
    /// then tried to hand it to Smith. `delegate.start` carried that sentence
    /// as its `intent` and `memory.save` quoted it in `body`, and "before any
    /// push" stopped them both — a rule about pushing, firing on a promise not
    /// to push, on two calls that cannot push. Nothing was dispatched and the
    /// manager could not even leave itself the note.
    #[test]
    fn a_review_point_does_not_fire_on_a_sentence_about_the_act() {
        let rules = vec!["before any push".to_string()];

        let handover = call(
            "delegate",
            "start",
            serde_json::json!({
                "agent_id": "smith",
                "feature_id": "studio",
                "intent": "goals.js add/list/complete with tests. npm test green on a branch, no push."
            }),
        );
        assert!(
            review_point(&handover, &rules).is_none(),
            "a handover was stopped by a rule about pushing"
        );

        let note = call(
            "memory",
            "save",
            serde_json::json!({
                "title": "Next on the goal tracker",
                "body": "Smith builds goals.js on a branch. No push."
            }),
        );
        assert!(
            review_point(&note, &rules).is_none(),
            "a note is not an act"
        );

        // What the rule is for still stops: the act itself, and a command that
        // performs it.
        assert!(review_point(&call("git", "push", serde_json::json!({})), &rules).is_some());
        assert!(review_point(
            &call(
                "terminal",
                "run",
                serde_json::json!({ "command": "git push origin main" })
            ),
            &rules
        )
        .is_some());
    }

    /// Structured arguments are part of the act and keep matching — only prose
    /// is dropped. A rule narrowed until it stops nothing is the other failure.
    #[test]
    fn the_arguments_that_are_not_prose_still_count() {
        let rules = vec!["nothing under bucket".to_string()];
        assert!(review_point(
            &call(
                "files",
                "write",
                serde_json::json!({
                    "path": "bucket/devdeck.json",
                    "content": "anything at all"
                })
            ),
            &rules
        )
        .is_some());

        // And the same words, this time only in the file being written.
        assert!(
            review_point(
                &call(
                    "files",
                    "write",
                    serde_json::json!({ "path": "notes.md", "content": "the bucket is at 0.3.1" })
                ),
                &rules
            )
            .is_none(),
            "the contents of a file are not what the file write does"
        );
    }

    fn an_agent() -> super::super::state::AgentDef {
        super::super::state::AgentDef {
            id: "dev".into(),
            name: "Dev".into(),
            role: "developer".into(),
            provider: "mock".into(),
            model: "m".into(),
            system: "You implement work items.".into(),
            permissions: Default::default(),
            skills: vec![],
        }
    }

    /// A session started by a manager's clock says so; one started from a page
    /// does not invent a manager to have been started by.
    #[test]
    fn a_session_says_who_it_is_working_for_only_when_someone_asked() {
        let agent = an_agent();

        let alone = AgentRuntime::voice(&agent, None);
        assert_eq!(alone, "You implement work items.");

        let sent = AgentRuntime::voice(&agent, Some("Studio woke this. Its worker is Smith."));
        assert!(sent.contains("You implement work items."));
        assert!(
            sent.contains("Its worker is Smith."),
            "the manager's voice did not reach the prompt"
        );

        // Whitespace is nobody.
        assert_eq!(AgentRuntime::voice(&agent, Some("   ")), alone);
    }
}
