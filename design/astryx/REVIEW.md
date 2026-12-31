> Current scope: styling only. The recommendations below are discussion items, not authorization to change layouts or functionality.

# DevDeck redesign review — preserve capabilities

**Decision:** Restyle the real app, not replace it with a second implementation. The standalone prototype is an earlier concept only. Review the actual components via [local fixture](http://127.0.0.1:5199/harness/plugins.html); the fixture uses the real shell, plugins and page components but mock Tauri IPC. The Windows app uses the same restyled source with its normal native backend.

## First pass (on the design branch)

- Figtree, Astryx's locally bundled neutral-theme font. Dark/light default palettes match the approved direction: Astryx Neutral surfaces and accent, readable secondary text; preserve the six other selectable themes and stored IDs.
- Consistent controls, focus, semantic status badges, shared headings, quieter navigation, fewer decorative gradients, without changing the original shell or page layouts. Current plugin routes, groups, ordering, visibility, settings, native menus, approval paths, data and workspaces are retained.
- Keep the actual React components and controllers. Do not copy the sample mock data, fabricated actions, or duplicate navigation into the product. Do not change permissions, backend, persisted schemas, IDs, data or feature availability for cosmetic reasons.

## Recommendations for discussion (proposals only; decisions remain)

| # | Area | Preserve | Recommendation |
| --- | --- | --- | --- |
| 1 | Navigation | Configurable/reorderable menu, expanded/collapsed and resizable rail, recent spaces, team shortcuts, Settings recovery, badges. | One active indicator per leaf; agree on plain-language group names. Use existing menu preferences rather than hard-coding defaults. Keep tools collapsible; avoid a second project selector. Consider a command finder over existing plugin commands, not duplicate feature pages. |
| 2 | Today | Briefings, needs-attention, activities, reminders, agenda, connections, scope, composer and business/life context. | Lead with action and deadlines. Compact summaries link to their owners; retain the urgent time-limited approval mechanism. Collapse optional roll-ups only after confirming they contain no unique actions. |
| 3 | Work | Goals, board/list, team and goal filters, task detail, workflow steps/runs, evidence, review and history, message/coordination views. | Use a stable list/board toolbar, one work-item detail panel and an unambiguous activity timeline. Keep review available in context, but link to the same decision record rather than introducing another queue. |
| 4 | Chat | Conversation tabs, participants and providers/models, voice, file/context/tools, approvals, assistant run panel and history. | Give the conversation more width; group composer extras, keep engine/model/attachment states visible, and show detailed run/context panels on demand. |
| 5 | Spaces | Tree, workspaces/solutions, Dockview tabs and layout persistence, documents, editors, terminals, project setup, commands/services. | Treat Spaces as a working environment, not a summary dashboard. Keep resizable explorer and actual tabs. Clarify current scope; use the space switch once, with context breadcrumbs inside. |
| 6 | Inbox | Requests, approvals, conflicts, schedules and all existing filters/actions; never hide urgent approvals. | A decision-first list with detail/context and one obvious action. Group processed items separately. Today and Work open the same record. Clarify how Inbox utilities relate to the bottom Processes/Logs panels. |
| 7 | Mail | Multi-account and folder sidebar, conversation reader, compose, contacts, search, sync states, archive/delete/link reviews. | Keep three-pane layout. Simplify toolbar into one search and clear account status; secondary actions in reader/menus. Preserve compose/draft recovery, actual controls and account error details. |
| 8 | Calendar | Layered sources, range and view navigation, event editing, one-offs, calendar filters and hour-height control. | Use one clear date toolbar and labeled source layers; reveal event details without leaving the current date. Do not flatten calendar to a week-only mock. |
| 9 | GitHub | Repository selection, issues, PRs, commit/check/troubleshooting details, refresh, filters, linked work and chat. | Keep repository feed and selected detail; cross-link work instead of keeping an independently invented task status. Keep actual check results and errors. |
| 10 | Agent Library | Manager and agent directory, roles, teams/builder, runs/assignment, permissions and context. | Separate managing an agent from designing a team, and link to Work for runs. Make runtime/availability and allowed capabilities explicit. Keep settings and permissions visible. |
| 11 | Connectors | Catalogue, bindings/scopes, setup, diagnostic and status, credential flows, connector management. | Start with installed/connected, then discovery. Compact cards with one action plus details, last checked/errors visible. Don't conflate enabled with connected. |
| 12 | Connections (databases) | Multiple connections, configuration editor, reachability check, SQL/query/history and connection scope. | Consider display label Databases to distinguish from Connectors. Keep split explorer/editor and explicit target. Never simplify away execution and security context. |
| 13 | Operations | Live service/terminal status, start/stop, logs, warnings and errors, active agents. | Make Operations the service/terminal control room. Align the old Dashboard/Home wording in Today, Inbox and Operations with the current Operations label. Today gets links to exception summaries, not a second operator console. Keep start/stop and exact error/log access. |
| 14 | Machine | Package snapshot/install/configuration, manifest/export/import, toolchain, elevation status. | Use compact installed/available filters and operation history; clear destructive and admin actions. Distinguish machine software from agent tools, plugins and connectors. |
| 15 | Stash | Clipboard capture, pinned/search/category/tag/project filters, note/code/attachments, edit/delete, protected content. | Dense search/list/preview rather than many competing cards. Keep item type and sensitivity clear; no unmasking or auto-copying secrets. |
| 16 | Community | Discovery, installed skill/tool library, scoped permission grants, install review, repository info. | Distinguish Discover from Installed and show trust/permissions before any install. Link to Agent Library/Connectors where relevant rather than duplicate maintenance. |
| 17 | Analytics | Usage by model, speaker, space, periods, unreported data and refresh/failure states. | Keep as reporting/tool page; use one coherent period selector and chart/table with unknowns visible. Avoid adding another general dashboard. |
| 18 | Settings | General, vault, development, data, providers, notifications, design, plugins and the existing recovery path; external plugin package review/update/rollback/uninstall; hide vs disable, grouping/order. | Group by intent; flatter plugin rows with expandable details. Separate Show in menu from Enabled, retain exact stopping/ready/failed state and explain dependencies. Keep independent settings and permissions discoverable. |
| 19 | Shared controls | Native title bar and drag/window controls, global hotkey/widget, bottom adjustable logs and processes, notification center, accessible keyboard/focus. | Keep native controls; standardize dense and normal button sizes, context/toolbars, empty/loading/error states and state icons. Eliminate purely decorative noise, never necessary commands. |
| 20 | Delivery | All real dependencies and native functionality; no change to runtime or live user data. | Validate each existing user workflow with the real components and mock IPC, then Windows debug with an approved test scope. Check keyboard, light/dark, narrow docking, external plugin lifecycle, no false-green status. Merge only after approval. |

Suggested review order: (1) Today/Work/Inbox boundaries; (2) Spaces/Chat workflow; (3) navigation groups and plugin lifecycle; (4) individual functional screens. Do not treat these as permission to delete a feature or merge branches.
## Verification notes (31 December, Windows)

- Actual frontend TypeScript and production Vite build passed with the installed toolchain. Fonts are bundled; the branch adds no new dependency beyond the earlier preview commit.
- 29 plugin registry unit tests passed. The actual-feature browser checks cover all bundled features, recovery, menu changes, retained dock layouts and unsent mail drafts. Analytics/settings and eight external-plugin browser tests passed (fixture IPC, including lifecycle review/disable/rollback).
- Captured all 17 real destinations in both themes: 34 successful screenshots with no browser exceptions, document overflow or external requests in that walkthrough. All eight palettes, keyboard/theme persistence, input accent checks, page header fit, mail switching and Work runs/history passed their targeted fixture tests. The completion workflow passed using the existing script with only its hard-coded fixture server/Chrome path redirected.
- Legacy check-design-system, check-work-page, check-team-builder and check-agent-library scripts stopped at obsolete or unmatched controls. In particular, the old Work workflow dropdown and GitHub issues tab are absent from the earlier source too; current Work history, completion and visibility suites pass. These scripts are not counted as green and need reconciliation against the current product before release.
- None of these is a live native database, mail, agent or terminal acceptance test. A clean lockfile installation remains a separate prerequisite before merge.
### Structural pass — 31 December, after user review

Superseded: the shared shell, actual app actions dropdown, page finder, rail grouping, workspace/console frame, Today agenda and composer placement, compact Work list with retained board, Inbox requests, Mail reading layout, and plugin manager presentation were implemented using the original controllers and pages. The finder never enables plugins or executes arbitrary commands. Existing routes, persisted menu customizations, native approvals, dock persistence, data and connections are retained. Further reduction of overlapping dashboard roles and optional pane content remain for review, not automatically removed.

Historical validation: type-check, production Vite build, nine structural checks (including protected page availability and real populated Work item detail across both layouts), 34 real screen/theme captures and nine existing browser suites pass with mocked IPC. Prior unmatched legacy tests and live Windows/native acceptance remain outstanding; no merge or data mutation.

### Priority 1 (approved 31 December)

- Calendar action and current/selected date styling use the current theme accent; semantic calendar-layer colors are retained.
- Operations, Agents & Teams and Databases headings align with their navigation labels. Plugin IDs, routes and menu settings are unchanged.
- Fixed malformed characters in agent/team and repository search/loading labels. Compact controls and consistent heading sizes; actionable empty-state copy for Work, Databases, Operations and Community.
- No change to the original bottom utility bar, shell, native code or data. The updated actual debug app uses the existing local profile.
- Priority 2 workflow changes remain proposals for review.
