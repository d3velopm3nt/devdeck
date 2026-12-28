//! The end-to-end scenario, and the isolation guarantees around it.
//!
//! These run the *real* runtime, the real bus, the real `.devdeck` on a
//! temporary disk and a real git repo. Nothing is stubbed — the mock provider
//! is a provider, not a bypass. If these pass, the product works; if they are
//! made to pass by special-casing, they are worthless.

use std::path::PathBuf;
use std::sync::Arc;

use super::assistant::{ChatMessage, Colleague, Persona};
use super::commands::{run_demo, seed_demo};
use super::context::ContextService;
use super::events::now_iso;
use super::events::EventType;
use super::runtime::{AgentRuntime, StartAgentCommand};
use super::state::Workspace;
use super::tools::{ToolCall, TOOL_FILES};

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Self {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "devdeck-aiw-{tag}-{}-{}",
            std::process::id(),
            super::events::new_id("t")
        ));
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

fn ws() -> Arc<Workspace> {
    // A short approval window. Nothing here is watching for a prompt, so the
    // real one would just be dead time: it is the difference between a
    // 26-second suite and a six-minute one.
    let w = Arc::new(Workspace::with_approval_timeout(
        std::time::Duration::from_millis(200),
    ));
    // Same call the app makes at startup; without it the event-driven services
    // are never subscribed and half the behaviour under test cannot happen.
    Workspace::install_handlers(&w);
    w
}

fn saw(ws: &Arc<Workspace>, kind: EventType) -> bool {
    ws.bus.history(None, 5000).iter().any(|e| e.is(kind))
}

// ---------------------------------------------------------------------------
// The defining workflow
// ---------------------------------------------------------------------------

/// The acceptance chain, asserted as one *causal* chain rather than as loose
/// facts about the whole run.
///
/// Developer A changes a shared file → `file.changed` → reconciliation
/// requested → `context.reconciled` → `context.delta.detected` → Developer B's
/// checkpoint is outdated → `context.stale` → `conflict.detected`.
///
/// The ordering is checked inside a single correlation id, not across the whole
/// demo. Globally, the architect reconciles its decision long before Developer A
/// writes anything, so "first file.changed precedes first context.reconciled"
/// is false and would be a meaningless thing to assert anyway — it would pass on
/// coincidence. Following one correlation id proves the events actually caused
/// each other.
#[test]
fn the_event_chain_from_a_file_change_to_a_conflict_actually_happens() {
    let t = Tmp::new("chain");
    let w = ws();
    let result = run_demo(&w, t.0.clone()).expect("demo should run");

    let all = w.bus.history(Some("tyrex"), 5000);

    // The change at the heart of the scenario: Developer A editing the shared
    // interface.
    let file_ev = all
        .iter()
        .find(|e| {
            e.is(EventType::FileChanged)
                && e.payload.get("path").and_then(|v| v.as_str()) == Some("packages/sync/types.ts")
        })
        .unwrap_or_else(|| {
            panic!(
                "Developer A never wrote the shared interface.\nGot: {:#?}",
                all.iter().map(|e| e.kind.clone()).collect::<Vec<_>>()
            )
        });

    let correlation = file_ev
        .correlation_id
        .clone()
        .expect("a derived event must carry a correlation id");

    // Everything caused by that one operation, in order.
    let chain = w.bus.chain(&correlation);
    let names: Vec<String> = chain.iter().map(|e| e.kind.clone()).collect();
    let at = |k: EventType| names.iter().position(|s| s == k.as_str());

    for k in [
        EventType::FileChanged,
        EventType::ContextReconciliationRequested,
        EventType::ContextReconciled,
        EventType::ContextDeltaDetected,
        EventType::ContextStale,
        EventType::ConflictDetected,
    ] {
        assert!(
            at(k).is_some(),
            "'{}' is missing from the causal chain.\nChain: {names:#?}",
            k.as_str()
        );
    }

    let file = at(EventType::FileChanged).unwrap();
    let requested = at(EventType::ContextReconciliationRequested).unwrap();
    let reconciled = at(EventType::ContextReconciled).unwrap();
    let delta = at(EventType::ContextDeltaDetected).unwrap();
    let stale = at(EventType::ContextStale).unwrap();

    assert!(
        file < requested,
        "reconciliation is requested by the change"
    );
    assert!(requested < reconciled, "reconciliation follows its request");
    assert!(reconciled < delta, "the delta comes out of reconciliation");
    assert!(delta < stale, "staleness is decided from the delta");

    // The stale checkpoint must itself raise a conflict — that is the last link.
    let conflict_after_stale = names
        .iter()
        .skip(stale)
        .any(|k| k == EventType::ConflictDetected.as_str());
    assert!(
        conflict_after_stale,
        "the stale checkpoint should raise a conflict.\nChain: {names:#?}"
    );

    assert!(
        !result.conflicts.is_empty(),
        "the scenario is supposed to produce a conflict"
    );

    // And the whole run really did emit every link at least once.
    for k in [
        EventType::SessionStarted,
        EventType::WorkClaimed,
        EventType::ToolExecuted,
        EventType::GitCommitCreated,
        EventType::SessionCompleted,
    ] {
        assert!(saw(&w, k), "'{}' never happened", k.as_str());
    }
}

#[test]
fn the_stale_agent_is_the_one_that_depended_on_the_changed_symbol() {
    let t = Tmp::new("stale");
    let w = ws();
    run_demo(&w, t.0.clone()).unwrap();

    let stale: Vec<String> = w
        .sessions_for(Some("tyrex"))
        .into_iter()
        .filter(|s| s.stale)
        .map(|s| s.agent_id)
        .collect();

    assert!(
        stale.contains(&"dev-b".to_string()),
        "Developer B depends on SyncResult and should have gone stale; stale = {stale:?}"
    );
    assert!(
        !stale.contains(&"dev-a".to_string()),
        "the agent that made the change is not stale by its own change"
    );
}

#[test]
fn a_high_severity_component_conflict_names_both_sides() {
    let t = Tmp::new("conflict");
    let w = ws();
    run_demo(&w, t.0.clone()).unwrap();

    let conflicts = w.conflicts.list(Some("tyrex"), true);
    let component = conflicts
        .iter()
        .find(|c| c.kind == super::conflict::ConflictKind::Component)
        .unwrap_or_else(|| {
            panic!(
                "expected a shared-interface conflict, got: {:#?}",
                conflicts
                    .iter()
                    .map(|c| (&c.kind, &c.title))
                    .collect::<Vec<_>>()
            )
        });

    assert_eq!(component.severity, super::conflict::Severity::High);
    assert_eq!(
        component.left.agent_id, "dev-a",
        "the agent that changed it"
    );
    assert_eq!(
        component.right.agent_id, "dev-b",
        "the agent that depends on it"
    );
    assert!(component.left.detail.contains("SyncResult"));
}

// ---------------------------------------------------------------------------
// Isolation
// ---------------------------------------------------------------------------

#[test]
fn one_projects_context_never_reaches_another() {
    let t = Tmp::new("projiso");
    let (tyrex, assetx) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex.clone());
    w.register_project("assetx", "AssetX", assetx.clone(), assetx.clone());

    let tyrex_ctx = ContextService::assemble(
        &super::deck::Deck::new(&tyrex),
        &tyrex,
        "tyrex",
        "offline-synchronisation",
        None,
        &[],
    )
    .unwrap();
    let prompt = tyrex_ctx.to_prompt();

    assert!(
        !prompt.contains("AssetX"),
        "AssetX content leaked into a TyreX prompt:\n{prompt}"
    );
    assert!(
        !prompt.contains("asset"),
        "AssetX vocabulary leaked into a TyreX prompt:\n{prompt}"
    );
    assert!(prompt.contains("offline"), "TyreX's own context is missing");
}

#[test]
fn one_features_context_never_reaches_another() {
    let t = Tmp::new("featiso");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let deck = super::deck::Deck::new(tyrex);
    deck.save_feature_context(
        "gate-tracking",
        "## Goal\n\nRFID gate reads — GateTracking private marker.\n",
        None,
    )
    .unwrap();

    let ctx = ContextService::assemble(
        &deck,
        &deck.root,
        "tyrex",
        "offline-synchronisation",
        None,
        &[],
    )
    .unwrap();
    let prompt = ctx.to_prompt();

    assert!(
        !prompt.contains("GateTracking private marker"),
        "a sibling feature's context leaked in:\n{prompt}"
    );
    // But its existence is disclosed, so the exclusion is visible rather than
    // silent — that's what the inspector shows.
    let excluded = ctx.section("other-features").expect("siblings are named");
    assert!(excluded.body.contains("gate-tracking"));
}

#[test]
fn events_sessions_and_conflicts_are_scoped_per_project() {
    let t = Tmp::new("evtiso");
    let w = ws();
    run_demo(&w, t.0.clone()).unwrap();

    for ev in w.bus.history(Some("tyrex"), 5000) {
        assert_eq!(
            ev.scope.project_id.as_deref(),
            Some("tyrex"),
            "an AssetX event appeared in TyreX's feed: {ev:?}"
        );
    }
    assert!(
        !w.bus.history(Some("assetx"), 5000).is_empty(),
        "AssetX ran, so it must have events of its own"
    );
    assert!(
        w.sessions_for(Some("assetx"))
            .iter()
            .all(|s| s.project_id == "assetx"),
        "session scoping leaked"
    );
    assert!(
        w.conflicts
            .list(Some("assetx"), true)
            .iter()
            .all(|c| c.project_id == "assetx"),
        "conflict scoping leaked"
    );
}

// ---------------------------------------------------------------------------
// Runtime guarantees
// ---------------------------------------------------------------------------

#[test]
fn a_mock_agent_goes_through_the_same_runtime_as_a_real_one() {
    let t = Tmp::new("runtime");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);

    let outcome = AgentRuntime::run(
        &w,
        &StartAgentCommand {
            project_id: "tyrex".into(),
            feature_id: "offline-synchronisation".into(),
            agent_id: "dev-a".into(),
            work_item_id: Some("wi-conflict".into()),
            intent: Some("Implement conflict resolution".into()),
            areas: vec!["packages/sync".into()],
            depends_on: vec![],
            unattended: false,
            stop_at: Vec::new(),
            on_behalf_of: None,
        },
    )
    .unwrap();

    // The full lifecycle, not a shortcut through it.
    assert_eq!(outcome.status, "Completed");
    assert!(outcome.turns > 0);
    assert!(outcome.context_tokens > 0, "context was actually assembled");
    assert!(saw(&w, EventType::SessionStarted));
    assert!(saw(&w, EventType::SessionCheckpointed));
    assert!(saw(&w, EventType::WorkClaimed));
    assert!(saw(&w, EventType::ToolExecuted));
    assert!(saw(&w, EventType::WorkUpdated));
    assert!(saw(&w, EventType::SessionCompleted));

    let session = w.sessions_for(Some("tyrex")).into_iter().next().unwrap();
    assert!(
        session.checkpoint.is_some(),
        "a session must record the commit it started from"
    );
    assert!(
        !session.transcript.is_empty(),
        "the session recorded nothing"
    );
}

#[test]
fn a_work_item_waits_for_review_in_devdeck_not_just_in_memory() {
    let t = Tmp::new("durable");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex.clone());

    AgentRuntime::run(
        &w,
        &StartAgentCommand {
            project_id: "tyrex".into(),
            feature_id: "offline-synchronisation".into(),
            agent_id: "dev-a".into(),
            work_item_id: Some("wi-conflict".into()),
            intent: None,
            areas: vec![],
            depends_on: vec![],
            unattended: false,
            stop_at: Vec::new(),
            on_behalf_of: None,
        },
    )
    .unwrap();

    // Read it back off disk with a fresh Deck — in-memory state is not the
    // source of truth, and this is the test that proves it.
    let deck = super::deck::Deck::new(tyrex);
    let item = deck
        .work("offline-synchronisation")
        .unwrap()
        .meta
        .items
        .into_iter()
        .find(|i| i.id == "wi-conflict")
        .unwrap();
    assert_eq!(item.status, "needs-review");
    assert_eq!(item.assignee.as_deref(), Some("dev-a"));
}

#[test]
fn the_architects_decision_is_written_to_devdeck_and_reaches_later_context() {
    let t = Tmp::new("decision");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex.clone());

    AgentRuntime::run(
        &w,
        &StartAgentCommand {
            project_id: "tyrex".into(),
            feature_id: "offline-synchronisation".into(),
            agent_id: "architect".into(),
            work_item_id: None,
            intent: Some("Define the sync architecture".into()),
            areas: vec![],
            depends_on: vec![],
            unattended: false,
            stop_at: Vec::new(),
            on_behalf_of: None,
        },
    )
    .unwrap();

    let deck = super::deck::Deck::new(tyrex);
    let decisions = deck.decisions(Some("offline-synchronisation"));
    assert!(
        decisions
            .iter()
            .any(|d| d.meta.title.contains("Server-authoritative")),
        "the architect's decision was not persisted"
    );

    // And a later agent actually receives it.
    let ctx = ContextService::assemble(
        &deck,
        &deck.root,
        "tyrex",
        "offline-synchronisation",
        None,
        &[],
    )
    .unwrap();
    assert!(
        ctx.to_prompt().contains("Server-authoritative"),
        "a recorded decision must reach the next agent's context"
    );
}

#[test]
fn qa_runs_the_configured_tests_and_the_result_is_recorded() {
    let t = Tmp::new("qa");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);

    AgentRuntime::run(
        &w,
        &StartAgentCommand {
            project_id: "tyrex".into(),
            feature_id: "offline-synchronisation".into(),
            agent_id: "qa".into(),
            work_item_id: Some("wi-tests".into()),
            intent: Some("Verify synchronisation".into()),
            areas: vec![],
            depends_on: vec![],
            unattended: false,
            stop_at: Vec::new(),
            on_behalf_of: None,
        },
    )
    .unwrap();

    let runs = w.test_runs(Some("tyrex"));
    assert_eq!(runs.len(), 1, "QA should have recorded exactly one run");
    assert!(runs[0].passed, "the seeded test command exits 0");
    assert!(
        runs[0].output.contains("2 passed"),
        "the recorded output must be the command's real output, got: {}",
        runs[0].output
    );
    assert!(saw(&w, EventType::TestCompleted));
    assert!(saw(&w, EventType::ProcessStarted) || saw(&w, EventType::ToolExecuted));
}

