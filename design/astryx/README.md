# DevDeck / Astryx design direction

## Current review: real DevDeck components

The current direction is **styling only**, not a structural redesign. All real page layouts, navigation, menus, dock and bottom utility bar match the original plugin build (ae206f64). The Astryx Neutral 0.7.36 palette and bundled Figtree are adapted to the existing DevDeck tokens. Dense desktop surfaces use smaller shared radii, quieter borders, and compact controls. Alternate themes and all real feature controllers are retained. Sample mail uses a generic example user; no live account is changed.

For safe visual review, use the existing fixture server (mock IPC, actual app shell and page components):

    node node_modules/vite/bin/vite.js --config vite.harness.config.ts --host 127.0.0.1 --port 5199 --strictPort

Open **http://127.0.0.1:5199/harness/plugins.html**. Data and command results are fixtures, not live accounts. The normal DevDeck frontend build includes the same style changes: `tsc -b && vite build`. Full native Windows debug functionality still needs verification before merge. The old port 5188 concept below is archived for comparison; it is not the current review entry.

Review the recommendations in [REVIEW.md](./REVIEW.md). Run the real-page visual regression with `node design/astryx/check-real.mjs` (set CHROMIUM_PATH to installed Chromium if necessary). This checks each actual page in dark and light, Figtree availability, shell overflow and zero browser exceptions or external requests.


### Scope guard

Do not change page structure, navigation, panel placement, menu contents, feature behavior or business logic in this design branch. The earlier framed workspace and page restructuring were reverted at the user’s request. Proposed information architecture improvements belong in REVIEW.md and require separate agreement.

Native Windows validation and exact lockfile install remain separate before merge.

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
