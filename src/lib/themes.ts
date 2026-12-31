// The themes you can pick in Settings.
//
// A theme is *only* a name plus a `data-theme` value: every colour it actually
// paints lives in `src/index.css`, where each id gets a block redefining the
// whole `--c-*` token set. Nothing here is read by a component for layout —
// the `swatch` exists so a card in Settings can show you what a theme looks
// like without mounting the app in it, and those four hexes are the one place
// in the codebase where a raw colour outside `index.css` is allowed.
//
// `scheme` is the honest dark/light answer for anything that cannot read our
// tokens and needs to be told which family it is in — Monaco, xterm — so a
// warm paper theme does not hand the editor a "dark" it never asked for.

export type ThemeId = 'dark' | 'light' | 'claude' | 'vercel' | 'vercel-light' | 'vscode' | 'chatgpt' | 'github'

/// What a theme *is* underneath the palette, for consumers that only speak
/// dark or light.
export type ThemeScheme = 'dark' | 'light'

/// The four colours a preview needs: the ground, a surface on it, the accent,
/// and the text colour. Kept deliberately small — a preview that tried to be
/// exact would be a second copy of the theme, drifting from the real one.
export type ThemeSwatch = {
  app: string
  panel: string
  accent: string
  ink: string
}

export type ThemeDef = {
  id: ThemeId
  label: string
  blurb: string
  scheme: ThemeScheme
  swatch: ThemeSwatch
}

/// What an unknown or missing setting falls back to.
export const DEFAULT_THEME_ID: ThemeId = 'dark'

export const THEMES: ThemeDef[] = [
  {
    id: 'dark',
    label: 'DevDeck',
    blurb: 'Astryx-inspired charcoal, quiet surfaces and a clear blue accent.',
    scheme: 'dark',
    swatch: { app: '#17191b', panel: '#181a1d', accent: '#9cbafc', ink: '#f0f2f4' },
  },
  {
    id: 'light',
    label: 'DevDeck light',
    blurb: 'A crisp neutral daylight palette with the same visual hierarchy.',
    scheme: 'light',
    swatch: { app: '#ffffff', panel: '#ffffff', accent: '#255bbd', ink: '#20252d' },
  },
  {
    id: 'claude',
    label: 'Claude',
    blurb: 'Warm paper and clay — the look of Claude’s apps.',
    scheme: 'light',
    swatch: { app: '#f0eee6', panel: '#f5f4ee', accent: '#a34a31', ink: '#1f1e1c' },
  },
  {
    id: 'vercel',
    label: 'Vercel',
    blurb: 'Pure black, neutral greys, one blue.',
    scheme: 'dark',
    swatch: { app: '#000000', panel: '#111111', accent: '#3b9eff', ink: '#ededed' },
  },
  {
    id: 'vercel-light',
    label: 'Vercel light',
    blurb: 'The same hard edges, on white.',
    scheme: 'light',
    swatch: { app: '#f2f2f2', panel: '#ffffff', accent: '#0070f3', ink: '#000000' },
  },
  {
    id: 'vscode',
    label: 'VS Code',
    blurb: 'Dark+ — the editor you already live in.',
    scheme: 'dark',
    swatch: { app: '#181818', panel: '#252526', accent: '#4ea1f5', ink: '#e7e7e7' },
  },
  {
    id: 'chatgpt', label: 'ChatGPT',
    blurb: 'Inspired by ChatGPT: neutral charcoal and a soft mint accent. Unofficial dark palette.',
    scheme: 'dark',
    swatch: { app: '#171717', panel: '#212121', accent: '#6ee7b7', ink: '#f5f5f5' },
  },
  {
    id: 'github', label: 'GitHub',
    blurb: 'Inspired by GitHub: cool dark surfaces and blue links. Unofficial dark palette.',
    scheme: 'dark',
    swatch: { app: '#010409', panel: '#161b22', accent: '#79c0ff', ink: '#f0f6fc' },
  },
]

/// The theme for an id, falling back to the default rather than throwing — a
/// settings row written by an older build must never leave the app unpainted.
export function themeById(id: string | null | undefined): ThemeDef {
  return (
    THEMES.find((t) => t.id === id) ??
    THEMES.find((t) => t.id === DEFAULT_THEME_ID) ??
    THEMES[0]
  )
}