#[test]
fn qa_cannot_edit_the_code_it_is_testing() {
    let t = Tmp::new("qaperms");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    let p = w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex.clone());

    // QA is read-only on files by definition; prove the runtime honours it.
    let r = p.tools.execute(
        &w.bus,
        "qa",
        &super::events::EventScope::feature("tyrex", "offline-synchronisation"),
        &ToolCall::new(
            TOOL_FILES,
            "write",
            serde_json::json!({ "path": "packages/sync/types.ts", "content": "sabotage" }),
        ),
        None,
    );

    assert!(!r.ok, "QA must not be able to write application code");
    assert!(
        !tyrex.join("packages/sync/types.ts").exists(),
        "a denied write still reached the disk"
    );
}

#[test]
fn a_permission_change_takes_effect_immediately() {
    let t = Tmp::new("permchange");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex.clone());

    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation");
    let call = ToolCall::new(
        TOOL_FILES,
        "write",
        serde_json::json!({ "path": "note.txt", "content": "allowed now" }),
    );

    let before = w.project("tyrex").unwrap();
    assert!(
        !before.tools.execute(&w.bus, "qa", &scope, &call, None).ok,
        "QA starts read-only"
    );

    w.set_permission("qa", "files", "full").unwrap();

    // A stale ToolService snapshot would make this silently keep failing.
    let after = w.project("tyrex").unwrap();
    assert!(
        after.tools.execute(&w.bus, "qa", &scope, &call, None).ok,
        "a permission change must reach the live tool service"
    );
    assert!(tyrex.join("note.txt").exists());
}

#[test]
fn durable_state_survives_wiping_everything_in_memory() {
    let t = Tmp::new("survives");
    let w = ws();
    let result = run_demo(&w, t.0.clone()).unwrap();
    let tyrex = PathBuf::from(&result.tyrex_root);

    // Everything ephemeral goes.
    w.reset_runtime_state();
    assert!(w.sessions_for(None).is_empty());
    assert!(w.bus.history(None, 100).is_empty());

    // Everything durable is still on disk, readable by a fresh Deck.
    let deck = super::deck::Deck::new(tyrex);
    assert!(
        deck.exists(),
        ".devdeck is the source of truth and must survive"
    );
    assert!(deck
        .feature_slugs()
        .contains(&"offline-synchronisation".to_string()));
    assert!(
        deck.decisions(Some("offline-synchronisation"))
            .iter()
            .any(|d| d.meta.title.contains("Server-authoritative")),
        "decisions are durable"
    );
    assert!(
        !deck.sessions("offline-synchronisation").is_empty(),
        "session summaries are durable"
    );
}

#[test]
fn the_activity_feed_is_derived_from_events_not_authored() {
    let t = Tmp::new("activity");
    let w = ws();
    run_demo(&w, t.0.clone()).unwrap();

    let feed = w.bus.history(Some("tyrex"), 500);
    assert!(
        feed.len() > 20,
        "a full scenario should produce a real feed"
    );

    // Every entry is a real domain event with a real category — nothing in the
    // feed is display-only filler.
    for e in &feed {
        assert!(!e.kind.is_empty());
        assert!(!e.category.is_empty());
        assert!(!e.timestamp.is_empty());
    }
    let categories: std::collections::HashSet<&str> =
        feed.iter().map(|e| e.category.as_str()).collect();
    for expected in ["Agent", "Task", "Tool", "Context", "Conflict", "Session"] {
        assert!(
            categories.contains(expected),
            "no '{expected}' events in the feed; got {categories:?}"
        );
    }
}

#[test]
fn a_correlation_id_follows_one_operation_end_to_end() {
    let t = Tmp::new("correlation");
    let w = ws();
    run_demo(&w, t.0.clone()).unwrap();

    // Take the file change that started the interesting chain and walk it.
    let file_ev = w
        .bus
        .history(Some("tyrex"), 5000)
        .into_iter()
        .find(|e| e.is(EventType::FileChanged))
        .expect("the scenario writes a file");
    let correlation = file_ev
        .correlation_id
        .clone()
        .expect("a derived event must carry a correlation id");

    let chain = w.bus.chain(&correlation);
    assert!(
        chain.len() > 3,
        "one operation should span several events, got {}",
        chain.len()
    );
    assert!(
        chain.iter().all(
            |e| e.correlation_id.as_deref() == Some(correlation.as_str()) || e.id == correlation
        ),
        "the chain contains an unrelated event"
    );
}

#[test]
fn the_demo_is_repeatable() {
    // Two clean runs must produce the same shape. A scenario that only works
    // the first time is a fixture, not a test.
    let mut shapes = Vec::new();
    for i in 0..2 {
        let t = Tmp::new(&format!("repeat{i}"));
        let w = ws();
        let r = run_demo(&w, t.0.clone()).unwrap();
        shapes.push((
            r.outcomes.len(),
            r.outcomes
                .iter()
                .filter(|o| o.status == "Completed")
                .count(),
            w.conflicts.list(Some("tyrex"), true).len(),
            w.sessions_for(Some("tyrex"))
                .iter()
                .filter(|s| s.stale)
                .count(),
        ));
    }
    assert_eq!(shapes[0], shapes[1], "the scenario is not deterministic");
}

#[test]
fn a_second_writer_to_the_same_file_is_caught_through_the_event_bus() {
    // Not a direct call into the conflict service: this proves the subscriber
    // is wired, which is the difference between conflict detection working in
    // the product and only working in its unit tests.
    let t = Tmp::new("filebus");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    let p = w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation");

    let call = ToolCall::new(
        TOOL_FILES,
        "write",
        serde_json::json!({ "path": "shared.ts", "content": "one" }),
    );
    p.tools.execute(&w.bus, "dev-a", &scope, &call, None);
    p.tools.execute(&w.bus, "dev-b", &scope, &call, None);

    let conflicts = w.conflicts.list(Some("tyrex"), true);
    assert!(
        conflicts
            .iter()
            .any(|c| c.kind == super::conflict::ConflictKind::File),
        "two agents wrote shared.ts and no file conflict was raised: {:#?}",
        conflicts
            .iter()
            .map(|c| (&c.kind, &c.title))
            .collect::<Vec<_>>()
    );
}

#[test]
fn configuring_a_real_provider_changes_nothing_but_the_provider_layer() {
    let t = Tmp::new("provider");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);

    w.configure_provider(super::state::ProviderConfig {
        kind: "openai-compatible".into(),
        name: "NVIDIA".into(),
        base_url: "https://integrate.api.nvidia.com/v1".into(),
        model: "meta/llama-3.1-70b-instruct".into(),
        ..Default::default()
    })
    .unwrap();

    let listed = w.providers.lock().unwrap().list();
    assert!(
        listed.iter().any(|(id, _, _)| id == "mock"),
        "mock stays available"
    );
    assert!(
        listed.iter().any(|(_, name, _)| name == "NVIDIA"),
        "the configured provider is registered: {listed:?}"
    );

    // And the mock scenario still runs identically — the seam held.
    let outcome = AgentRuntime::run(
        &w,
        &StartAgentCommand {
            project_id: "tyrex".into(),
            feature_id: "offline-synchronisation".into(),
            agent_id: "dev-a".into(),
            work_item_id: Some("wi-conflict".into()),
            intent: None,
            areas: vec![],
            depends_on: vec![],
            unattended: false,
            stop_at: Vec::new(),
            on_behalf_of: None,
        },
    )
    .unwrap();
    assert_eq!(outcome.status, "Completed");
}

// ---------------------------------------------------------------------------
// Approvals
//
// `Permission::Approval` used to mean "refused", which was honest but useless:
// with nothing able to say yes, the only way to let an agent do real work was
// `Full`, and a permission level nobody can satisfy is one nobody uses. These
// run the real broker on the real workspace, with a second thread standing in
// for the person at the keyboard.
// ---------------------------------------------------------------------------

/// Wait for the agent to actually be blocked, rather than assuming it got there.
/// Returns the request so a test can assert on what the human was shown.
fn wait_for_prompt(w: &Arc<Workspace>) -> super::approval::ApprovalRequest {
    for _ in 0..600 {
        if let Some(r) = w.pending_approvals().into_iter().next() {
            return r;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no approval was ever requested — the agent was not blocked");
}

fn approval_fixture() -> (Tmp, Arc<Workspace>, PathBuf, ToolCall) {
    let t = Tmp::new("approve");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    // Long enough for the answering thread to get there, short enough that a
    // broken answer path fails the test rather than stalling the suite.
    let w = Arc::new(Workspace::with_approval_timeout(
        std::time::Duration::from_secs(15),
    ));
    Workspace::install_handlers(&w);
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex.clone());
    w.set_permission("qa", "files", "approval").unwrap();
    let call = ToolCall::new(
        TOOL_FILES,
        "write",
        serde_json::json!({ "path": "approved.txt", "content": "a human said yes" }),
    );
    (t, w, tyrex, call)
}

#[test]
fn an_approval_blocks_until_a_human_answers_and_then_the_tool_runs() {
    let (_t, w, tyrex, call) = approval_fixture();
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation");

    let human = {
        let w = w.clone();
        std::thread::spawn(move || {
            let req = wait_for_prompt(&w);
            // What the person is asked has to be legible on its own. A prompt
            // showing raw JSON gets rubber-stamped, which is the same as having
            // no approval at all.
            assert_eq!(req.summary, "write approved.txt");
            assert_eq!(req.agent_id, "qa");
            assert_eq!(req.project_id.as_deref(), Some("tyrex"));
            w.resolve_approval(&req.id, super::approval::Decision::Allow)
                .expect("the waiter should still be there");
        })
    };

    let p = w.project("tyrex").unwrap();
    let r = p.tools.execute(&w.bus, "qa", &scope, &call, None);
    human.join().unwrap();

    assert!(r.ok, "an approved call runs: {:?}", r.error);
    assert!(
        tyrex.join("approved.txt").exists(),
        "and it really wrote the file"
    );
    assert!(saw(&w, EventType::ToolApprovalRequested));
    assert!(saw(&w, EventType::ToolApprovalResolved));
    assert!(w.pending_approvals().is_empty(), "the queue is left clean");
}

#[test]
fn a_denial_stops_the_write_from_ever_happening() {
    let (_t, w, tyrex, call) = approval_fixture();
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation");

    let human = {
        let w = w.clone();
        std::thread::spawn(move || {
            let req = wait_for_prompt(&w);
            w.resolve_approval(&req.id, super::approval::Decision::Deny)
                .unwrap();
        })
    };

    let p = w.project("tyrex").unwrap();
    let r = p.tools.execute(&w.bus, "qa", &scope, &call, None);
    human.join().unwrap();

    assert!(!r.ok, "a refused call must not run");
    assert!(
        !tyrex.join("approved.txt").exists(),
        "a denial has to happen before the side effect, not after it"
    );
    // The agent is told a person said no, not that the tool is broken —
    // otherwise it retries a decision that was already made.
    let why = r.error.unwrap();
    assert!(
        why.contains("refused by a human"),
        "unhelpful reason: {why}"
    );
}

/// The point of "always" — otherwise you answer the same question every turn
/// and start reaching for `Full` just to make it stop.
///
/// This test used to assert the opposite of what it asserts now, and the change
/// is the whole reason standing grants exist. "Always" wrote
/// `set_permission(tool, "full")`, so a yes to writing `approved.txt` was also a
/// yes to writing *anything*, on every project, for ever — and this test proved
/// it by writing a second, unrelated file without a prompt. It now writes a
/// bounded grant for that one call instead: the same call goes through, and the
/// different one still asks.
#[test]
fn always_allow_covers_that_call_and_only_that_call() {
    let (_t, w, tyrex, call) = approval_fixture();
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation");

    let human = {
        let w = w.clone();
        std::thread::spawn(move || {
            let req = wait_for_prompt(&w);
            w.resolve_approval(&req.id, super::approval::Decision::AllowAlways)
                .unwrap();
        })
    };
    let first = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &call, None);
    human.join().unwrap();
    assert!(first.ok, "the answered call runs: {:?}", first.error);

    // The level did not move. That is the fix: "always" is now a narrow
    // standing grant, not a promotion to Full.
    assert_eq!(
        w.permission_matrix().get("qa", TOOL_FILES),
        super::tools::Permission::Approval,
        "saying always must not widen the tool"
    );

    // The same call again: nobody is listening, so if it asked it would sit for
    // the full timeout and be refused. Speed is the assertion.
    let started = std::time::Instant::now();
    let again = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &call, None);
    assert!(again.ok, "the same call is covered: {:?}", again.error);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "it asked again — the grant did not stick"
    );

    // A *different* file still asks. Someone has to be there to say no, or this
    // would block for the whole timeout.
    let other = ToolCall::new(
        TOOL_FILES,
        "write",
        serde_json::json!({ "path": "again.txt", "content": "not what you agreed to" }),
    );
    let human = {
        let w = w.clone();
        std::thread::spawn(move || {
            let req = wait_for_prompt(&w);
            assert!(
                req.summary.contains("again.txt"),
                "it asked about the right thing: {}",
                req.summary
            );
            w.resolve_approval(&req.id, super::approval::Decision::Deny)
                .unwrap();
        })
    };
    let second = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &other, None);
    human.join().unwrap();

    assert!(
        !second.ok,
        "a grant for one file is not a grant for another"
    );
    assert!(
        !tyrex.join("again.txt").exists(),
        "and nothing was written before the refusal"
    );
    assert!(
        tyrex.join("approved.txt").exists(),
        "the granted one did run"
    );
}

