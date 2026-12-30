import type { PluginHost } from './sdk'

// This code runs inside the isolated document or its dedicated background worker.
// It has no imports from the app and receives only a scoped MessagePort.
const client = `
let port, seq = 0, connected;
const connection = new Promise(resolve => { connected = resolve });
const pending = new Map(), commands = new Map();
const request = async (method, args = {}) => {
  await connection;
  if (pending.size >= 16) throw Error('Too many pending plugin requests');
  return new Promise((resolve, reject) => {
    const id = ++seq;
    const timer = setTimeout(() => { pending.delete(id); reject(Error('Host request timed out')); }, 10000);
    pending.set(id, { resolve, reject, timer });
    port.postMessage({ kind: 'request', id, method, args });
  });
};
const connect = value => {
  if (port) return;
  port = value;
  port.onmessage = async ({ data }) => {
    if (data?.kind === 'response') {
      const task = pending.get(data.id);
      if (!task) return;
      clearTimeout(task.timer); pending.delete(data.id);
      data.error ? task.reject(Error(data.error)) : task.resolve(data.value);
    } else if (data?.kind === 'command') {
      try {
        const command = commands.get(data.command);
        if (!command) throw Error('Plugin command has no handler');
        const value = await command();
        port.postMessage({ kind: 'command-result', id: data.id, value });
      } catch (error) { port.postMessage({ kind: 'command-result', id: data.id, error: String(error) }); }
    }
  };
  connected();
};
globalThis.devdeck = Object.freeze({
  preferences: Object.freeze({ get: key => request('preferences.get', { key }), set: (key, value) => request('preferences.set', { key, value }) }),
  usage: Object.freeze({ read: days => request('usage.read', { days }) }),
  openPage: id => request('page.open', { id }),
  runCommand: id => request('command.run', { id }),
  onCommand: (id, handler) => { if (typeof id !== 'string' || typeof handler !== 'function' || commands.has(id)) throw Error('Invalid command handler'); commands.set(id, handler); },
  start: async () => { await connection; port.postMessage({ kind: 'ready' }); },
});
addEventListener('error', event => { connection.then(() => port.postMessage({ kind: 'error', error: String(event.message).slice(0, 1000) })); });
addEventListener('unhandledrejection', event => { connection.then(() => port.postMessage({ kind: 'error', error: String(event.reason).slice(0, 1000) })); });
`

const script = (value: string) => `<script>${value.replace(/<\/script/gi, '<\\/script')}</script>`

export function sandboxDocument(token: string, content: string, background: boolean): string {
  // This policy precedes all package bytes. A package cannot loosen it with
  // another CSP. No same-origin, popups, forms, downloads or top navigation.
  const policy = `default-src 'none'; script-src 'unsafe-inline' blob:; style-src 'unsafe-inline'; img-src data:; font-src data:; connect-src 'none'; worker-src blob:; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'`
  const bootstrap = background
    ? `const worker = new Worker(URL.createObjectURL(new Blob([${JSON.stringify(`${client}\nonmessage = event => { if (event.data === 'connect') connect(event.ports[0]); };\n${content}`)}], { type: 'text/javascript' }))); worker.onerror = () => parent.postMessage({ kind: 'devdeck-worker-error', token: ${JSON.stringify(token)} }, '*'); addEventListener('message', event => { if (event.source === parent && event.data?.token === ${JSON.stringify(token)} && event.ports[0]) worker.postMessage('connect', [event.ports[0]]); });`
    : `${client}\naddEventListener('message', event => { if (event.source === parent && event.data?.token === ${JSON.stringify(token)} && event.ports[0]) { connect(event.ports[0]); devdeck.start(); } });`
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${policy}"><meta name="referrer" content="no-referrer">${script(`${bootstrap}\nparent.postMessage({ kind: 'devdeck-connect', token: ${JSON.stringify(token)} }, '*');`)}</head><body>${background ? '' : content}</body></html>`
}

