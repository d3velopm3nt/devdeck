# DevDeck plugin architecture

Status: all 16 main feature interfaces are bundled plugins with native lifecycle
ownership. Settings also installs self-contained external UI packages with
isolated pages and dedicated background workers. See [external package authoring](EXTERNAL-PLUGINS.md).

## Implemented foundation

- `src/plugins/sdk.ts`: versioned manifests, typed host APIs and contribution
  contracts for pages, settings and commands.
- `src/plugins/registry.ts`: transactional activation, validation, dependency
  checks, health snapshots, teardown, timeout handling and command dispatch.
- `src/plugins/runtime.ts`: the bundled plugin catalogue and host adapters.
- `src/plugins/catalogue.ts` and `builtins.ts`: the other 15 feature definitions,
  stable legacy routes, lazy page/sidebar loaders and feature-owned shell views.
- `src/plugins/PluginSurface.tsx`: generic page rendering, local error boundaries
  and recovery for failed, disabled or missing plugins.
- Settings → Plugins: enablement, health, capabilities, dependency blockers,
  contributed commands and contributed preferences, plus menu visibility,
  section, order and reset controls for each available page.
- `src/plugins/menu.ts`: validated, persisted menu overrides independent of
  plugin activation and page availability.
- `src/plugins/analytics/`: the migrated usage/cost page, a default-period setting
  and an Open Analytics command. Existing `analytics` destinations are migrated.
- `src/plugins/native-services.json`: shared ownership catalogue consumed by the
  desktop host and Settings.
- `src-tauri/src/plugin_lifecycle.rs`: native admission, cancellation, inherited
  task ownership, restart fencing and health snapshots.
- `src-tauri/src/native_plugins.rs`: durable enablement, IPC guards and teardown;
  `plugin_process.rs` cancels/reaps child processes and tracks output readers.
- `src-tauri/src/external_packages.rs` and `external_plugins.rs`: validated local
  package snapshots, durable enablement, dependency checks, updates and rollback.
- `src/plugins/external.tsx`, `externalBridge.ts` and `ExternalPluginInstaller.tsx`:
  runtime discovery, isolated documents/workers and the scoped MessagePort bridge.

## Migrated features and core boundary

Today, Work, Chat, Spaces, Inbox, Connectors, GitHub, Calendar, Mail, Agent Library,
Operations, Connections, Stash, Machine, Community and Analytics each have a
stable plugin ID, enablement, menu controls and an Open command. Community starts
hidden in the menu, preserving its previous advanced-tools placement, and can
be made visible from Settings. Main, Shared and Tools all use registry entries;
Settings is permanently available outside the registry.

The migration covers the application interfaces: pages, contextual sidebars,
Mail/connection dialogs and their UI subscriptions/cache hydration. The GitHub
UI's fetch interval, Stash UI listeners/context updates and Mail sync listeners
now unmount with their owning plugins. Settings includes a searchable catalogue.

Disabling closes native admission first, requests cancellation, then unmounts
the interface. Settings reports **Stopping** while owned work remains, and
**Stopped** only once all ownership leases have been released. Restart is blocked
while draining. Hiding a menu entry never changes native admission.

| Plugin | Owned native work |
| --- | --- |
| Work | Manager schedules, workflow continuations, agents and CLI workers |
| Chat | Assistant turns and the opt-in Companion bridge |
| Spaces | PTY sessions, project setup and discovery |
| Connectors | Feed requests |
| GitHub | Issue monitoring, briefings, Git and account requests |
| Calendar | Task schedules, reminders and deadline scans |
| Mail | IMAP/SMTP, extraction, sign-in and diagnostics |
| Agent Library | Team planning |
| Operations | Process statistics and managed services |
| Connections | Database query/test processes |
| Stash | Clipboard listener, screenshot/OCR watcher and retention |
| Machine | Package operations |
| Community | MCP clients and community library operations |

Today, Inbox and Analytics currently own no native background loops. Platform
listeners unregister on stop; managed child processes are cancelled and reaped.
Blocking network/model requests, OCR and package installers that cannot safely
be interrupted retain ownership until completion. They cannot launch follow-up
work after cancellation; Settings continues to report stopping rather than
claiming immediate termination. Disabling does not undo completed external
writes, remove accounts, uninstall software or delete data.