/// A grant is spent, and when it runs out the question comes back.
#[test]
fn a_standing_grant_runs_out() {
    let (_t, w, _tyrex, call) = approval_fixture();
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation");

    // One use, so the second call has to ask again.
    let grant = super::grants::Grant {
        agent_id: "qa".into(),
        tool: TOOL_FILES.into(),
        action: "write".into(),
        scope: super::grants::Scope::Exact("approved.txt".into()),
        project_id: "tyrex".into(),
        expires_at: (chrono::Utc::now() + chrono::Duration::days(1)).to_rfc3339(),
        max_uses: 1,
        ..Default::default()
    };
    w.grants().add(grant, super::tools::Access::Write).unwrap();

    let first = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &call, None);
    assert!(first.ok, "the grant covered it: {:?}", first.error);

    let human = {
        let w = w.clone();
        std::thread::spawn(move || {
            let req = wait_for_prompt(&w);
            w.resolve_approval(&req.id, super::approval::Decision::Deny)
                .unwrap();
        })
    };
    let second = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &call, None);
    human.join().unwrap();
    assert!(!second.ok, "one use meant one");
}

/// The property the whole design rests on: a grant refines `Approval` and can
/// never override a level that was not going to ask.
#[test]
fn a_grant_cannot_reach_past_a_revoked_tool() {
    let (_t, w, tyrex, call) = approval_fixture();
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation");

    w.grants()
        .add(
            super::grants::Grant {
                agent_id: "qa".into(),
                tool: TOOL_FILES.into(),
                action: "write".into(),
                scope: super::grants::Scope::Exact("approved.txt".into()),
                project_id: "tyrex".into(),
                expires_at: (chrono::Utc::now() + chrono::Duration::days(1)).to_rfc3339(),
                max_uses: 20,
                ..Default::default()
            },
            super::tools::Access::Write,
        )
        .unwrap();

    // Take the tool away without touching the grant.
    w.set_permission("qa", TOOL_FILES, "none").unwrap();

    let r = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &call, None);

    assert!(!r.ok, "revoking the tool has to be a complete answer");
    assert!(!tyrex.join("approved.txt").exists());
    assert!(
        r.error.unwrap().contains("denied"),
        "and it reads as denied, not as a grant that failed"
    );
}

/// The mirror image: "always deny" has to revoke, not just refuse once.
#[test]
fn always_deny_revokes_the_tool_rather_than_refusing_one_call() {
    let (_t, w, _tyrex, call) = approval_fixture();
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation");

    let human = {
        let w = w.clone();
        std::thread::spawn(move || {
            let req = wait_for_prompt(&w);
            w.resolve_approval(&req.id, super::approval::Decision::DenyAlways)
                .unwrap();
        })
    };
    let first = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &call, None);
    human.join().unwrap();
    assert!(!first.ok);

    let started = std::time::Instant::now();
    let second = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &call, None);
    assert!(!second.ok, "the tool is gone, not merely refused once");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "a revoked tool must fail outright rather than prompt again"
    );
}

/// A model that is never offered an approvable action can never trigger the
/// prompt, so the two halves have to agree.
#[test]
fn an_approvable_action_is_offered_to_the_model() {
    let w = ws();
    w.set_permission("qa", "files", "approval").unwrap();
    let defs = super::tools::definitions_for("qa", &w.permission_matrix());
    let write = defs
        .iter()
        .find(|d| d.name == "files_write")
        .expect("an action a human can approve is a callable one");
    assert!(write.description.contains("requires human approval"));
}

// ---------------------------------------------------------------------------
// The orchestrator
//
// One assistant you talk to, which hands real work to the specialists. These
// run the real conversation store, the real permission gate and the real
// runtime — the mock is a provider, not a bypass.
// ---------------------------------------------------------------------------

use super::assistant::{Assistant, ChatEvent, Conversations, Speaker, ASSISTANT_ID};
use super::personal::PersonalStore;

/// Nobody is watching. Correctness must not depend on a listener.
fn quiet(_: ChatEvent) {}

fn convs(t: &Tmp) -> Conversations {
    // A temp root, not the real one: a test must never write into the user's
    // actual conversation history.
    let s = PersonalStore::at(t.0.join("personal"));
    s.ensure().unwrap();
    Conversations::new(s)
}

// ---------------------------------------------------------------------------
// Threads: the feature is the room
// ---------------------------------------------------------------------------

/// The feature gains a thread; it does not gain a second object.
///
/// One conversation per (project, feature), found rather than made twice —
/// otherwise two people opening the same feature would be talking in two
/// rooms that look identical and share nothing.
#[test]
fn a_feature_has_exactly_one_thread_however_often_it_is_opened() {
    let t = Tmp::new("featthread");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);

    let a = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();
    let b = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();
    assert_eq!(a.id, b.id, "the room is found, not made again");
    assert_eq!(a.feature.as_deref(), Some("offline-synchronisation"));

    // A different feature in the same project is a different room.
    let other = c.for_feature("tyrex", "reporting", "Reporting").unwrap();
    assert_ne!(other.id, a.id);
}

/// Being in a thread is free. A mention adds a participant and nothing else —
/// no claim moves, no session starts, nobody is asked for permission.
#[test]
fn a_mention_pulls_someone_in_and_moves_no_work() {
    let t = Tmp::new("mention");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    let reply = Assistant::send(&w, &c, &conv.id, "@qa what did the suite say?", &quiet).unwrap();
    assert!(reply.delegated.is_empty(), "a mention is not a delegation");

    let saved = c.load(&conv.id).unwrap();
    assert!(
        saved.participants.iter().any(|p| p == "qa"),
        "qa should be in the thread: {:?}",
        saved.participants
    );
    assert!(
        saved
            .messages
            .iter()
            .any(|m| m.tool.as_deref() == Some("pulled-in") && m.by.as_deref() == Some("qa")),
        "the thread records who was pulled in"
    );
    assert!(
        w.claims_for(Some("tyrex"), true).is_empty(),
        "nothing was claimed by talking"
    );
}

/// Handing work over is a claim transfer, so it goes through the delegate gate.
/// With the tool revoked, the claim does not move and the thread says so.
#[test]
fn handing_work_over_is_refused_when_the_speaker_may_not_delegate() {
    let t = Tmp::new("handover-denied");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    w.set_permission(ASSISTANT_ID, super::tools::TOOL_DELEGATE, "none")
        .unwrap();
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    Assistant::send(&w, &c, &conv.id, "@dev-a take \"Sync status UI\"", &quiet).unwrap();

    let saved = c.load(&conv.id).unwrap();
    let note = saved
        .messages
        .iter()
        .find(|m| m.tool.as_deref() == Some("handover"))
        .expect("the attempt is recorded either way");
    assert_eq!(
        note.ok,
        Some(false),
        "it must not have moved: {}",
        note.text
    );
    assert!(note.text.contains("gate"), "and it says why: {}", note.text);
    assert!(w.claims_for(Some("tyrex"), true).is_empty());
}

