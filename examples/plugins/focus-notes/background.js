// Runs in a dedicated worker while this plugin is enabled, even off-menu.
// No Node.js, direct Tauri access, filesystem or network APIs are provided.
devdeck.onCommand('example.focus-notes/open', async () => {
  await devdeck.openPage('example.focus-notes/notes')
})
devdeck.start()
