# External plugins

DevDeck can install self-contained local plugin packages from **Settings →
Plugins → Install external plugin**. No rebuild or Node.js installation is
required. This is DevDeck's package format; Paperclip/npm packages and native
executables are not supported by this runtime.

## Install and manage a package

1. Choose an unpacked folder, or enter its path. It must contain
   `devdeck-plugin.json` and its declared HTML/JavaScript files.
2. Click **Review package**. Check the identity, version, contributions and
   requested capabilities. Local packages are not signature verified.
3. Click **Install reviewed package**. The desktop host reads and validates the
   files again, rejects changes since review, and saves a package snapshot in
   the application database. Installation executes no plugin code.
4. Enable the installed plugin in its card. Its pages, commands, preferences and
   menu controls become available immediately. Settings stays outside plugins.

For a working example, install the folder
[`examples/plugins/focus-notes`](../examples/plugins/focus-notes/devdeck-plugin.json).
It contributes a notes page, a preferences page and an Open command handled by
its background worker. Its notes are browser-local preferences, rather than
vault documents or credentials.

New packages and updates start disabled. To update, disable the plugin and
review a package with the same ID and a different version. The current package
remains intact if validation or saving fails. The previous installed snapshot
is retained: **Restore version …** swaps it back while disabled. Restoring also
preserves the replaced snapshot, so the operation is reversible.

Disablement destroys page frames and the background worker, revokes host
requests and removes contributions. Hiding a menu entry leaves the worker
enabled. The desktop saves enablement independently of browser navigation
preferences; a stale browser enablement mirror cannot resurrect a disabled
package. Changes notify other open DevDeck windows; polling provides recovery
if a notification is missed. Background startup runs again after an application
restart when the package is enabled, so author startup code to be idempotent.

Uninstall is available while disabled and when no enabled plugin requires it.
It removes the current and previous package snapshots. Menu overrides and
plugin preferences survive, so reinstalling the same ID can restore them. Saved
page destinations show recovery instead of breaking the shell. Invalid stored
packages are quarantined and can be removed from Settings without preventing
healthy plugins from loading.

## Package contract

```json
{
  "id": "example.feature",
  "name": "Example feature",
  "description": "A self-contained feature.",
  "version": "1.0.0",
  "apiVersion": 1,
  "runtime": "external",
  "capabilities": [],
  "requires": [],
  "pages": [
    { "id": "example.feature/overview", "title": "Example", "entry": "page.html", "group": "tools", "order": 100 }
  ],
  "settings": [],
  "commands": [
    { "id": "example.feature/open", "title": "Open Example" }
  ],
  "background": "background.js"
}
```

Use namespaced lowercase IDs. `devdeck.*` is reserved for built-ins. Contribution
IDs must start with the package ID and have a unique lowercase local name.
The host rejects incompatible API/runtime values, unknown capabilities,
unexpected manifest fields, missing dependencies and dependency cycles.
Required plugins must be enabled before enabling this package. Enabled
dependents block disabling or removing their requirement, including built-ins.

Pages and settings declare `.html` entries. Page sections are `primary` (Main),
`shared` (Shared) and `tools` (Tools); the default is Tools. Order defaults to
100 and must be between -10000 and 10000. Users can override both in Settings.
Commands require a `.js` background entry and a matching handler. `background`
is optional for packages without commands. At least one contribution is required.

Entries must be UTF-8 regular files inside the selected folder. Absolute paths,
parent traversal and symbolic links are rejected. Files are bounded to 512 KiB
each, the manifest to 64 KiB and total entry content to 2 MiB. Limits are eight
pages, four settings pages, sixteen commands, sixteen dependencies and thirty-two
installed external packages. Only declared entries are copied into the snapshot;
unrelated folder contents and package-manager scripts are never executed.

## UI and worker API

Bundle UI assets into self-contained HTML with inline styles and scripts. The
host injects `globalThis.devdeck` before package scripts. Host calls are async:

```js
const note = await devdeck.preferences.get('note') // string or null
await devdeck.preferences.set('note', 'A small next step')
await devdeck.openPage('example.feature/overview')
await devdeck.runCommand('example.feature/open')
```

Preferences are scoped to the package ID. Keys use lowercase letters, digits,
dots and hyphens, beginning with a letter. Values are strings, at most 8192
characters; the package has at most 128 keys and 64 KiB of serialized preference
characters. Do not store credentials or vault knowledge here. This first version
does not provide secrets, vault access, arbitrary IPC, agent tools or connectors.

The optional `usage.read` capability exposes
`await devdeck.usage.read(days)` for whole-number periods from 1 to 365. It returns
the same usage-report shape as bundled Analytics. The desktop verifies current
saved enablement and capability before reading usage, and the browser rejects
results after revocation. Undeclared capabilities and foreign page/command IDs
are rejected. Capability grants do not grant agent authority.

Background entries run in a dedicated Web Worker, with no DOM or Node.js APIs.
Register handlers and call `start()` after initialization:

```js
devdeck.onCommand('example.feature/open', async () => {
  await devdeck.openPage('example.feature/overview')
})
await devdeck.start()
```

The worker's `start()` message is the activation handshake. Startup and commands
have ten-second deadlines. An uncaught worker error or command timeout tears
down that plugin, saves disablement and exposes Retry/rollback in Settings.
Each context allows sixteen pending calls and sixty host requests per second;
host request arguments are bounded to 16 KiB. Host writes that already completed
are not undone by disablement. Do not recursively invoke a command from itself.

## Isolation and limits

The host never imports external React/JavaScript into its own module graph.
UI frames use `sandbox="allow-scripts"` without same-origin, forms, popups,
downloads or top navigation. A host-supplied CSP precedes package HTML, blocking
network fetches, remote scripts/styles and nested frames. Background workers
inherit that policy. The private MessagePort accepts only the declared scoped
API; raw Tauri commands are not exposed by the bridge. DevDeck does not grant
remote origins access to native commands.

Install code from authors you trust. Browser document isolation is not an OS
process sandbox or a guarantee against CPU/memory exhaustion; UI JavaScript can
still make its renderer unresponsive. The content digest detects changed bytes,
not publisher identity or authenticity. This runtime does not support external
network integrations, signed marketplaces, npm resolution, native process
plugins, package-supplied migrations or arbitrary host/provider extensions.

## Validation

`npm run test:plugins` covers registry integration and persistence failures.
`cargo test --manifest-path harness/plugin-core/Cargo.toml --locked` exercises
the production package validator against real files and SQLite, along with the
native lifecycle tests. `harness/check-external-plugins.mjs` exercises the real
Settings flow, sample frames, worker and bridge in Chromium; package persistence
IPC is mocked there. The browser suite runs in CI alongside existing plugin
checks. Desktop command compilation and native tests remain separate checks.