/// The same message, with the gate open: the claim moves, the work item is
/// marked in the deck, and the session that starts reports back into the
/// thread it came from.
#[test]
fn handing_work_over_moves_the_claim_and_the_agent_reports_back() {
    let t = Tmp::new("handover");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    let reply =
        Assistant::send(&w, &c, &conv.id, "@dev-a take \"Sync status UI\"", &quiet).unwrap();
    assert_eq!(reply.delegated.len(), 1, "a session started: {reply:?}");

    let saved = c.load(&conv.id).unwrap();
    let note = saved
        .messages
        .iter()
        .find(|m| m.tool.as_deref() == Some("handover"))
        .expect("the transfer is recorded");
    assert_eq!(note.ok, Some(true), "{}", note.text);
    assert!(note.text.contains("Sync status UI"), "{}", note.text);
    assert_eq!(note.by.as_deref(), Some("dev-a"), "it names who has it now");

    // The claim is real, and it is on the work item that was named.
    let held = w.claims_for(Some("tyrex"), false);
    assert!(
        held.iter()
            .any(|c| c.agent_id == "dev-a" && c.work_item_id.as_deref() == Some("wi-ui")),
        "the claim names the item: {held:?}"
    );

    // And the session posts one receipt into this thread when it ends.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let receipt = loop {
        let now = c.load(&conv.id).unwrap();
        if let Some(m) = now
            .messages
            .iter()
            .find(|m| m.tool.as_deref() == Some("session"))
            .cloned()
        {
            break m;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the agent never reported back into the thread"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    assert_eq!(receipt.by.as_deref(), Some("dev-a"));
    assert!(
        receipt.text.contains("turn") && receipt.text.contains("refused"),
        "the receipt says what ran and what it could not do: {}",
        receipt.text
    );
}

/// A bot with no agent has an id the permission matrix has never heard of, so
/// it can talk in a room and cannot move anyone's work. That is the whole
/// safety property of "being in a thread is free", asserted rather than
/// assumed.
#[test]
fn a_bot_with_no_agent_can_talk_in_a_room_but_cannot_move_work() {
    let t = Tmp::new("botvoice");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    // Exactly what `bots::persona` builds for a bot that names no agent: an
    // unknown id, running on the assistant's provider.
    let voice = Persona {
        manager_handle: None,
        agent_id: "bot:99".into(),
        runs_as: ASSISTANT_ID.into(),
        name: "TyreX bot".into(),
        system: "You manage TyreX.".into(),
        may_delegate_to: None,
        plan: None,
        hand_on_to: Vec::new(),
        manages_with: Vec::new(),
        home: None,
        talk_only: false,
    };
    Assistant::send_as(
        &w,
        &c,
        &conv.id,
        "@dev-a take \"Sync status UI\"",
        &quiet,
        &voice,
    )
    .unwrap();

    let saved = c.load(&conv.id).unwrap();
    let note = saved
        .messages
        .iter()
        .find(|m| m.tool.as_deref() == Some("handover"))
        .expect("the attempt is recorded");
    assert_eq!(note.ok, Some(false), "{}", note.text);
    assert!(w.claims_for(Some("tyrex"), true).is_empty());
    // It still said something — talking is what it can do.
    assert!(saved
        .messages
        .iter()
        .any(|m| m.by.as_deref() == Some("bot:99")));
}

/// Switching a context part off takes it out of what is sent.
///
/// The panel and the turn call the same function, which is the whole point:
/// a breakdown that describes a different assembly than the one that ran is
/// worse than none, because it is believed.
#[test]
fn a_context_part_switched_off_is_not_sent() {
    let t = Tmp::new("ctx-off");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    let before = Assistant::context(&w, &c, &c.load(&conv.id).unwrap());
    assert!(
        before.contains("Project in focus"),
        "the project part is there to begin with: {before}"
    );
    let parts = Assistant::context_parts(&w, &c, &c.load(&conv.id).unwrap());
    assert!(
        parts
            .iter()
            .any(|p| p.key == "project" && p.on && p.tokens > 0),
        "and the breakdown names it: {parts:?}"
    );

    c.update_meta(&conv.id, |m| m.context_off.push("project".into()))
        .unwrap();

    let after = Assistant::context(&w, &c, &c.load(&conv.id).unwrap());
    assert!(
        !after.contains("Project in focus"),
        "switched off means not sent: {after}"
    );
    let parts = Assistant::context_parts(&w, &c, &c.load(&conv.id).unwrap());
    assert!(
        parts.iter().any(|p| p.key == "project" && !p.on),
        "and it is still listed, as off — removing it from the panel too would \
         leave no way to put it back: {parts:?}"
    );
}

/// An edited part is sent as written. Assembly is a starting point.
#[test]
fn an_edited_context_part_is_sent_as_written() {
    let t = Tmp::new("ctx-edit");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    c.update_meta(&conv.id, |m| {
        m.context_edits.insert(
            "project".into(),
            "## Only this\n\nNothing else matters here.".into(),
        );
    })
    .unwrap();

    let sent = Assistant::context(&w, &c, &c.load(&conv.id).unwrap());
    assert!(sent.contains("Nothing else matters here."), "{sent}");
    assert!(
        !sent.contains("Features:"),
        "the edit replaces the assembly rather than joining it: {sent}"
    );
    let parts = Assistant::context_parts(&w, &c, &c.load(&conv.id).unwrap());
    assert!(
        parts.iter().any(|p| p.key == "project" && p.edited),
        "and it is marked as yours: {parts:?}"
    );
}

/// A tool switched off in a room is not offered there — and is still governed
/// by the matrix everywhere, which this cannot widen.
#[test]
fn a_tool_switched_off_is_not_offered_in_that_room() {
    let t = Tmp::new("tools-off");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    let persona = Persona::assistant("You coordinate.");
    let before = Assistant::context_view(&w, &c, &conv.id, &persona).unwrap();
    assert!(
        before.tools.iter().any(|t| t.id == "files" && t.on),
        "files is on to begin with: {:?}",
        before.tools
    );
    assert!(before.tool_tokens > 0, "offering a tool costs prompt");

    c.update_meta(&conv.id, |m| m.tools_off.push("files".into()))
        .unwrap();
    let after = Assistant::context_view(&w, &c, &conv.id, &persona).unwrap();
    assert!(
        after.tools.iter().any(|t| t.id == "files" && !t.on),
        "listed, and off: {:?}",
        after.tools
    );
    assert!(
        after.tool_tokens < before.tool_tokens,
        "and the turn is cheaper for it: {} then {}",
        before.tool_tokens,
        after.tool_tokens
    );
}

/// A turn that fails still says it stopped.
///
/// The pill beside a name reads "thinking…" until a `Turn { done }` arrives,
/// and a provider that timed out used to return early past the only place
/// that sent one — so the interface showed an agent thinking for as long as
/// the app stayed open, about a call that had failed two minutes earlier.
#[test]
fn a_failed_turn_still_reports_that_it_ended() {
    /// Stands in for the real failure: a provider that takes the request and
    /// returns an error, after the turn has already been announced.
    struct AlwaysFails;
    impl super::provider::LLMProvider for AlwaysFails {
        fn id(&self) -> &str {
            "boom"
        }
        fn name(&self) -> &str {
            "Always fails"
        }
        fn list_models(&self) -> Vec<super::provider::ModelInfo> {
            vec![super::provider::ModelInfo {
                id: "boom-1".into(),
                name: "boom-1".into(),
                ..Default::default()
            }]
        }
        fn run(
            &self,
            _request: &super::provider::AgentRequest,
        ) -> Result<super::provider::AgentResponse, String> {
            Err("the endpoint did not answer within 120s".into())
        }
        fn health(&self) -> super::provider::ProviderHealth {
            super::provider::ProviderHealth {
                ok: true,
                configured: true,
                detail: "always fails, on purpose".into(),
            }
        }
    }

    let t = Tmp::new("turn-ends");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    w.providers.lock().unwrap().register(Box::new(AlwaysFails));
    w.set_agent_provider("dev-a", "boom", "boom-1").unwrap();

    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    let voice = Persona {
        manager_handle: None,
        agent_id: "dev-a".into(),
        runs_as: "dev-a".into(),
        name: "Developer A".into(),
        system: "You implement work items.".into(),
        may_delegate_to: None,
        plan: None,
        hand_on_to: Vec::new(),
        manages_with: Vec::new(),
        home: None,
        talk_only: false,
    };

    let seen = std::sync::Mutex::new(Vec::<(String, bool)>::new());
    let sink = |e: crate::aiw::assistant::ChatEvent| {
        if let crate::aiw::assistant::ChatEvent::Turn { by, done, .. } = e {
            seen.lock().unwrap().push((by, done));
        }
    };
    let out = Assistant::send_as(&w, &c, &conv.id, "are you there?", &sink, &voice);
    assert!(out.is_err(), "the turn must actually fail: {out:?}");

    let turns = seen.lock().unwrap().clone();
    assert!(
        turns.iter().any(|(_, done)| !*done),
        "it started: {turns:?}"
    );
    assert!(
        turns.iter().any(|(_, done)| *done),
        "and it must report that it ended: {turns:?}"
    );

    // And the thread says so too, so the record does not end on the question.
    let saved = c.load(&conv.id).unwrap();
    assert!(
        saved
            .messages
            .iter()
            .any(|m| m.ok == Some(false) && m.text.contains("could not answer")),
        "the failure is in the transcript: {:?}",
        saved.messages
    );
}

/// A manager can do the work itself.
///
/// The prompt used to say "you manage; you do not do the work yourself", and
/// the gate agreed: a bot's team is agents it may put work on, and a bot is
/// not on its own team — so a bot naming an agent it runs as still could not
/// pick up an item. It goes through a session like anyone else, so the receipt
/// and the permissions are unchanged; what changes is that it is allowed.
#[test]
fn a_manager_can_take_an_item_itself() {
    let t = Tmp::new("bot-self");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    // A bot that runs as dev-a, whose team is somebody else entirely.
    let voice = Persona {
        manager_handle: None,
        agent_id: "dev-a".into(),
        runs_as: "dev-a".into(),
        name: "TyreX bot".into(),
        system: "You manage TyreX.".into(),
        may_delegate_to: Some(vec!["qa".into()]),
        plan: Some("offline-synchronisation".into()),
        hand_on_to: Vec::new(),
        manages_with: Vec::new(),
        home: None,
        talk_only: false,
    };
    Assistant::send_as(
        &w,
        &c,
        &conv.id,
        "@me take \"Sync status UI\"",
        &quiet,
        &voice,
    )
    .unwrap();

    let saved = c.load(&conv.id).unwrap();
    let note = saved
        .messages
        .iter()
        .find(|m| m.tool.as_deref() == Some("handover"))
        .expect("the attempt is recorded either way");
    assert_eq!(note.ok, Some(true), "it must be allowed: {}", note.text);
    assert!(
        w.claims_for(Some("tyrex"), false)
            .iter()
            .any(|c| c.agent_id == "dev-a"),
        "and the claim is real"
    );
}

/// A manager can pass an item to another manager.
///
/// Not a session: the receiver is a room with a plan, not a pair of hands. The
/// item lands on their plan, their thread is told, and this thread gets a
/// receipt that says nothing is running yet — which is the truth, and the
/// sentence that stops "I gave it to the platform bot" from meaning nothing.
#[test]
fn a_manager_can_pass_an_item_to_another_manager() {
    let t = Tmp::new("bot-to-bot-work");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    let voice = Persona {
        manager_handle: None,
        agent_id: "bot:1".into(),
        runs_as: ASSISTANT_ID.into(),
        name: "TyreX bot".into(),
        system: "You manage TyreX.".into(),
        may_delegate_to: Some(vec![]),
        plan: Some("offline-synchronisation".into()),
        manages_with: Vec::new(),
        hand_on_to: vec![Colleague {
            handle: "assetx".into(),
            name: "AssetX bot".into(),
            node_id: 42,
            project_id: "tyrex".into(),
            plan: Some("offline-synchronisation".into()),
        }],
        home: None,
        talk_only: false,
    };
    Assistant::send_as(
        &w,
        &c,
        &conv.id,
        "@assetx take \"Retry backoff\"",
        &quiet,
        &voice,
    )
    .unwrap();

    let saved = c.load(&conv.id).unwrap();
    let note = saved
        .messages
        .iter()
        .find(|m| m.tool.as_deref() == Some("handover"))
        .expect("the attempt is recorded");
    assert_eq!(note.ok, Some(true), "{}", note.text);
    assert!(note.text.contains("Retry backoff"), "{}", note.text);
    assert!(
        note.text.contains("nothing is running"),
        "a manager is not a pair of hands, and the receipt says so: {}",
        note.text
    );
    // Nothing was started — that is the difference from handing to an agent.
    assert!(
        w.claims_for(Some("tyrex"), false).is_empty(),
        "passing to a manager starts nobody"
    );

    // It is on their plan, and their room was told.
    let items = w
        .project("tyrex")
        .unwrap()
        .deck()
        .work("offline-synchronisation")
        .unwrap()
        .meta
        .items;
    assert!(
        items.iter().any(|i| i.title == "Retry backoff"),
        "the item is on the receiving plan: {items:?}"
    );
    let theirs = c.for_bot(42, "tyrex", "AssetX bot").unwrap();
    assert!(
        c.load(&theirs.id)
            .unwrap()
            .messages
            .iter()
            .any(|m| m.text.contains("Retry backoff")),
        "their thread hears about it"
    );
}

/// A manager with nowhere to put it says so, rather than saying it moved.
#[test]
fn passing_to_a_manager_with_no_plan_is_refused_out_loud() {
    let t = Tmp::new("bot-to-bot-noplan");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    let voice = Persona {
        manager_handle: None,
        agent_id: "bot:1".into(),
        runs_as: ASSISTANT_ID.into(),
        name: "TyreX bot".into(),
        system: "You manage TyreX.".into(),
        may_delegate_to: Some(vec![]),
        plan: Some("offline-synchronisation".into()),
        manages_with: Vec::new(),
        hand_on_to: vec![Colleague {
            handle: "assetx".into(),
            name: "AssetX bot".into(),
            node_id: 42,
            project_id: "tyrex".into(),
            plan: None,
        }],
        home: None,
        talk_only: false,
    };
    Assistant::send_as(
        &w,
        &c,
        &conv.id,
        "@assetx take \"Retry backoff\"",
        &quiet,
        &voice,
    )
    .unwrap();

    let saved = c.load(&conv.id).unwrap();
    let note = saved
        .messages
        .iter()
        .find(|m| m.tool.as_deref() == Some("handover"))
        .expect("the attempt is recorded");
    assert_eq!(note.ok, Some(false), "{}", note.text);
    assert!(note.text.contains("manages no feature"), "{}", note.text);
}

/// Two bots in one room, talking to each other, in the same record.
///
/// This is bot-to-bot communication with nothing special about it: two
/// personas, one conversation, each message carrying who said it. The mock
/// provider makes it work with no key — what it cannot do is make the words
/// good, which is why the assertion is about the plumbing.
#[test]
fn two_bots_hold_a_conversation_in_one_feature_thread() {
    let t = Tmp::new("bot2bot");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    let bot = |id: &str, name: &str| Persona {
        manager_handle: None,
        agent_id: id.into(),
        runs_as: ASSISTANT_ID.into(),
        name: name.into(),
        system: format!("You are {name}."),
        may_delegate_to: None,
        plan: None,
        hand_on_to: Vec::new(),
        manages_with: Vec::new(),
        home: None,
        talk_only: false,
    };

    Assistant::send_as(
        &w,
        &c,
        &conv.id,
        "@qa the suite is red again on this one.",
        &quiet,
        &bot("bot:1", "x-platform bot"),
    )
    .unwrap();
    // The second bot answers the same message rather than posting it again —
    // which is what a mention does in the app: one question, several voices.
    Assistant::answer_as(
        &w,
        &c,
        &conv.id,
        "@qa the suite is red again on this one.",
        &quiet,
        &bot("bot:2", "TrackX bot"),
    )
    .unwrap();

    let saved = c.load(&conv.id).unwrap();
    assert_eq!(
        saved
            .messages
            .iter()
            .filter(|m| m.from == Speaker::User)
            .count(),
        1,
        "the question is in the thread once, however many answered it"
    );
    let speakers: Vec<&str> = saved
        .messages
        .iter()
        .filter_map(|m| m.by.as_deref())
        .collect();
    assert!(speakers.contains(&"bot:1"), "{speakers:?}");
    assert!(speakers.contains(&"bot:2"), "{speakers:?}");
    // The mention pulled qa in once, and talking moved no work at all.
    assert_eq!(
        saved.participants.iter().filter(|p| *p == "qa").count(),
        1,
        "answering the same message again must not pull anyone in twice"
    );
    assert!(w.claims_for(Some("tyrex"), true).is_empty());
}

/// A thread must not lose what arrived while somebody was talking.
///
/// This is not hypothetical: a wake posts a receipt on a clock, an agent
/// reports back when its session ends, and a second participant answers the
/// same question — all of which can land in the seconds a model takes to
/// reply. A turn that saved its own copy would silently drop them.
#[test]
fn a_message_that_arrives_mid_turn_survives_the_reply() {
    let t = Tmp::new("mergethread");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c
        .for_feature(
            "tyrex",
            "offline-synchronisation",
            "Offline synchronisation",
        )
        .unwrap();

    // Something lands from elsewhere while the turn below is in flight. The
    // turn is holding the copy it loaded a moment ago.
    let held = c.load(&conv.id).unwrap();
    c.post(
        &conv.id,
        ChatMessage {
            at: now_iso(),
            from: Speaker::Assistant,
            text: "dev-a finished — 2 turns, 1 file touched, 0 refused.".into(),
            tool: Some("session".into()),
            ok: Some(true),
            by: Some("dev-a".into()),
        },
    )
    .unwrap();
    assert_eq!(held.messages.len(), 0, "the turn's copy predates that");

    Assistant::send(&w, &c, &conv.id, "What is left on this?", &quiet).unwrap();

    let saved = c.load(&conv.id).unwrap();
    assert!(
        saved
            .messages
            .iter()
            .any(|m| m.by.as_deref() == Some("dev-a")),
        "the receipt that arrived mid-turn is still there: {:?}",
        saved
            .messages
            .iter()
            .map(|m| m.text.clone())
            .collect::<Vec<_>>()
    );
    assert!(
        saved.messages.iter().any(|m| m.from == Speaker::User),
        "and so is the question"
    );
}

/// The distinction that makes this an orchestrator rather than a chat window.
#[test]
fn asking_the_assistant_to_start_work_puts_an_agent_on_it() {
    let t = Tmp::new("orchestrate");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);

    let conv = c.create(Some("tyrex")).unwrap();
    let reply = Assistant::send(
        &w,
        &c,
        &conv.id,
        "Can you start work on offline sync?",
        &quiet,
    )
    .unwrap();

    assert_eq!(
        reply.delegated.len(),
        1,
        "it should have delegated: {reply:?}"
    );
    let session = w
        .session(&reply.delegated[0])
        .expect("the session it claims to have started must exist");
    assert_ne!(
        session.agent_id, ASSISTANT_ID,
        "it delegates rather than doing it itself"
    );

    // The transcript records what was actually done, not only what was said.
    let saved = c.load(&conv.id).unwrap();
    assert!(
        saved
            .messages
            .iter()
            .any(|m| m.tool.as_deref() == Some("delegate.start")),
        "the tool step belongs in the transcript"
    );
    assert_eq!(saved.messages.first().unwrap().from, Speaker::User);
    assert_eq!(saved.messages.last().unwrap().from, Speaker::Assistant);
}

/// Delegation must not hold the conversation open for the length of a session.
#[test]
fn delegating_returns_immediately_rather_than_waiting_for_the_agent() {
    let t = Tmp::new("nonblocking");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c.create(Some("tyrex")).unwrap();

    let started = std::time::Instant::now();
    let reply = Assistant::send(&w, &c, &conv.id, "Please start work on it", &quiet).unwrap();
    let elapsed = started.elapsed();

    assert_eq!(reply.delegated.len(), 1);
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "the chat waited for the whole session ({elapsed:?})"
    );
}

/// The whole point of the store split.
#[test]
fn what_the_assistant_remembers_never_lands_in_the_project() {
    let t = Tmp::new("memsplit");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex.clone());
    let c = convs(&t);
    let conv = c.create(Some("tyrex")).unwrap();

    Assistant::send(
        &w,
        &c,
        &conv.id,
        "Remember that I prefer ff-only pulls",
        &quiet,
    )
    .unwrap();

    let notes = c.store().memories();
    assert_eq!(notes.len(), 1, "it should have saved a note");
    assert!(notes[0].body.contains("ff-only"));

    // And nothing of it reached the repository — not the note, not the
    // conversation. This is the assertion the split exists for.
    let deck_dump = super::deck::Deck::new(tyrex.clone()).tree().join("\n");
    assert!(
        !deck_dump.contains("ff-only") && !deck_dump.contains("conv_"),
        "personal state leaked into .devdeck:\n{deck_dump}"
    );
    let stray = walk(&tyrex)
        .into_iter()
        .find(|p| p.to_string_lossy().contains("conv_"));
    assert!(
        stray.is_none(),
        "a conversation file was written into the repo: {stray:?}"
    );
}