export function createSandbox(options: {
  content: string
  background?: boolean
  host: PluginHost
  title: string
  commands: readonly string[]
  command?(id: string): Promise<unknown>
  fail(error: Error): void
}) {
  const frame = document.createElement('iframe')
  frame.title = options.title
  frame.setAttribute('sandbox', 'allow-scripts')
  frame.setAttribute('referrerpolicy', 'no-referrer')
  frame.setAttribute('allow', "camera 'none'; microphone 'none'; geolocation 'none'; clipboard-read 'none'; clipboard-write 'none'; usb 'none'; serial 'none'")
  frame.style.cssText = 'width:100%;height:100%;border:0;display:block;'
  const token = crypto.randomUUID()
  frame.srcdoc = sandboxDocument(token, options.content, !!options.background)
  const channel = new MessageChannel()
  const pending = new Map<number, { resolve(value: unknown): void; reject(error: Error): void; timer: ReturnType<typeof setTimeout> }>()
  let closed = false, attached = false, sequence = 0, inFlight = 0, requests = 0, windowStart = Date.now(), readyDone = false
  let resolveReady!: () => void, rejectReady!: (error: Error) => void
  const ready = new Promise<void>((resolve, reject) => { resolveReady = resolve; rejectReady = reject })
  // Activation owns the rejection; a page frame uses the failure callback.
  void ready.catch(() => {})
  const timeout = setTimeout(() => fatal(Error('Plugin did not become ready within 10 seconds')), 10000)
  const dispose = () => {
    if (closed) return
    closed = true
    clearTimeout(timeout)
    window.removeEventListener('message', onConnect)
    options.host.signal.removeEventListener('abort', dispose)
    channel.port1.close(); channel.port2.close()
    frame.remove()
    rejectReady(Error('Plugin stopped'))
    for (const task of pending.values()) { clearTimeout(task.timer); task.reject(Error('Plugin stopped')) }
    pending.clear()
  }
  const fatal = (error: Error) => {
    if (closed) return
    rejectReady(error)
    dispose()
    options.fail(error)
  }
  const onConnect = (event: MessageEvent) => {
    if (closed || event.source !== frame.contentWindow || event.data?.token !== token) return
    if (event.data.kind === 'devdeck-worker-error') { fatal(Error('Plugin background worker crashed')); return }
    if (attached || event.data.kind !== 'devdeck-connect') return
    attached = true
    frame.contentWindow!.postMessage({ token }, '*', [channel.port2])
  }
  window.addEventListener('message', onConnect)
  options.host.signal.addEventListener('abort', dispose, { once: true })
  const invoke = async (method: unknown, args: Record<string, unknown>): Promise<unknown> => {
    if (closed || options.host.signal.aborted) throw Error('Plugin stopped')
    switch (method) {
      case 'preferences.get':
      case 'preferences.set': {
        if (typeof args.key !== 'string' || args.key.length > 100) throw Error('Invalid preference key')
        if (method === 'preferences.get') return options.host.preferences.get(args.key)
        if (typeof args.value !== 'string' || args.value.length > 8192) throw Error('Preference values must be strings of at most 8192 characters')
        options.host.preferences.set(args.key, args.value); return null
      }
      case 'usage.read': {
        if (typeof args.days !== 'number' || !Number.isInteger(args.days)) throw Error('Invalid usage period')
        return options.host.usage.read(args.days)
      }
      case 'page.open':
        if (typeof args.id !== 'string') throw Error('Invalid page ID')
        options.host.openPage(args.id); return null
      case 'command.run':
        if (typeof args.id !== 'string' || !options.commands.includes(args.id) || !options.command) throw Error('Plugin command is unavailable')
        return options.command(args.id)
      default: throw Error('Unknown plugin host method')
    }
  }
  channel.port1.onmessage = async ({ data }) => {
    if (closed || !data || typeof data !== 'object') return
    if (data.kind === 'ready') { readyDone = true; clearTimeout(timeout); resolveReady(); return }
    if (data.kind === 'error') { fatal(Error(String(data.error).slice(0, 1000))); return }
    if (data.kind === 'command-result') {
      const task = pending.get(data.id)
      if (!task) return
      clearTimeout(task.timer); pending.delete(data.id)
      if (data.error) task.reject(Error(String(data.error).slice(0, 1000)))
      else task.resolve(data.value)
      return
    }
    if (data.kind !== 'request' || !Number.isSafeInteger(data.id) || !data.args || typeof data.args !== 'object' || Array.isArray(data.args)) return
    if (Date.now() - windowStart >= 1000) { windowStart = Date.now(); requests = 0 }
    if (++requests > 60 || inFlight >= 16) { fatal(Error('Plugin exceeded its host request limit')); return }
    inFlight++
    try {
      if (JSON.stringify(data.args).length > 16384) throw Error('Plugin request is too large')
      const value = await invoke(data.method, data.args)
      if (!closed && !options.host.signal.aborted) channel.port1.postMessage({ kind: 'response', id: data.id, value })
    } catch (error) {
      if (!closed) channel.port1.postMessage({ kind: 'response', id: data.id, error: String(error).slice(0, 1000) })
    } finally { inFlight-- }
  }
  return {
    frame, ready, dispose,
    async command(id: string): Promise<unknown> {
      await ready
      if (closed || !readyDone || !options.commands.includes(id)) throw Error('Plugin command is unavailable')
      if (pending.size >= 16) throw Error('Too many pending plugin commands')
      return new Promise((resolve, reject) => {
        const request = ++sequence
        const timer = setTimeout(() => { pending.delete(request); reject(Error('Plugin command timed out')); fatal(Error('Plugin background worker stopped responding')) }, 10000)
        pending.set(request, { resolve, reject, timer })
        channel.port1.postMessage({ kind: 'command', id: request, command: id })
      })
    },
  }
}
