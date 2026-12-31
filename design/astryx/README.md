# DevDeck / Astryx design direction

## Current review: real DevDeck components

The user rejected both the sample prototype that simplified capabilities and the first visual-only restyle. The current branch restructures the real workspace and preserves the existing features. The live application source now uses the Astryx neutral-theme bundled Figtree font and the preview's quiet charcoal/light palettes, existing semantic tokens, flatter real pages, refined shell, and responsive plugin settings. All 16 bundled plugins plus core Settings still render their existing controllers, routes, native interfaces, dock layout and permission boundaries. Alternate themes remain selectable. This is an Astryx-inspired visual adaptation, not a wholesale conversion of every interactive primitive to Astryx components.

For safe visual review, use the existing fixture server (mock IPC, actual app shell and page components):

    node node_modules/vite/bin/vite.js --config vite.harness.config.ts --host 127.0.0.1 --port 5199 --strictPort

Open **http://127.0.0.1:5199/harness/plugins.html**. Data and command results are fixtures, not live accounts. The normal DevDeck frontend build includes the same style changes: `tsc -b && vite build`. Full native Windows debug functionality still needs verification before merge. The old port 5188 concept below is archived for comparison; it is not the current review entry.

Review the recommendations in [REVIEW.md](./REVIEW.md). Run the real-page visual regression with `node design/astryx/check-real.mjs` (set CHROMIUM_PATH to installed Chromium if necessary). This checks each actual page in dark and light, Figtree availability, shell overflow and zero browser exceptions or external requests.


### Structural redesign

- One framed application canvas, with the original docked contextual sidebar and the original collapsible/resizable console inside it. The rail remains visible independently of console height.
- The branded application menu contains every original File, View, Build and Help action; a centered Astryx Button opens the real page finder, including hidden-but-enabled pages. Search, Ctrl+K, keyboard selection, Escape and focus recovery; no arbitrary plugin commands run.
- Grouped rail, pinned Settings, team/recent shortcuts, persisted navigation ordering and resize/collapse still supported.
- Today is decision-first with a real Ask Dev entry at the top and agenda alongside activity; Work has a compact list with the original board still available, using the same cards, detail and controls. Inbox, the Mail reader/list, and plugin manager are reorganised while retaining their actual data and controls.
- All other existing feature pages render within the new shared shell and palette. This remains a branch for visual review and further page-specific improvements, not a production release.

Run `node design/astryx/check-workspace-layout.mjs` for the nine structural checks. The 34-page dark/light walkthrough still passes. Existing feature/plugin/isolated external package, mailbox switching, Work history, sidebar, six-theme page consistency, appearance and accent checks pass on this revision. The prior unmatched legacy tests and exact lockfile/native acceptance remain separate before merge.
## Historical standalone concept
Single interactive review of the **complete app**, using actual pinned Astryx React components in an isolated browser entry. This is **not** a replacement live app; every record and mutation is synthetic, and there are no Tauri calls. The original plugin architecture, SQLite, credentials, approvals, real agent sessions, Dockview and terminals remain untouched.

## Open

From the normal DevDeck checkout on the design branch:

    npm install
    npm run design:astryx

Open http://127.0.0.1:5188. Build independently with `npm run design:astryx:build`.

## Information architecture

- Today: a short daily agenda and links into pending decisions. No second work dashboard.
- Work: projects, task state, owners, review and run detail. Inbox owns approval decisions.
- Chat: conversations; agent definitions live in Agents; project documents are in Spaces.
- Spaces: project explorer and real document/terminal tabs only. No duplicate solution picker.
- Inbox: the only decision queue; changing a decision updates its linked Work item.
- Mail and Calendar: communication, not copies of the agent inbox.
- Integrations (existing Connectors): service access; Databases (existing Connections): query and database resources.
- Operations: running processes; Machine: installed tools and setup.
- Agents: definitions; Explore (Community): discover optional packages; Settings > Plugins: installed lifecycle and menu configuration.
- GitHub: repository and PR context, not a second task queue.
- Stash: captured material. Analytics: historical aggregates, not another live dashboard.

All original features remain represented using their stable plugin IDs. Settings stays reachable even with every plugin off. Preview groups are a proposal, not a change to persisted menu preferences. Existing historical designs remain for reference; this branch introduces a single canonical review entry instead of extending the old canvases.

## Integration after design approval

Pin Astryx, scope its reset and theme alongside the existing Tailwind tokens, migrate shared controls first, then plugin pages. Retain native window controls, keyboard/dock/terminal behavior, all feature lifecycle and security boundaries. External packages may receive a small approved token contract, never privileged host access. Test actual native entry points and existing plugin tests before replacing live UI.

## Verification

Run the independent type check, production browser bundle and browser test:

    npm run design:astryx:typecheck
    npm run design:astryx:build
    npm run design:astryx:check

The last command expects the preview server to be available on loopback port 5188. On Windows it uses installed Chrome; otherwise install Playwright Chromium or set CHROMIUM_PATH. It checks all 16 feature routes plus Settings, task-to-decision state, plugin visibility vs activation, local draft and chat, workspace routing, theme, compact viewport and zero external requests. Screenshots and results are written to the ignored .artifacts/astryx directory.

The current Windows browser run passed ten checks with no page errors or remote requests. The strict preview TypeScript check passed. The existing DevDeck desktop process was not stopped. These are design-preview checks only, not native integration, access-control or production acceptance tests. npm could not reify the exact lock while the running native build held a native dependency open, so the final browser run uses the installed toolchain; a clean npm ci is still recommended before merging.