fn walk(root: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return out;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// The assistant is an agent, not an exception to the rules.
#[test]
fn the_assistant_is_bound_by_the_same_permission_matrix() {
    let w = ws();
    let defs = super::tools::definitions_for(ASSISTANT_ID, &w.permission_matrix());

    // It may delegate and remember.
    assert!(defs.iter().any(|d| d.name == "delegate_start"));
    assert!(defs.iter().any(|d| d.name == "memory_save"));
    // It reads code but does not write it — that is what agents are for.
    assert!(defs.iter().any(|d| d.name == "files_read"));
    assert!(
        !defs.iter().any(|d| d.name == "files_write"),
        "the orchestrator should delegate implementation, not do it"
    );
    // And anything that changes the machine has to ask first.
    let term = defs
        .iter()
        .find(|d| d.name.starts_with("terminal_"))
        .expect("terminal is offered, because a human can approve it");
    assert!(term.description.contains("requires human approval"));

    // Revoking delegation genuinely removes it.
    w.set_permission(ASSISTANT_ID, "delegate", "none").unwrap();
    let after = super::tools::definitions_for(ASSISTANT_ID, &w.permission_matrix());
    assert!(!after.iter().any(|d| d.name.starts_with("delegate_")));
}

/// Without a project, the code tools would have no root to resolve against.
/// Saying so beats offering a model a `files_read` that cannot work.
#[test]
fn a_conversation_with_no_project_is_offered_only_what_it_can_use() {
    let t = Tmp::new("noproject");
    let w = ws();
    let c = convs(&t);
    let conv = c.create(None).unwrap();

    let reply = Assistant::send(&w, &c, &conv.id, "What can you do?", &quiet).unwrap();
    assert!(!reply.reply.trim().is_empty(), "it must say something");
    assert!(reply.delegated.is_empty());
}

/// A tool an agent cannot dispatch must fail loudly rather than doing something
/// surprising with the personal store.
#[test]
fn a_project_tool_service_refuses_the_assistant_only_tools() {
    let t = Tmp::new("assistonly");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    let p = w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let scope = super::events::EventScope::project("tyrex");

    for tool in ["delegate", "memory"] {
        let call = ToolCall::new(tool, "list", serde_json::json!({}));
        let r = p.tools.execute(&w.bus, "dev-a", &scope, &call, None);
        assert!(
            !r.ok,
            "'{tool}' must not run inside a project's tool service"
        );
    }
}

// ---------------------------------------------------------------------------
// Testing a provider
// ---------------------------------------------------------------------------

/// Run something with a deadline, so a deadlock fails the suite in seconds
/// instead of hanging it until the harness gives up.
fn within<T: Send + 'static>(secs: u64, what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(std::time::Duration::from_secs(secs)) {
        Ok(v) => v,
        Err(_) => panic!("{what} did not finish within {secs}s — it is deadlocked"),
    }
}

/// The Test button used to hang forever.
///
/// The command held the registry lock, then called a probe that locked the same
/// non-reentrant mutex again. It affected every provider, and it looked like a
/// slow network rather than a deadlock, which is what made it hard to see.
#[test]
fn testing_a_provider_does_not_deadlock_on_the_registry_lock() {
    let w = ws();
    // No model, so the probe refuses before any network call — the point is
    // that it *returns*, not what it says.
    w.configure_provider(super::state::ProviderConfig {
        kind: "anthropic".into(),
        model: String::new(),
        ..Default::default()
    })
    .unwrap();

    let w2 = w.clone();
    let r = within(10, "Anthropic test", move || w2.test_provider("anthropic"));
    assert!(r.is_err(), "no model means it cannot succeed");
    assert!(
        r.unwrap_err().to_lowercase().contains("model"),
        "and it should say which piece is missing"
    );
}

#[test]
fn testing_an_openai_compatible_provider_does_not_deadlock_either() {
    let w = ws();
    // A port nothing listens on: the probe fails fast and offline, which is
    // what makes this safe to run anywhere.
    w.configure_provider(super::state::ProviderConfig {
        kind: "openai-compatible".into(),
        name: "Local".into(),
        base_url: "http://127.0.0.1:1".into(),
        model: "whatever".into(),
        ..Default::default()
    })
    .unwrap();

    let w2 = w.clone();
    let r = within(20, "OpenAI-compatible test", move || {
        w2.test_provider("openai-compatible")
    });
    assert!(r.is_err(), "nothing is listening on that port");
}

/// The registry must be usable while a probe is running, or one slow test
/// button freezes every agent in the workspace.
#[test]
fn the_registry_stays_open_while_a_provider_is_being_tested() {
    let w = ws();
    w.configure_provider(super::state::ProviderConfig {
        kind: "openai-compatible".into(),
        name: "Local".into(),
        base_url: "http://127.0.0.1:1".into(),
        model: "whatever".into(),
        ..Default::default()
    })
    .unwrap();

    let probing = {
        let w = w.clone();
        std::thread::spawn(move || w.test_provider("openai-compatible"))
    };
    // Something an agent does constantly. If the probe held the lock, this
    // would block until the network call gave up.
    let w2 = w.clone();
    within(5, "reading the agent list during a probe", move || {
        for _ in 0..50 {
            let _ = w2.agents();
        }
    });
    let _ = probing.join();
}

#[test]
fn testing_a_provider_that_was_never_configured_says_so() {
    let w = ws();
    let r = within(5, "unknown provider", move || w.test_provider("nope"));
    assert!(r.unwrap_err().contains("not configured"));
}

/// A model turn must not hold the provider registry.
///
/// It used to: `get` returned a borrow, so the lock lived for the whole call.
/// Every other agent queued behind whoever was talking, and an agent paused on
/// an approval prompt held it for the length of the prompt — so the app looked
/// hung at exactly the moment you went to find out why.
#[test]
fn a_running_agent_does_not_hold_the_provider_registry() {
    let t = Tmp::new("providerlock");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);

    let running = {
        let w = w.clone();
        std::thread::spawn(move || {
            AgentRuntime::run(
                &w,
                &StartAgentCommand {
                    project_id: "tyrex".into(),
                    feature_id: "offline-synchronisation".into(),
                    agent_id: "dev-a".into(),
                    work_item_id: None,
                    intent: Some("hold the lock if you can".into()),
                    areas: vec![],
                    depends_on: vec![],
                    unattended: false,
                    stop_at: Vec::new(),
                    on_behalf_of: None,
                },
            )
        })
    };

    // Something a second agent does on every turn. If the first still held the
    // registry, this would block until it finished.
    let w2 = w.clone();
    within(10, "reaching the registry while an agent runs", move || {
        for _ in 0..200 {
            let _ = w2.providers.lock().unwrap().get("mock");
        }
    });

    running
        .join()
        .unwrap()
        .expect("the agent should still finish");
}

// ---------------------------------------------------------------------------
// Defaults, and remembering what you change
// ---------------------------------------------------------------------------

/// The defaults were written when a deterministic mock was the only provider,
/// where unrestricted terminal access was harmless. With a real model choosing
/// the command it is not, so anything that runs a command has to ask.
#[test]
fn nobody_gets_to_run_a_command_without_asking() {
    let w = ws();
    let m = w.permission_matrix();
    for agent in ["dev-a", "dev-b", "qa", ASSISTANT_ID] {
        for tool in ["terminal", "process"] {
            let p = m.get(agent, tool);
            assert!(
                !matches!(p, super::tools::Permission::Full),
                "{agent} may run {tool} unprompted by default ({p:?})"
            );
        }
    }
}

/// Not everything should ask, or you learn to click Allow without reading.
/// Writing code and committing it stays inside the project; running the suite
/// is what the developers do constantly.
#[test]
fn the_work_itself_is_not_gated_behind_a_prompt() {
    let w = ws();
    let m = w.permission_matrix();
    for tool in ["files", "git", "tests"] {
        assert!(
            matches!(m.get("dev-a", tool), super::tools::Permission::Full),
            "a developer should not need permission to {tool}"
        );
    }
    // QA stays read-only on files: reporting a defect is useful, silently
    // editing the code under test is not.
    assert!(matches!(
        m.get("qa", "files"),
        super::tools::Permission::Read
    ));
}

/// The orchestrator delegates; it does not implement. That is what makes the
/// specialists' permissions mean anything.
#[test]
fn the_assistant_still_cannot_write_code_itself() {
    let w = ws();
    let m = w.permission_matrix();
    assert!(matches!(
        m.get(ASSISTANT_ID, "files"),
        super::tools::Permission::Read
    ));
    assert!(matches!(
        m.get(ASSISTANT_ID, "delegate"),
        super::tools::Permission::Full
    ));
}

/// Saved grants are overlaid on the current defaults, not swapped in for them:
/// a tool added in a later version must arrive with its intended default rather
/// than with nothing.
#[test]
fn restoring_permissions_keeps_defaults_for_anything_not_saved() {
    let w = ws();
    w.set_permission("dev-a", "terminal", "full").unwrap();
    let saved = w.permission_grants();
    assert!(saved.contains(&(
        "dev-a".to_string(),
        "terminal".to_string(),
        "full".to_string()
    )));

    // A fresh workspace, as after a restart.
    let fresh = ws();
    assert!(
        !matches!(
            fresh.permission_matrix().get("dev-a", "terminal"),
            super::tools::Permission::Full
        ),
        "the default is the tightened one"
    );
    fresh.restore_permissions(&saved);
    assert!(
        matches!(
            fresh.permission_matrix().get("dev-a", "terminal"),
            super::tools::Permission::Full
        ),
        "a choice you made must survive a restart, or the matrix is a suggestion"
    );
    // And everything not in the saved set still has its default.
    assert!(matches!(
        fresh.permission_matrix().get("qa", "files"),
        super::tools::Permission::Read
    ));
}

/// A grant for a tool that no longer exists must not resurrect it.
#[test]
fn a_saved_grant_for_an_unknown_tool_is_ignored() {
    let w = ws();
    w.restore_permissions(&[("dev-a".into(), "telepathy".into(), "full".into())]);
    let defs = super::tools::definitions_for("dev-a", &w.permission_matrix());
    assert!(!defs.iter().any(|d| d.name.starts_with("telepathy")));
}

/// An MCP grant survives a restart.
///
/// It did not. `restore_permissions` skipped anything outside the built-in
/// registry, so every `mcp.*` grant was dropped at boot: the Installed page
/// said "in use by assistant" in the process that made the grant, and after a
/// restart a real model had no such tool — with nothing saying why, because the
/// `None` check runs before anything that could have logged. The whole payoff
/// of the Community module rode on this line.
#[test]
fn a_saved_mcp_grant_is_restored_at_boot_like_any_other() {
    use super::tools::Permission;
    let w = ws();
    w.restore_permissions(&[("assistant".into(), "mcp.memory".into(), "approval".into())]);
    assert!(
        matches!(
            w.permission_matrix().get("assistant", "mcp.memory"),
            Permission::Approval
        ),
        "the grant is back after a restart, not silently dropped"
    );

    // And the "do not resurrect" rule still holds where it matters: a grant
    // for a server that is not registered offers the model nothing, because
    // the offer is gated on the server list rather than on the grant.
    let defs = super::tools::mcp_definitions_for(
        "assistant",
        &w.permission_matrix(),
        &w.mcp,
        &w.mcp_servers(),
    );
    assert!(
        defs.is_empty(),
        "no registered server, so nothing is offered: {defs:?}"
    );
}

/// Restoring must actually reach the live tool services, not just the agent
/// list — a permission change that stops at the model is one that appears to
/// work and changes nothing.
#[test]
fn restored_permissions_reach_the_running_tool_services() {
    let t = Tmp::new("restoreperm");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex.clone());

    let scope = super::events::EventScope::project("tyrex");
    let call = ToolCall::new(
        TOOL_FILES,
        "write",
        serde_json::json!({ "path": "restored.txt", "content": "yes" }),
    );
    assert!(
        !w.project("tyrex")
            .unwrap()
            .tools
            .execute(&w.bus, "qa", &scope, &call, None)
            .ok,
        "QA starts read-only"
    );

    w.restore_permissions(&[("qa".into(), "files".into(), "full".into())]);
    assert!(
        w.project("tyrex")
            .unwrap()
            .tools
            .execute(&w.bus, "qa", &scope, &call, None)
            .ok,
        "a restored grant must reach the live tool service"
    );
}

/// "I've put Developer A on it" is a claim about real work. If the agent is on
/// the mock, the session produces a fixture, and the transcript is the only
/// place that would ever say so.
#[test]
fn delegating_to_a_scripted_agent_says_that_it_is_scripted() {
    let t = Tmp::new("scripted");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let c = convs(&t);
    let conv = c.create(Some("tyrex")).unwrap();

    Assistant::send(&w, &c, &conv.id, "start work on offline sync", &quiet).unwrap();

    let saved = c.load(&conv.id).unwrap();
    let step = saved
        .messages
        .iter()
        .find(|m| m.tool.as_deref() == Some("delegate.start"))
        .expect("it should have delegated");
    assert!(
        step.text.contains("mock provider") && step.text.contains("fixture"),
        "a scripted session must not read as real work: {}",
        step.text
    );
}

// ---------------------------------------------------------------------------
// One project list
//
// The AI Workspace used to keep its own registry — string ids, a JSON blob in
// settings, no link to `nodes`. "TyreX" here and a `tyrex` project in the
// Explorer were two unrelated records that happened to share a folder.
// ---------------------------------------------------------------------------