Workspace identity, credentials, storage, approval enforcement, audit/logging,
core setup and recovery remain host services. Their explicit administrative
operations remain available in Settings. Built-in implementations remain trusted
Rust modules, rather than separately loaded binaries or an OS sandbox.

Spaces owns the Explorer and persistent document surface. The surface stays
mounted when switching to another feature, but is unmounted when Spaces is
disabled. Its `beforeDisable` hook flushes the layout first; a failed flush
prevents disablement. Re-enable restores the layout; terminated terminals and
services require explicit restart. Work, Chat, Mail, Today and GitHub document views
have feature guards, preserving saved tabs while showing disabled-state recovery.

Legacy feature implementations are trusted adapters around their existing
stores and IPC, not rewritten standalone SDK packages. Analytics uses the
capability-gated usage facade. Existing native permission checks still apply;
plugin admission supplements these checks; it is not an authorization sandbox.

Native enablement is authoritative in the application database under
`native_plugins.v1` and loads before windows or feature workers start. The first
bootstrap migrates existing UI enablement once, saving it before starting work.
Afterward a stale WebView cannot resurrect disabled services. Missing/corrupt
native state starts services disabled, with corrupt/read failures reported for
recovery. Failed writes leave native admission unchanged. Menu and plugin UI
preferences remain namespaced localStorage; credentials are unchanged.

## Configuring the menu

Open **Settings → Plugins → Menu** on an enabled plugin. Each contributed page
has a **Show in menu** toggle, a **Section** choice (Main, Shared or Tools), an **Order**
field and **Reset to defaults**. Visibility and section changes save immediately.
Enter an order and press **Save order** or Enter to apply it; lower whole numbers
appear first within that section. Defaults generally use 10, 20, 30 and so on.
Ties preserve registration order.

Hiding a menu entry keeps its page, commands and capabilities available. A hidden
page can still open through a plugin command or a restored destination. Disabling
a plugin also stops its native work. Preferences survive disable/re-enable and
restarts; enable a disabled plugin to edit its menu entries.

Menu overrides live in `devdeck.plugins.menu.v1` in localStorage, keyed by page
ID, separately from enablement and plugin-owned preferences. They override menu
defaults without changing the plugin definition. Overrides for temporarily missing
pages are retained. Reset removes the override and restores the current defaults.
A failed save leaves the current menu unchanged and shows an error. Corrupt menu
preferences fall back to visible defaults with a warning; they do not disable
plugins. A subsequent successful edit or reset replaces the invalid saved value.

Bundled plugins receive their declared supported host capabilities. Every host
usage read checks that capability, validates its period, and rejects results
after revocation. In-flight native reads may finish; their results are discarded
after disablement. This is API discipline for trusted code, not a sandbox.

SDK registration of arbitrary background jobs, connector/adapter providers, agent tools,
new document types and native executable workers below remain future
work. Registration cleanup is synchronous; an optional async `beforeDisable`
hook can flush UI state before persisted enablement changes.

Run `npm run test:plugins` for registry tests, and
`HARNESS_URL=http://127.0.0.1:5199 node harness/check-plugins.mjs` with the Vite
harness running and Playwright available for real-shell browser checks. Run
`harness/check-feature-plugins.mjs` as well for all migrated views, legacy links,
sidebar/dialog teardown, layout restore, Main menu customization and all-disabled
startup recovery. `harness/check-native-plugins.mjs` covers stopping, restart
fencing, persisted disablement and menu independence. Native IPC is mocked in
browser suites. `cargo test --manifest-path harness/plugin-core/Cargo.toml --locked`
tests the production lifecycle and real child cancellation without a desktop;
the full native suite covers persistence and existing engines.
`harness/check-external-plugins.mjs` covers local installation, isolated runtime
execution, menu changes, cross-window disablement, updates, rollback and removal;
its package persistence IPC is mocked, while Rust tests use real files and SQLite.
These checks run
in CI. Screenshots and results are written beneath `.artifacts/plugins/`.

## Goal

Make DevDeck a stable local-first host whose features can be added, enabled,
disabled and eventually installed independently. A feature may contribute UI,
commands, agent tools, connectors or background work through explicit contracts.

