# Business workspace pilot

This branch is based on the Astryx design pass and changes navigation with the owner's approval. The bottom bar, native feature IDs, routes, saved layouts, business records, and plugin lifecycle remain intact. Today is an owner briefing; Work, Sales, Agents, Brain, Workspace and Inbox are the main destinations. Chat, Mail, Calendar, GitHub, Connectors, Operations, Databases, Stash, Machine, Analytics and installed visible pages remain reachable under Apps (or the plugin's customized placement).

## First test: PageUsher

1. Select the existing business/space at the left. If PageUsher has no product folder, use **+ Product** in Sales or Brain and choose its existing business as parent. This creates only a local vault folder; no repository, customer, or external account is created.
2. In Brain (or Sales > Research & reviews), provide the product name, actual offer, ideal customer, and geographic focus. The same scoped record is used by both screens.
3. Choose the researcher and reviewer, preferably separate agents. **Create research plan** creates one real Work request and a three-step native workflow: discovery, qualification, draft preparation. Public evidence only; nothing is sent. Start the first step in Work, reviewing permissions first. Each accepted dependency unlocks the next step.
4. If using an existing Claude/Codex session with public web access, copy the brief, use the original session, discover its project-scoped metadata in Linked sessions, and attach a reviewed checkpoint to the relevant Work item. Optionally submit it to a ready workflow step for human review. Linking never resumes or stops the external session. The existing session may continue elsewhere.
5. After qualifying the research, use Load accepted research, or paste the verified JSON from the result. Each company starts as Discovered; domains are deduplicated. Qualify with a reason, URL and evidence, prepare an outreach draft, then approve the exact draft with a review note. The native store rejects skipped stages and changes to approved facts/drafts. Record actual contact/customer outcomes manually. No mail or publication API is invoked.
6. An optional weekday Sales research schedule uses the existing native Work scheduler. It queues a new scoped plan only when no earlier research remains open, and keeps a deterministic daily identity so retry does not duplicate it. Pause from Sales or Scheduler. The schedule does not automatically launch an agent; unattended launch requires separate standing permissions and a configured runner. A local schedule runs only while DevDeck is running. Work owns the schedule, so disabling the business UI does not cancel previously scheduled Work; pause it in Scheduler if needed.

## Boundaries

- Sales records are local SQLite settings indexed by vault identity and product node; existing Work items, workflow templates, run receipts and checkpoints are kept by the existing Work ledger. Nothing writes into source repositories or changes GitHub issues.
- Observed sessions use bounded local metadata and project path verification. They are last seen, not live execution state. Only user-selected output/receipt is stored. No transcript collection, cloud Codex task listing, automatic resume, or external session cancellation is added in this pilot.
- Live public web research requires a configured runner with web access. This branch does not grant browser/shell/mail access or put API keys into the workspace. Existing manual sessions can supply reviewed results. Sales approvals are draft approval, not permission to send.
- No customer, lead, marketing campaign, outgoing message, or actual PageUsher work item was created by test fixtures.

## Verification

- Isolated real React shell: `node harness/check-business-workspace.mjs` using the established harness Vite config, synthetic IPC, and a fresh browser context. Covers product scope, customer profile, research creation, scheduling, import, qualification, exact draft review and observed-session receipt.
- Native: `cargo test --offline --lib sales::tests`, `cargo test --offline --lib business_sessions::tests`. Covers evidence and transition validation, stale revision, duplicate websites, no deletion, project-scoped metadata with synthetic logs.
- `node node_modules/typescript/bin/tsc -b`, frontend build, plugin lifecycle tests, feature regression and Analytics. Windows debug binary built locally. Actual native app is rebuilt and opened using the owner's original data. Full live PageUsher research run and unattended execution are not certified.
- The old design/astryx/check-workspace-layout.mjs asserts no structural changes on the styling-only branch; this new branch deliberately changes Rail and Today. BottomBar.tsx and App.tsx remain byte-identical to the prior Astryx tip.