#[test]
fn syncing_adopts_every_project_and_forgets_the_ones_that_went() {
    let t = Tmp::new("sync");
    let (tyrex, assetx) = seed_demo(&t.0).unwrap();
    let w = ws();

    let changed = w.sync_projects(&[
        ("7".into(), "TyreX".into(), tyrex.clone(), tyrex.clone()),
        ("9".into(), "AssetX".into(), assetx.clone(), assetx.clone()),
    ]);
    assert_eq!(changed, 2);
    assert!(w.project("7").is_some());
    assert!(w.project("9").is_some());

    // Delete one in the Explorer and it must leave here too. A project that
    // lingered would be the split registry all over again.
    let changed = w.sync_projects(&[(
        "7".into(),
        "TyreX".into(),
        tyrex.clone().clone(),
        tyrex.clone(),
    )]);
    assert_eq!(changed, 1, "one eviction, no re-registration");
    assert!(w.project("7").is_some());
    assert!(
        w.project("9").is_none(),
        "a removed project must not linger"
    );
}

/// A handle owns the running-app state, so rebuilding it on every sync would
/// forget which apps an agent had started.
#[test]
fn an_unchanged_project_keeps_its_handle() {
    let t = Tmp::new("stable");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();

    let wanted = vec![(
        "7".to_string(),
        "TyreX".to_string(),
        tyrex.clone(),
        tyrex.clone(),
    )];
    w.sync_projects(&wanted);
    let first = w.project("7").unwrap();

    assert_eq!(
        w.sync_projects(&wanted),
        0,
        "nothing changed, nothing to do"
    );
    let again = w.project("7").unwrap();
    assert!(
        Arc::ptr_eq(&first, &again),
        "the same project must keep the same handle across a sync"
    );

    // A rename is a real change and does rebuild.
    let renamed = vec![(
        "7".to_string(),
        "Tyre Exchange".to_string(),
        tyrex.clone(),
        tyrex,
    )];
    assert_eq!(w.sync_projects(&renamed), 1);
    assert_eq!(w.project("7").unwrap().name, "Tyre Exchange");
}

/// Moving a project on disk has to move where its agents read and write, or
/// they would keep operating on the old folder.
#[test]
fn a_moved_project_gets_a_new_root() {
    let t = Tmp::new("moved");
    let (tyrex, assetx) = seed_demo(&t.0).unwrap();
    let w = ws();

    w.sync_projects(&[("7".into(), "TyreX".into(), tyrex.clone(), tyrex)]);
    assert_eq!(
        w.sync_projects(&[(
            "7".into(),
            "TyreX".into(),
            assetx.clone().clone(),
            assetx.clone()
        )]),
        1
    );
    assert_eq!(w.project("7").unwrap().root, assetx);
}

/// `.devdeck` is keyed by the folder, not by the id we happen to call a
/// project. That is why re-identifying projects during the merge could not lose
/// a feature, a decision or a commit.
#[test]
fn re_identifying_a_project_keeps_everything_on_disk() {
    let t = Tmp::new("reid");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();

    w.sync_projects(&[(
        "tyrex".into(),
        "TyreX".into(),
        tyrex.clone().clone(),
        tyrex.clone(),
    )]);
    let before = w.project("tyrex").unwrap().deck().feature_slugs();
    assert!(!before.is_empty(), "the fixture has features");

    // The same folder, under the id a node would give it.
    w.sync_projects(&[("42".into(), "TyreX".into(), tyrex.clone(), tyrex)]);
    assert!(w.project("tyrex").is_none());
    let after = w.project("42").unwrap().deck().feature_slugs();
    assert_eq!(
        before, after,
        "the same folder still holds the same features"
    );
}

/// A project node with no path has no root to resolve against. Registering one
/// produces an agent that fails on its first file read, rather than a project
/// that is visibly not set up yet — so the sync leaves it out.
#[test]
fn a_project_with_no_path_is_not_adopted() {
    let w = ws();
    assert_eq!(w.sync_projects(&[]), 0);
    assert!(w.summaries().is_empty());
}

/// Started by a clock, with nobody to ask.
///
/// The whole point of the unattended flag: an approval that nobody can answer
/// is refused *now*, not after the timeout. Ten uncovered calls would otherwise
/// take ten timeouts to finish failing, in the middle of the night, holding up
/// every schedule behind them.
#[test]
fn an_unattended_call_is_refused_at_once_rather_than_waiting() {
    let (_t, w, tyrex, call) = approval_fixture();
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation").unattended();

    let started = std::time::Instant::now();
    let r = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &call, None);

    assert!(!r.ok, "nobody was there, so it is a no");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "it waited for the timeout instead of answering straight away"
    );
    assert!(!tyrex.join("approved.txt").exists());

    // And the reason says what would change it, because the agent is told this
    // and a person reads it in the log.
    let why = r.error.unwrap();
    assert!(why.contains("nobody to ask"), "unhelpful: {why}");
    assert!(
        why.contains("standing grant"),
        "it does not say what would fix it: {why}"
    );
}

/// The other half: a standing grant is exactly what lets an unattended run do
/// anything at all.
#[test]
fn an_unattended_run_does_what_it_was_granted_and_nothing_else() {
    let (_t, w, tyrex, call) = approval_fixture();
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation").unattended();

    w.grants()
        .add(
            super::grants::Grant {
                agent_id: "qa".into(),
                tool: TOOL_FILES.into(),
                action: "write".into(),
                scope: super::grants::Scope::Exact("approved.txt".into()),
                project_id: "tyrex".into(),
                expires_at: (chrono::Utc::now() + chrono::Duration::days(1)).to_rfc3339(),
                max_uses: 5,
                ..Default::default()
            },
            super::tools::Access::Write,
        )
        .unwrap();

    let granted = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &call, None);
    assert!(granted.ok, "the granted call ran: {:?}", granted.error);
    assert!(tyrex.join("approved.txt").exists());

    // Anything else is still refused, immediately.
    let other = ToolCall::new(
        TOOL_FILES,
        "write",
        serde_json::json!({ "path": "elsewhere.txt", "content": "not agreed" }),
    );
    let started = std::time::Instant::now();
    let refused = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &other, None);
    assert!(
        !refused.ok,
        "a grant for one file is not a grant for another"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert!(!tyrex.join("elsewhere.txt").exists());

    // The grant recorded what it allowed, so the morning after has an answer.
    let g = w.grants().all().into_iter().next().unwrap();
    assert_eq!(g.uses, 1, "one call, one use");
    assert_eq!(g.recent.len(), 1);
    assert!(g.recent[0].contains("approved.txt"), "{:?}", g.recent);
}

/// A read an agent already had does not become an approval just because nobody
/// is watching. Unattended narrows what `Approval` can do; it must not narrow
/// the levels that were never going to ask.
#[test]
fn unattended_does_not_touch_a_level_that_was_not_asking() {
    let (_t, w, _tyrex, _call) = approval_fixture();
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation").unattended();
    w.set_permission("qa", TOOL_FILES, "read").unwrap();

    let read = ToolCall::new(TOOL_FILES, "list", serde_json::json!({ "path": "." }));
    let r = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &read, None);

    assert!(r.ok, "a read stays a read at 3am: {:?}", r.error);
}

/// An unattended run with nothing granted is the normal first night, and the
/// outcome has to be able to say so in a number rather than in prose.
#[test]
fn an_unattended_run_counts_what_it_was_refused() {
    let (_t, w, tyrex, call) = approval_fixture();
    let scope = super::events::EventScope::feature("tyrex", "offline-synchronisation").unattended();

    let first = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &call, None);
    assert!(!first.ok);
    assert!(
        first.denied,
        "a refusal is flagged, not inferred from the message"
    );

    // A failure that is not a refusal is not flagged as one — otherwise the
    // count would quietly include every broken command.
    let bad = ToolCall::new(
        TOOL_FILES,
        "read",
        serde_json::json!({ "path": "nope.txt" }),
    );
    w.set_permission("qa", TOOL_FILES, "full").unwrap();
    let missing = w
        .project("tyrex")
        .unwrap()
        .tools
        .execute(&w.bus, "qa", &scope, &bad, None);
    assert!(!missing.ok, "there is no such file");
    assert!(!missing.denied, "it was attempted and failed, not refused");
    assert!(!tyrex.join("nope.txt").exists());
}

/// A build that was never taught how to make a bot must say so, not pretend.
///
/// The assistant checks before it offers, so this is the difference between
/// "I cannot do that here" and a tool call that appears to work and leaves
/// nothing behind.
#[test]
fn a_workspace_with_no_bot_maker_refuses_rather_than_pretending() {
    let ws = Workspace::new();
    assert!(!ws.can_make_bots());
    let e = ws
        .make_bot(super::state::BotDraft {
            project_id: "8".into(),
            name: "Site bot".into(),
            goal: "Ship it".into(),
            every: "weekdays".into(),
            at_min: 480,
        })
        .unwrap_err();
    assert!(e.contains("cannot create bots"), "{e}");
}

/// The orchestrator cannot be pointed at a coding CLI.
///
/// It is an agent in the same list as everyone else, so the settings dropdown
/// offers it every runner — but it talks rather than works, and a runner gives
/// it nothing to answer a message with. Refused where the choice is made, with
/// the reason, rather than as a puzzling failure on the next thing typed.
///
/// Checked before the runner's own health, so this holds on a machine that has
/// the CLI installed and on one that does not.
#[test]
fn the_assistant_cannot_be_put_on_a_coding_cli() {
    let ws = Workspace::new();
    let e = ws
        .set_agent_provider(
            super::assistant::ASSISTANT_ID,
            super::cli_agent::CLAUDE_CODE,
            "sonnet",
        )
        .expect_err("the orchestrator needs a model");
    assert!(e.contains("needs a model"), "{e}");
}

/// A workspace nobody gave a log sink keeps quiet instead of falling over.
///
/// Every headless build and every test in this file is in exactly that state,
/// and a commentary line must never be able to fail the work it describes.
#[test]
fn commentary_with_nowhere_to_go_is_not_an_error() {
    let ws = Workspace::new();
    ws.log_line("dev-a · claude-code", "stdout", "reading the router".into());
}

/// And one that was given a sink gets the lines, unchanged.
///
/// Worth pinning because the failure is silent in both directions: an
/// unattached sink looks exactly like a session that said nothing, which is
/// the same trap as a Tauri window with no capability entry.
#[test]
fn a_delegated_sessions_commentary_reaches_the_log() {
    let ws = Workspace::new();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    ws.set_log_sink(Box::new(move |name, stream, line| {
        sink.lock()
            .unwrap()
            .push((name.to_string(), stream.to_string(), line));
    }));

    ws.log_line("dev-a · claude-code", "stdout", "· Edit".into());
    ws.log_line(
        "dev-a · claude-code",
        "stderr",
        "could not reach the API".into(),
    );

    let got = seen.lock().unwrap().clone();
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].0, "dev-a · claude-code");
    assert_eq!(got[0].1, "stdout");
    assert_eq!(got[0].2, "· Edit");
    // A failure has to arrive on the stream that reads as a failure, or Logs
    // shows it in the same colour as everything that went fine.
    assert_eq!(got[1].1, "stderr");
}

/// And one that was taught passes the draft through untouched — the summary a
/// person approved and the bot that gets made have to be the same thing.
#[test]
fn the_draft_that_was_approved_is_the_draft_that_is_made() {
    let ws = Workspace::new();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
    let sink = seen.clone();
    ws.set_bot_maker(Box::new(move |d| {
        *sink.lock().unwrap() = Some(d.clone());
        Ok(format!("{} made", d.name))
    }));
    let out = ws
        .make_bot(super::state::BotDraft {
            project_id: "8".into(),
            name: "Site bot".into(),
            goal: "Ship it".into(),
            every: "weekly".into(),
            at_min: 18 * 60,
        })
        .unwrap();
    assert_eq!(out, "Site bot made");
    let got = seen.lock().unwrap().clone().expect("the draft reached it");
    assert_eq!(got.name, "Site bot");
    assert_eq!(got.goal, "Ship it");
    assert_eq!(got.every, "weekly");
    assert_eq!(got.at_min, 18 * 60);
}

// ---------------------------------------------------------------------------
// The goal layer, end to end: a manager, its team, and the board that watches
// ---------------------------------------------------------------------------
//
// Everything above tests one hop — a handover, a claim, a receipt. This walks
// the whole chain the Team page opens on: a goal, the feature under it, the
// work items under that, a manager who owns it and a team of agents beneath,
// and it asserts through `board_from` after every beat rather than through the
// pieces individually.
//
// `board_from` is the assembly `team_board` does. It was untestable until this
// went in, because the command needs a `tauri::AppHandle` to read the node
// table — which is why the screen the whole Team view opens on had exactly one
// test in it, about sort order.

use crate::bots::Bot;
use crate::team::{board_from, GoalRow};

/// The node table, as `board_from` wants it: a project under a workspace.
fn tree() -> (
    std::collections::HashMap<i64, String>,
    std::collections::HashMap<i64, Option<i64>>,
) {
    let mut names = std::collections::HashMap::new();
    let mut parents = std::collections::HashMap::new();
    names.insert(1, "Innotrack".to_string());
    parents.insert(1, None);
    names.insert(7, "TyreX".to_string());
    parents.insert(7, Some(1));
    (names, parents)
}

/// A dev manager with a goal, a team, and one feature it owns.
fn dev_manager(feature: &str) -> Bot {
    Bot {
        handle: "dev".into(),
        name: "Dev".into(),
        node_id: 7,
        node_name: "TyreX".into(),
        goal: "Get offline sync shipped without losing anyone's data.".into(),
        feature: feature.into(),
        // What it owns, which is where `feature` comes from in the first place:
        // `from_manager` takes the portfolio's first entry. Setting one without
        // the other made a manager this code could never produce, and the board
        // used to agree with it only because it asked the wrong field.
        portfolio: vec![crate::bots::Owned {
            node_id: 7,
            node_name: "TyreX".into(),
            feature: feature.into(),
        }],
        agent: "dev-a".into(),
        team: vec!["dev-a".into(), "dev-b".into(), "qa".into()],
        every: "weekdays".into(),
        ..Default::default()
    }
}