Paperclip AI is the confirmed reference. Its
[plugin authoring guide](https://github.com/paperclipai/paperclip/blob/master/doc/plugins/PLUGIN_AUTHORING_GUIDE.md)
provides useful precedents: manifests, worker APIs, capability declarations and
shared UI components. DevDeck needs a host adapted to Rust/Tauri and Windows.

## Core and features

The core owns application startup, windows, navigation composition, document
layout, workspace identity, plugin lifecycle, host APIs, approval enforcement,
credential access, logging and storage boundaries. It must start and present
Settings and plugin recovery even when every optional feature is disabled.

The migrated feature interfaces and native owners are listed above. New native
operations must enter their owner's lifecycle before side effects, retain the
lease through spawned work and output readers, and check cancellation between
steps. Permanent loops use the managed supervisor and cancellable waits. Parked
supervisors retain no task lease and do no feature work. Agent dispatch preserves
the calling feature's ownership as well as each tool's existing safety checks.

Distinguish three extension roles:

- A feature plugin extends DevDeck with behavior and application surfaces.
- A connector supplies an external service through the existing connector policy.
- An agent adapter supplies an execution provider through the existing runtime.

A plugin can contribute either of the latter two. Existing MCP support remains
the way to consume MCP tools; an MCP server alone does not register a UI page.

## Initial implementation boundary

Bundled, trusted TypeScript feature modules register at build time.
Analytics uses a narrow Rust-backed host facade. Legacy features retain their
existing trusted IPC adapters while their shell contributions move to the
registry. External packages use their own runtime below; neither runtime requires
Node.js on an installed user's machine.

External packages use `runtime: "external"`, API version 1, declarative pages,
settings and commands, and local self-contained HTML/JavaScript entries. They
are installed from a reviewed folder snapshot, stored in SQLite, and discovered
at runtime. Pages use opaque-origin sandboxed iframes; background JavaScript runs
in a dedicated Worker inside an isolated frame. The host passes a private
MessagePort, validates method arguments and scopes every operation to its owner.
Packages cannot register arbitrary Tauri commands, native executables or React
imports into the host. See the external guide for the concrete protocol and limits.

Bundled React code and native workers are trusted code. Capability checks on
host calls are not an OS sandbox. External native workers must be described as
trusted installs unless an enforced sandbox is separately implemented. Never
expose Tauri IPC directly to external plugin UI; use an isolated surface and a
validated, scoped bridge before supporting that runtime.

## Plugin contract

Each manifest declares a globally unique ID, package version, host API version,
runtime, entry points, required plugin dependencies, requested capabilities and
contribution metadata. Every contribution ID is namespaced by its owner.
Reject duplicate IDs, unknown capabilities, incompatible API versions, missing
dependencies and dependency cycles before activation.

The host supports these contribution points incrementally:

| Contribution | Host responsibility |
| --- | --- |
| Navigation and pages | Placement, selected destination and missing-page fallback |
| Contextual sidebars | Render beside the selected page, outside document tabs |
| Documents | Dock registration, serialization and unavailable-plugin placeholder |
| Settings | Common layout, configuration validation and secret references |
| Commands | Argument validation, dispatch and availability |
| Agent tools | Existing ToolService permissions, approval and connector bindings |
| Connectors and adapters | Existing account, policy and runtime contracts |
| Events and jobs | Scoped delivery, cancellation, health and execution ownership |

Activation receives a host context and a disposable registration collection.
The context exposes only versioned interfaces for contributed functionality;
plugins do not import the app's Zustand stores or reach into core internals.
Host-owned React controls expose theme tokens and common interaction patterns.

Plugin capability grants describe what a plugin may request. Agent authority
is checked independently at execution: a plugin grant never grants an agent
access, and a tool grant never grants a connection. Rust validates privileged
operations and derives agent/project identity from the executing session.

## Lifecycle and persistence

Persist desired enablement separately from observed runtime health. Use states
such as disabled, starting, ready, stopping and failed, with a visible reason.
Register contributions only after successful activation; roll back partial
registration on error. Dispose subscriptions, timers and commands on shutdown.

Disabling stops admission of new work and drains or cancels owned work under
defined timeouts. Refuse disablement when safe termination of active work cannot
be established. Block removal while enabled dependents require the plugin.
Crash recovery must not automatically replay external writes. Retried jobs need
durable execution identifiers and idempotent handlers.

Disable preserves configuration and data. Uninstall and data deletion are
separate actions. Updates must check compatibility, preserve the previous
package and define migration recovery before enabling the new version.

Keep the existing storage split: space knowledge in the vault, user information
in the personal store, rebuildable indexes and plugin configuration in the
application database, credentials in Windows Credential Manager. Namespace
plugin-owned records; a plugin cannot run arbitrary migrations against core
tables. Each state declaration names its owner and retention behavior.

## Migration plan and completion criteria

Steps 1–5 are delivered for trusted bundled features, including native ownership
and durable enablement. Step 6 is delivered for local self-contained UI packages
and dedicated JavaScript workers. Analytics uses the bundled SDK; other built-ins
use trusted adapters. External native executables, registries and general host
tool/provider registration remain separate extensions.

1. Define the SDK types, manifest validator and registry. Verify collision,
   compatibility, dependency and partial-activation failures with focused tests.
2. Add host-rendered feature destinations to `src/shell/Rail.tsx` and
   `src/App.tsx`. Generalize the closed `RailView` list and restore logic in
   `src/store.ts` to accept registered IDs and handle missing destinations.
   Keep chrome outside Dockview. Extend `src/Dock.tsx` only for real documents.
3. Extract Analytics as the first bundled feature, after confirming its backend
   subscriptions and resource ownership. It must register through the SDK and
   disappear cleanly when disabled. Existing behavior must remain usable.
4. Add a Settings page listing manifests, enablement, health, capabilities and
   dependency blockers. Persist enablement and recover unavailable destinations.
5. Bind native feature engines to lifecycle admission and cancellation, retaining
   existing data and account ownership. Track draining work and persist enablement
   before starting services; preserve core recovery when every plugin is off.
6. Install reviewed local external packages: package layout, source and content
   digest, API validation, scoped worker protocol, UI isolation, failure recovery,
   disabled updates, rollback and an example plugin installed from disk.

The bundled milestone is complete when a new feature can add a page, settings
and a command through registration without modifying shell conditionals; it
can be disabled across restarts; and failures leave core navigation usable.
Runtime installation is complete only when an external example achieves the
same behavior without rebuilding DevDeck.

Validate implementation with `npx tsc -b`, `npm run lint`, relevant harness
checks, and Rust tests/clippy when backend code changes. Exercise disabled
saved destinations, unavailable dock documents, activation failure and restart.

## Adding a bundled feature

Create a feature directory under `src/plugins/`, export a `PluginDefinition`,
and add it to the catalogue passed to `PluginRegistry` in `runtime.ts`. Use IDs
of the form `publisher.feature/contribution`. Navigation and Settings consume
registrations automatically; do not add feature conditionals to the shell.

```tsx
import type { PluginDefinition, PluginViewProps } from '../sdk'

function ExamplePage({ host }: PluginViewProps) {
  return <p>Example preference: {host.preferences.get('example') ?? 'unset'}</p>
}

export const examplePlugin: PluginDefinition = {
  manifest: {
    id: 'example.feature', name: 'Example', version: '1.0.0', apiVersion: 1,
    description: 'An example bundled feature.', runtime: 'bundled', capabilities: [],
  },
  activate({ contribute }) {
    contribute({ pages: [{
      id: 'example.feature/overview', title: 'Example', icon: 'puzzle',
      group: 'tools', component: ExamplePage,
    }] })
  },
}
```

Keep feature data behind typed host APIs and use the shared controls in `ui.ts`.
Components can lazy-load; the host supplies Suspense and a render boundary.
Activation has a ten-second deadline and registrations become visible only on
success. Use `onDispose` for synchronous subscription cleanup. Keep native work
out of activation; a synchronous JavaScript loop cannot be interrupted by the
host's deadline. Required dependencies are plugin IDs with host API compatibility
checked per plugin; package version ranges are not yet supported. Host API
version 1 currently requires an exact version match.