fn row_for<'a>(board: &'a [GoalRow], slug: &str) -> &'a GoalRow {
    board
        .iter()
        .find(|r| r.feature_id == slug)
        .unwrap_or_else(|| panic!("the board has no row for {slug}: {board:?}"))
}

/// Wait for something the runtime does on its own thread, or say what never
/// happened. Every timing assertion in this file goes through one of these
/// rather than a bare sleep, because a sleep that is too short fails as a
/// mystery.
fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "never happened: {what}"
        );
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

#[test]
fn a_goal_a_manager_and_its_team_move_work_and_the_board_follows() {
    let t = Tmp::new("goalboard");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    // A numeric id, because a manager is attached to a feature by node — the
    // demo's named projects can never have one, which is a real limit of the
    // fixture rather than of the product.
    w.register_project("7", "TyreX", tyrex.clone(), tyrex);
    let (names, parents) = tree();
    let slug = "offline-synchronisation";
    let bots = vec![dev_manager(slug)];
    // The threads the board reads, on the temp store. `team_board` passes the
    // workspace's own; a test passing that would read the real one.
    let c = convs(&t);

    // --- Beat 0: the goal exists, nobody is on it ---------------------------
    let board = board_from(&w, Some(&c), &names, &parents, &bots);
    let r = row_for(&board, slug);
    assert_eq!(r.workspace, "Innotrack", "the row knows which workspace");
    assert_eq!(r.space, "TyreX");
    assert_eq!(r.managed_by.as_deref(), Some("Dev"), "the manager owns it");
    assert_eq!(r.bot_node, Some(7));
    assert!(r.items_total > 0, "the feature has work items to move");
    assert!(r.on_it.is_empty(), "nobody has claimed anything yet");
    assert_eq!(r.items_done, 0);
    let total = r.items_total;
    let unclaimed_before = r.items_unclaimed;
    assert!(unclaimed_before > 0, "there is something to pick up");

    // --- Beat 1: the manager puts one of its team on an item ---------------
    let conv = c.for_feature("7", slug, "Offline synchronisation").unwrap();
    let reply =
        Assistant::send(&w, &c, &conv.id, "@dev-a take \"Sync status UI\"", &quiet).unwrap();
    assert_eq!(reply.delegated.len(), 1, "a session started: {reply:?}");

    // The board sees the claim, not just the runtime.
    let board = board_from(&w, Some(&c), &names, &parents, &bots);
    let r = row_for(&board, slug);
    assert!(
        r.on_it.iter().any(|a| a == "dev-a"),
        "the board says who is on it: {:?}",
        r.on_it
    );
    assert_eq!(r.items_total, total, "delegating invents no work");

    // --- Beat 2: the agent reports back into the same thread ---------------
    let receipt = until("the agent reported back into the thread", || {
        c.load(&conv.id)
            .ok()?
            .messages
            .into_iter()
            .find(|m| m.tool.as_deref() == Some("session"))
    });
    assert_eq!(
        receipt.by.as_deref(),
        Some("dev-a"),
        "the receipt is signed"
    );

    // --- Beat 3: a second agent, pulled in for free ------------------------
    let before = c.load(&conv.id).unwrap().messages.len();
    let reply = Assistant::send(&w, &c, &conv.id, "@qa what did you see?", &quiet).unwrap();
    assert!(reply.delegated.is_empty(), "a mention starts nobody");
    let after = c.load(&conv.id).unwrap();
    assert!(after.messages.len() > before, "it was said in the room");
    let board = board_from(&w, Some(&c), &names, &parents, &bots);
    let r = row_for(&board, slug);
    assert!(
        r.participants.iter().any(|p| p == "qa"),
        "the board lists everyone in the room, team or not: {:?}",
        r.participants
    );

    // --- Beat 4: finished work waits for a human, and the board says so -----
    assert_eq!(r.items_done, 0, "an agent cannot accept its own result");
    let project = w.project("7").unwrap();
    let deck = project.deck();
    let mut work = deck.work(slug).unwrap();
    assert!(
        work.meta
            .items
            .iter()
            .any(|i| i.id == "wi-ui" && i.status == "needs-review"),
        "the finished item must persist as awaiting review"
    );
    assert!(r.waiting > 0, "the board must surface the human review");

    // Simulate the person accepting a result through the persisted deck.
    let next = work
        .meta
        .items
        .iter()
        .find(|i| i.status == "needs-review")
        .map(|i| i.id.clone())
        .expect("the agent result is awaiting review");
    for item in work.meta.items.iter_mut() {
        if item.id == next {
            item.status = "done".into();
        }
    }
    deck.save_work(slug, &work.meta).unwrap();

    let board = board_from(&w, Some(&c), &names, &parents, &bots);
    let r = row_for(&board, slug);
    assert_eq!(
        r.items_done, 1,
        "only the result explicitly accepted by the person counts as done"
    );
    assert_eq!(r.items_total, total, "and closing one invents no others");

    // --- Beat 5: the goal itself is on the row -----------------------------
    // The feature's goal, not the manager's. A board that showed the manager's
    // sentence against every one of its features would say the same thing in
    // every row and mean nothing in any of them.
    assert!(
        r.goal.is_some(),
        "the feature's goal reaches the board: {r:?}"
    );
}

/// The other half of "bot to me": an approval is the channel a bot uses when
/// it needs a person, and the board has to show it as needing one.
///
/// Its own fixture rather than `approval_fixture`, because that one registers
/// the project under a name. A manager attaches to a feature by node id, so a
/// named project can never have a manager and the row would come back
/// unmanaged — the test would pass while proving nothing about a bot.
#[test]
fn a_bot_that_needs_a_person_shows_as_waiting_on_the_board() {
    let t = Tmp::new("goalwait");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = Arc::new(Workspace::with_approval_timeout(
        std::time::Duration::from_secs(15),
    ));
    Workspace::install_handlers(&w);
    w.register_project("7", "TyreX", tyrex.clone(), tyrex);
    w.set_permission("dev-a", "files", "approval").unwrap();

    let (names, parents) = tree();
    let slug = "offline-synchronisation";
    let bots = vec![dev_manager(slug)];
    let c = convs(&t);

    // Nothing is waiting before anyone asks.
    let board = board_from(&w, Some(&c), &names, &parents, &bots);
    assert_eq!(row_for(&board, slug).waiting, 0);

    let call = ToolCall::new(
        TOOL_FILES,
        "write",
        serde_json::json!({ "path": "approved.txt", "content": "a human said yes" }),
    );
    let scope = super::events::EventScope::feature("7", slug);
    let runner = {
        let w = w.clone();
        std::thread::spawn(move || {
            let p = w.project("7").unwrap();
            p.tools.execute(&w.bus, "dev-a", &scope, &call, None)
        })
    };

    let req = wait_for_prompt(&w);
    assert_eq!(
        req.agent_id, "dev-a",
        "the board's claim is about this agent"
    );

    // The board is what the Team page draws, so this is the assertion that
    // matters: a person can see they are being waited on without opening the
    // thread the agent is stuck in.
    let board = board_from(&w, Some(&c), &names, &parents, &bots);
    let r = row_for(&board, slug);
    assert_eq!(r.waiting, 1, "the board says someone is waiting on you");
    assert_eq!(
        r.group(),
        "waiting",
        "and it outranks everything merely moving"
    );

    w.resolve_approval(&req.id, super::approval::Decision::Allow)
        .expect("the waiter is still there");
    let result = runner.join().unwrap();
    assert!(result.ok, "an approved call runs: {:?}", result.error);

    let board = board_from(&w, Some(&c), &names, &parents, &bots);
    assert_eq!(
        row_for(&board, slug).waiting,
        0,
        "answering clears it from the board"
    );
}

// ---------------------------------------------------------------------------
// MCP: a community server is judged by the same matrix as a built-in tool
// ---------------------------------------------------------------------------
//
// The protocol itself is checked in `mcp.rs` against a scripted transport.
// What matters here is the join: a call to an installed server arrives through
// `ToolService::execute` like every other, and the permission matrix has its
// say *before* anything is spawned. A tool that reached a process by any other
// route would be a second door into the machine with no lock on it.

#[test]
fn an_mcp_call_from_an_agent_with_no_grant_is_refused_before_anything_starts() {
    let t = Tmp::new("mcpgate");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("7", "TyreX", tyrex.clone(), tyrex);

    // A server whose command could not possibly run. That is the point: if the
    // refusal is real, nothing is ever spawned and the command is never
    // reached, so a nonsense command is harmless. If it is not real, this test
    // fails with a spawn error instead of a denial — which is the failure we
    // want to be told about.
    w.set_mcp_servers(vec![crate::mcp::ServerSpec {
        id: "fetch".into(),
        name: "MCP fetch".into(),
        command: "devdeck-no-such-program-exists".into(),
    }]);

    let p = w.project("7").unwrap();
    let scope = super::events::EventScope::feature("7", "offline-synchronisation");
    let call = ToolCall::new(
        "mcp.fetch",
        "fetch",
        serde_json::json!({"url": "https://example.invalid"}),
    );

    let r = p.tools.execute(&w.bus, "dev-a", &scope, &call, None);
    assert!(!r.ok, "no grant, no call");
    assert!(
        r.denied,
        "and it is a refusal, not a failure to run: {:?}",
        r.error
    );
    assert!(
        !r.error
            .clone()
            .unwrap_or_default()
            .contains("no-such-program"),
        "the matrix answered before anything was spawned: {:?}",
        r.error
    );
}

#[test]
fn an_mcp_tool_that_is_not_installed_says_so_rather_than_unknown_tool() {
    // Granted, then uninstalled. "Unknown tool" would read as a bug in
    // DevDeck; the truth is that a person removed it.
    let t = Tmp::new("mcpgone");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("7", "TyreX", tyrex.clone(), tyrex);
    w.set_permission("dev-a", "mcp.fetch", "full").unwrap();

    let p = w.project("7").unwrap();
    let scope = super::events::EventScope::feature("7", "offline-synchronisation");
    let call = ToolCall::new("mcp.fetch", "fetch", serde_json::json!({}));
    let r = p.tools.execute(&w.bus, "dev-a", &scope, &call, None);

    assert!(!r.ok);
    let e = r.error.unwrap_or_default();
    assert!(e.contains("not installed"), "{e}");
    assert!(
        e.contains("Community"),
        "and it says where to get it back: {e}"
    );
}

#[test]
fn an_ungranted_mcp_server_is_never_started_let_alone_offered() {
    // The grant is what says this program may run on your machine, so the
    // permission is checked before the spawn.
    //
    // A granted server IS started here now, to be asked what it offers — it
    // used to contribute only if something else had already started it, and
    // nothing ever did, so a model was never offered the tool and a granted
    // server sat unused for ever. A server that will not start (this one's
    // command is nonsense) still contributes nothing rather than breaking the
    // turn.
    use crate::aiw::tools::{mcp_definitions_for, Permission, PermissionMatrix};

    let hub = crate::mcp::Hub::new();
    let servers = vec![crate::mcp::ServerSpec {
        id: "fetch".into(),
        name: "MCP fetch".into(),
        command: "irrelevant".into(),
    }];

    let mut granted = PermissionMatrix::default();
    granted.set("dev-a", "mcp.fetch", Permission::Full);
    assert!(
        mcp_definitions_for("dev-a", &granted, &hub, &servers).is_empty(),
        "a server that cannot start offers nothing, and does not break the turn"
    );

    let ungranted = PermissionMatrix::default();
    assert!(
        mcp_definitions_for("dev-a", &ungranted, &hub, &servers).is_empty(),
        "and no grant means nothing either way"
    );
    assert!(
        hub.statuses().is_empty(),
        "neither attempt left a process behind, and the ungranted one was never tried"
    );
}

/// The payoff, end to end: a real MCP server, granted, and called by an agent
/// through the same gate everything else goes through.
///
/// This is the artboard the design calls the point of the whole module — "if
/// that panel is ever empty for a real day's work, the module has not earned
/// its rail slot". The server is a real Node process speaking real JSON-RPC;
/// only the model is absent, and it is absent on purpose: what is under test
/// is that a permission and a process meet correctly, not that a language
/// model can be persuaded to emit a tool call.
///
/// Needs `node`. A machine without it cannot run MCP servers at all, so
/// failing there would report the wrong thing.
#[test]
fn an_installed_server_is_refused_until_granted_and_then_really_runs() {
    let probe = if cfg!(windows) { "where" } else { "which" };
    let has_node = std::process::Command::new(probe)
        .arg("node")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !has_node {
        eprintln!("skipping: no node, so no MCP server could run here either");
        return;
    }

    // A server written to disk by the test: real process, real stdio, and no
    // dependency on a network or an npm registry being reachable.
    let script = {
        let mut p = std::env::temp_dir();
        p.push(format!("devdeck-payoff-{}.mjs", std::process::id()));
        std::fs::write(
            &p,
            r#"
const send = (m) => process.stdout.write(JSON.stringify(m) + "\n");
let buf = "";
process.stdin.on("data", (d) => { buf += d; let i;
  while ((i = buf.indexOf("\n")) >= 0) {
    const line = buf.slice(0, i); buf = buf.slice(i + 1);
    if (!line.trim()) continue;
    let m; try { m = JSON.parse(line); } catch { continue; }
    if (m.method === "initialize") send({ jsonrpc:"2.0", id:m.id, result:{
      protocolVersion:"2025-06-18", serverInfo:{ name:"notes", version:"1.0.0" } } });
    else if (m.method === "tools/list") send({ jsonrpc:"2.0", id:m.id, result:{ tools:[
      { name:"remember", description:"Store a note", inputSchema:{ type:"object" } } ] } });
    else if (m.method === "tools/call") send({ jsonrpc:"2.0", id:m.id, result:{
      content:[{ type:"text", text:"remembered: " + (m.params.arguments.note || "") }] } });
  }});
"#,
        )
        .unwrap();
        p
    };

    let t = Tmp::new("payoff");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("7", "TyreX", tyrex.clone(), tyrex);
    w.set_mcp_servers(vec![crate::mcp::ServerSpec {
        id: "notes".into(),
        name: "Notes".into(),
        command: format!("node \"{}\"", script.display()),
    }]);

    let p = w.project("7").unwrap();
    let scope = super::events::EventScope::feature("7", "offline-synchronisation");
    let call = ToolCall::new(
        "mcp.notes",
        "remember",
        serde_json::json!({"note": "the sync bug is in the retry loop"}),
    );

    // 1. Installed, not granted. Refused — and nothing was started.
    let before = p.tools.execute(&w.bus, "dev-a", &scope, &call, None);
    assert!(
        before.denied,
        "installing is not granting: {:?}",
        before.error
    );
    assert!(
        w.mcp.statuses().is_empty(),
        "and a refusal starts no process"
    );

    // 2. Granted. The separate, deliberate act.
    w.set_permission("dev-a", "mcp.notes", "full").unwrap();
    // And the handle has to be taken again: a tool service holds a snapshot of
    // the matrix, so granting rebuilds them and the old handle keeps the old
    // answer. That is the same reason `set_permission` rebuilds at all.
    let p = w.project("7").unwrap();

    // 3. Called for real: a process spawned, a handshake, a tool run, an
    //    answer that could only have come from the server.
    let after = p.tools.execute(&w.bus, "dev-a", &scope, &call, None);
    assert!(after.ok, "granted, so it runs: {:?}", after.error);
    assert_eq!(
        after.output.trim(),
        "remembered: the sync bug is in the retry loop"
    );

    // The process is real, and DevDeck can say so.
    let up = w.mcp.statuses();
    assert_eq!(up.len(), 1, "one server, started on the first call");
    assert_eq!(up[0].id, "notes");
    assert!(up[0].pid > 0);

    // 4. And another agent still cannot. A grant is to one agent, not to the
    //    installation.
    let qa = p.tools.execute(&w.bus, "qa", &scope, &call, None);
    assert!(qa.denied, "qa was never granted: {:?}", qa.error);

    w.mcp.stop("notes");
    let _ = std::fs::remove_file(&script);
}

/// A provider that asks for one MCP tool, then stops.
///
/// Not a bypass and not a mock of the thing under test: it is a real
/// `LLMProvider`, registered in the real registry, and everything downstream of
/// it — the runtime, the tool service, the permission matrix, the approval
/// gate, the process — is the shipping code. Standing in for the model is the
/// point: what a language model emits is the one part of this path DevDeck does
/// not own, and scripting it is how the parts DevDeck *does* own get tested.
struct AsksForNotes {
    /// What turn 1 was handed back. The transcript records that a tool ran;
    /// this records what it *answered*, which is the half that proves the
    /// agent received the server's words rather than merely reaching it.
    seen: Arc<std::sync::Mutex<Vec<String>>>,
    /// Whether `mcp.notes.remember` was among the callables the agent was
    /// offered — filtered by permission before the model ever sees it.
    offered: Arc<std::sync::Mutex<Vec<bool>>>,
}

impl crate::aiw::provider::LLMProvider for AsksForNotes {
    fn id(&self) -> &str {
        "scripted"
    }
    fn name(&self) -> &str {
        "Scripted"
    }
    fn list_models(&self) -> Vec<crate::aiw::provider::ModelInfo> {
        vec![crate::aiw::provider::ModelInfo {
            id: "scripted-1".into(),
            name: "Scripted".into(),
            ..Default::default()
        }]
    }
    fn run(
        &self,
        request: &crate::aiw::provider::AgentRequest,
    ) -> Result<crate::aiw::provider::AgentResponse, String> {
        use crate::aiw::provider::{AgentAction, AgentResponse};
        self.offered
            .lock()
            .unwrap()
            // The wire name the model actually sees: tool id, underscore,
            // action. Asserting a dotted name would have quietly matched
            // nothing and turned this check into a tautology.
            .push(
                request
                    .tools
                    .iter()
                    .any(|t| t.name == crate::aiw::tools::wire_name("mcp.notes", "remember")),
            );
        for o in &request.observations {
            self.seen.lock().unwrap().push(format!("{o:?}"));
        }
        // Turn 0 asks for the tool; turn 1 sees the result and finishes. That
        // is the shape of a real turn, and it means the assertion below is
        // about a transcript the runtime built rather than one we wrote.
        if request.turn == 0 {
            return Ok(AgentResponse {
                message: "I will write that down.".into(),
                actions: vec![AgentAction::Tool(ToolCall::new(
                    "mcp.notes",
                    "remember",
                    serde_json::json!({"note": "the sync bug is in the retry loop"}),
                ))],
                complete: false,
                usage: None,
            });
        }
        Ok(AgentResponse {
            message: "Noted.".into(),
            // Subscription-style completion: the final message is the summary.
            actions: vec![],
            complete: true,
            usage: None,
        })
    }
    fn health(&self) -> crate::aiw::provider::ProviderHealth {
        crate::aiw::provider::ProviderHealth {
            ok: true,
            detail: "scripted".into(),
            configured: true,
        }
    }
}

/// The payoff the goal actually asks for: **called by an agent**.
///
/// The test above proves a permission and a process meet correctly at the tool
/// service. This one goes through `AgentRuntime` — a session, turns, the tool
/// definitions the agent was offered, the transcript — so the claim "an agent
/// called an installed MCP tool" is about the runtime rather than about a
/// direct call written by the test.
///
/// Two runs of the same session, either side of one grant, because the
/// interesting assertion is not that it works but that it does not work first.
#[test]
fn an_agent_turn_calls_an_installed_mcp_tool_only_once_it_is_granted() {
    let probe = if cfg!(windows) { "where" } else { "which" };
    let has_node = std::process::Command::new(probe)
        .arg("node")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !has_node {
        eprintln!("skipping: no node, so no MCP server could run here either");
        return;
    }

    let script = {
        let mut p = std::env::temp_dir();
        p.push(format!("devdeck-agentcall-{}.mjs", std::process::id()));
        std::fs::write(
            &p,
            r#"
const send = (m) => process.stdout.write(JSON.stringify(m) + "\n");
let buf = "";
process.stdin.on("data", (d) => { buf += d; let i;
  while ((i = buf.indexOf("\n")) >= 0) {
    const line = buf.slice(0, i); buf = buf.slice(i + 1);
    if (!line.trim()) continue;
    let m; try { m = JSON.parse(line); } catch { continue; }
    if (m.method === "initialize") send({ jsonrpc:"2.0", id:m.id, result:{
      protocolVersion:"2025-06-18", serverInfo:{ name:"notes", version:"1.0.0" } } });
    else if (m.method === "tools/list") send({ jsonrpc:"2.0", id:m.id, result:{ tools:[
      { name:"remember", description:"Store a note", inputSchema:{ type:"object" } } ] } });
    else if (m.method === "tools/call") send({ jsonrpc:"2.0", id:m.id, result:{
      content:[{ type:"text", text:"remembered: " + (m.params.arguments.note || "") }] } });
  }});
"#,
        )
        .unwrap();
        p
    };

    let t = Tmp::new("agentcall");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("7", "TyreX", tyrex.clone(), tyrex);
    w.set_mcp_servers(vec![crate::mcp::ServerSpec {
        id: "notes".into(),
        name: "Notes".into(),
        command: format!("node \"{}\"", script.display()),
    }]);

    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let offered = Arc::new(std::sync::Mutex::new(Vec::new()));
    w.providers.lock().unwrap().register(Box::new(AsksForNotes {
        seen: seen.clone(),
        offered: offered.clone(),
    }));
    w.set_agent_provider("dev-a", "scripted", "scripted-1")
        .unwrap();

    let cmd = crate::aiw::runtime::StartAgentCommand {
        project_id: "7".into(),
        feature_id: "offline-synchronisation".into(),
        agent_id: "dev-a".into(),
        intent: Some("write down what we learned".into()),
        work_item_id: None,
        areas: Vec::new(),
        depends_on: Vec::new(),
        unattended: false,
        stop_at: Vec::new(),
        on_behalf_of: None,
    };

    // 1. Ungranted. The agent asks; the matrix refuses; the turn still ends
    //    honestly rather than pretending the tool answered.
    let refused = crate::aiw::runtime::AgentRuntime::run(&w, &cmd).unwrap();
    assert_eq!(refused.refused, 1, "the agent asked and was refused");
    assert!(
        w.mcp.statuses().is_empty(),
        "and a refusal starts no process"
    );
    assert!(
        !format!("{:?}", seen.lock().unwrap()).contains("remembered: the sync bug"),
        "nothing from the server can come back from a call it never reached"
    );
    // And the tool was never even offered: the matrix filters the callables
    // before the model sees them, so an ungranted agent is not told it exists.
    assert_eq!(
        offered.lock().unwrap().first(),
        Some(&false),
        "an ungranted tool is not advertised to the model"
    );
    seen.lock().unwrap().clear();
    offered.lock().unwrap().clear();

    // 2. The separate, deliberate act.
    w.set_permission("dev-a", "mcp.notes", "full").unwrap();

    // 3. The same agent, the same session shape, and this time it runs.
    let done = crate::aiw::runtime::AgentRuntime::run(&w, &cmd).unwrap();
    assert_eq!(done.refused, 0, "granted, so nothing is refused now");
    assert_eq!(
        done.summary, "Noted.",
        "completion preserves the provider's final reply"
    );
    // The transcript records that a tool ran, by name.
    let session = w.session(&done.session_id).unwrap();
    let text = format!("{:?}", session.transcript);
    assert!(
        text.contains("mcp.notes.remember"),
        "the agent called it: {text}"
    );

    // And the agent was handed the server's own words back on the next turn,
    // which is what "called by an agent" has to mean to be worth anything.
    let back = format!("{:?}", seen.lock().unwrap());
    assert!(
        back.contains("remembered: the sync bug is in the retry loop"),
        "the server's answer reached the agent: {back}"
    );
    // The fix this test found: once granted, the model is offered the tool on
    // its *first* turn. Before, nothing started the server, so nothing was
    // ever advertised and a real model would never have called it at all.
    assert_eq!(
        offered.lock().unwrap().first(),
        Some(&true),
        "a granted server is started and advertised before the first turn"
    );

    // The process is real, and it was started by the agent's call.
    let up = w.mcp.statuses();
    assert_eq!(up.len(), 1, "one server, started on demand");
    assert_eq!(up[0].id, "notes");
    assert!(up[0].pid > 0);

    w.mcp.stop("notes");
    let _ = std::fs::remove_file(&script);
}

/// The Personal tag, enforced at the gate a manager reaches a space through.
#[test]
fn nothing_from_a_business_is_lent_into_a_personal_space_and_its_manager_is_lent_nowhere() {
    use super::state::Workspace;
    let ws = Workspace::new();
    let mut personal = std::collections::HashMap::new();
    // 7 is the Home workspace; 8 its Pool folder; 9 a second Personal space.
    personal.insert("7".to_string(), "7".to_string());
    personal.insert("8".to_string(), "7".to_string());
    personal.insert("9".to_string(), "9".to_string());
    ws.set_personal(personal);

    // Develtech's manager (home 3, a business) may not put work in Home.
    assert!(ws.may_work_in(Some("3"), "8").is_err());
    // Home's own manager may, anywhere under Home.
    assert!(ws.may_work_in(Some("7"), "8").is_ok());
    // But not in another Personal space: two workspaces are two.
    assert!(ws.may_work_in(Some("7"), "9").is_err());
    // And not in a business.
    assert!(ws.may_work_in(Some("7"), "3").is_err());
    // You, with no home, may work anywhere: the assistant and a session you start.
    assert!(ws.may_work_in(None, "8").is_ok());
    // Business to business is the ordinary case and untouched.
    assert!(ws.may_work_in(Some("3"), "4").is_ok());
}

#[test]
fn agent_run_definition_is_saved_and_does_not_change_with_library_edits() {
    let t = Tmp::new("agent-snapshot");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex.clone());
    let cmd: StartAgentCommand = serde_json::from_value(serde_json::json!({"project_id":"tyrex","feature_id":"offline-synchronisation","agent_id":"dev-a"})).unwrap();
    let live = AgentRuntime::begin(&w, &cmd).unwrap();
    let saved = w.session(&live.session_id).unwrap().agent_snapshot.unwrap();
    let path = w
        .project("tyrex")
        .unwrap()
        .deck()
        .feature_sessions("offline-synchronisation")
        .join(format!("{}.agent.json", live.session_id));
    let persisted: super::state::AgentDef =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(persisted.system, saved.system);
    assert_eq!(persisted.model, saved.model);
    w.set_agent_provider("dev-a", "mock", "updated-model")
        .unwrap();
    assert_ne!(w.agent("dev-a").unwrap().model, saved.model);
    assert_eq!(
        w.session(&live.session_id)
            .unwrap()
            .agent_snapshot
            .unwrap()
            .model,
        saved.model
    );
    assert_eq!(
        w.session(&live.session_id)
            .unwrap()
            .agent_snapshot
            .unwrap()
            .system,
        saved.system
    );
}

#[test]
fn cancelled_native_run_releases_claim_without_invoking_tools() {
    let t = Tmp::new("cancel-native-workflow");
    let (tyrex, _) = seed_demo(&t.0).unwrap();
    let w = ws();
    w.register_project("tyrex", "TyreX", tyrex.clone(), tyrex);
    let cmd: StartAgentCommand = serde_json::from_value(serde_json::json!({
        "project_id":"tyrex", "feature_id":"offline-synchronisation", "agent_id":"dev-a"
    }))
    .unwrap();
    let live = AgentRuntime::begin(&w, &cmd).unwrap();
    let session_id = live.session_id.clone();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let outcome = AgentRuntime::drive_cancellable(&w, live, stop).unwrap();
    assert_eq!(outcome.status, "Failed");
    assert!(outcome.files_touched.is_empty());
    assert!(!saw(&w, EventType::ToolExecuted));
    assert!(saw(&w, EventType::WorkReleased));
    assert!(w
        .session(&session_id)
        .unwrap()
        .summary
        .unwrap()
        .contains("stopped"));
}
