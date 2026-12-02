/**
 * Theme engine - surfaces, accents, glass, shape, type and background scene.
 * Everything lands in CSS custom properties / data-* hooks on <html>; the
 * stylesheet in style.css consumes them. No per-component JS styling.
 */

export type ThemeMode = 'dark' | 'sea';
export type Density = 'comfy' | 'compact';
export type AccentMode = 'solid' | 'gradient';
export type Backdrop = 'minecraft' | 'none';
export type SidebarStyle = 'glass' | 'tint' | 'solid';
export type FontKey = 'bevietnam' | 'outfit' | 'fraunces';

export interface ThemeState {
  /** schema version - bump to re-apply new defaults */
  v?: number;
  mode: ThemeMode;

  /* accent - solid or two-stop gradient */
  accentMode: AccentMode;
  hue: number;
  sat: number;
  light: number;
  hue2: number;
  sat2: number;
  light2: number;
  angle: number;

  /* surfaces & atmosphere */
  glass: number;      // panel opacity 0-100
  bgGlow: number;     // ambient gradient strength 0-100
  backdrop: Backdrop;
  wallpaper: string;  // 'preset:<id>' | 'custom:<id>' | 'none'
  bgOpacity: number;  // 0-100
  bgDim: number;      // 10-90
  sidebar: SidebarStyle;
  sidebarWidth: number; // px
  radius: number;     // corner radius px
  border: number;     // border strength 0-100

  /* type & layout */
  font: FontKey;
  density: Density;
  motion: boolean;
  autoScale: boolean;
  scale: number;
}

export const DEFAULT_THEME: ThemeState = {
  v: 8,
  mode: 'dark',
  accentMode: 'solid',
  hue: 204,
  sat: 64,
  light: 61,
  hue2: 204,
  sat2: 64,
  light2: 61,
  angle: 135,
  glass: 64,
  bgGlow: 0,
  backdrop: 'minecraft',
  wallpaper: 'preset:overworld-dawn',
  bgOpacity: 84,
  bgDim: 42,
  sidebar: 'glass',
  sidebarWidth: 184,
  radius: 12,
  border: 100,
  font: 'bevietnam',
  density: 'comfy',
  motion: false,
  autoScale: true,
  scale: 1,
};

/** Colour presets - balanced, non-glare palette (zero violet/lavender bias). */
export const COLOR_PRESETS: Array<{ name: string; hue: number; sat: number; light: number }> = [
  { name: 'Amber',   hue: 32,  sat: 90, light: 54 },
  { name: 'Gold',    hue: 45,  sat: 86, light: 54 },
  { name: 'Lime',    hue: 84,  sat: 68, light: 48 },
  { name: 'Fern',    hue: 144, sat: 58, light: 46 },
  { name: 'Jade',    hue: 168, sat: 68, light: 44 },
  { name: 'Teal',    hue: 176, sat: 72, light: 46 },
  { name: 'Cyan',    hue: 190, sat: 84, light: 50 },
  { name: 'Ice',     hue: 198, sat: 88, light: 56 },
  { name: 'Ocean',   hue: 214, sat: 82, light: 55 },
  { name: 'Cobalt',  hue: 226, sat: 78, light: 58 },
  { name: 'Steel',   hue: 212, sat: 36, light: 58 },
  { name: 'Rose',    hue: 346, sat: 74, light: 58 },
  { name: 'Ember',   hue: 8,   sat: 84, light: 56 },
  { name: 'Coral',   hue: 18,  sat: 86, light: 60 },
  { name: 'Mist',    hue: 205, sat: 24, light: 72 },
  { name: 'Pearl',   hue: 210, sat: 12, light: 88 },
  { name: 'White',   hue: 210, sat: 0,  light: 96 },
  { name: 'Graphite',hue: 218, sat: 12, light: 34 },
];

import { WALLPAPER_PRESETS } from './wardrobeData';

const STORAGE_KEY = 'rime-theme';
let customWallpaperUrl: string | null = null;

export function setCustomWallpaperUrl(url: string | null): void {
  customWallpaperUrl = url;
}

import { safeWallpaperUrl } from './url';

function resolveWallpaperCss(wp: string): string {
  if (!wp || wp === 'none') return 'none';
  if (wp.startsWith('preset:')) {
    const id = wp.slice('preset:'.length);
    const hit = WALLPAPER_PRESETS.find((w) => w.id === id) || WALLPAPER_PRESETS[0];
    return hit ? `url("${hit.url}")` : 'url("/mc-bg.jpg?v=3")';
  }
  if (wp.startsWith('custom:')) {
    const safe = safeWallpaperUrl(customWallpaperUrl);
    return safe ? `url("${safe}")` : 'url("/mc-bg.jpg?v=3")';
  }
  return 'url("/mc-bg.jpg?v=3")';
}

function num(v: unknown, fallback: number, min: number, max: number): number {
  return typeof v === 'number' && Number.isFinite(v) ? Math.min(max, Math.max(min, v)) : fallback;
}
function choice<T extends string>(v: unknown, allowed: readonly T[], fallback: T): T {
  return allowed.includes(v as T) ? (v as T) : fallback;
}

/** Parse old versions leniently then pin everything to the current schema. */
export function getTheme(): ThemeState {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const p = JSON.parse(raw) as Partial<ThemeState> & Record<string, unknown>;
      if (p.v !== 8) {
        const keepWp = typeof p.wallpaper === 'string' && p.wallpaper.startsWith('custom:')
          ? p.wallpaper
          : DEFAULT_THEME.wallpaper;
        return {
          ...DEFAULT_THEME,
          mode: p.mode === 'sea' ? 'sea' : 'dark',
          density: p.density === 'compact' ? 'compact' : 'comfy',
          motion: false,
          wallpaper: keepWp,
        };
      }
      const wp = typeof p.wallpaper === 'string' && p.wallpaper.trim()
        ? p.wallpaper.trim()
        : (p.backdrop === 'none' ? 'none' : DEFAULT_THEME.wallpaper);
      return {
        v: 8,
        mode: choice(p.mode, ['dark', 'sea'] as const, DEFAULT_THEME.mode),
        accentMode: choice(p.accentMode, ['solid', 'gradient'] as const, DEFAULT_THEME.accentMode),
        hue: num(p.hue, DEFAULT_THEME.hue, 0, 360),
        sat: num(p.sat, DEFAULT_THEME.sat, 0, 100),
        light: num(p.light, DEFAULT_THEME.light, 6, 98),
        hue2: num(p.hue2, DEFAULT_THEME.hue2, 0, 360),
        sat2: num(p.sat2, DEFAULT_THEME.sat2, 0, 100),
        light2: num(p.light2, DEFAULT_THEME.light2, 6, 98),
        angle: num(p.angle, DEFAULT_THEME.angle, 0, 360),
        glass: num(p.glass, DEFAULT_THEME.glass, 0, 100),
        bgGlow: num(p.bgGlow, DEFAULT_THEME.bgGlow, 0, 100),
        backdrop: wp === 'none' ? 'none' : 'minecraft',
        wallpaper: wp,
        bgOpacity: num(p.bgOpacity, DEFAULT_THEME.bgOpacity, 0, 100),
        bgDim: num(p.bgDim, DEFAULT_THEME.bgDim, 10, 90),
        sidebar: choice(p.sidebar, ['glass', 'tint', 'solid'] as const, DEFAULT_THEME.sidebar),
        sidebarWidth: num(p.sidebarWidth, DEFAULT_THEME.sidebarWidth, 150, 230),
        radius: num(p.radius, DEFAULT_THEME.radius, 6, 24),
        border: num(p.border, DEFAULT_THEME.border, 0, 100),
        font: choice(p.font, ['bevietnam', 'outfit', 'fraunces'] as const, DEFAULT_THEME.font),
        density: choice(p.density, ['comfy', 'compact'] as const, DEFAULT_THEME.density),
        motion: p.motion !== false,
        autoScale: p.autoScale !== false,
        scale: num(p.scale, DEFAULT_THEME.scale, 0.9, 1.25),
      };
    }
  } catch { /* ignore corrupt storage */ }
  return { ...DEFAULT_THEME };
}

export function saveTheme(state: ThemeState): void {
  try { localStorage.setItem(STORAGE_KEY, JSON.stringify(state)); } catch { /* ignore */ }
}

function hslToHex(h: number, s: number, l: number): string {
  h = ((h % 360) + 360) % 360;
  s /= 100; l /= 100;
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = l - c / 2;
  let r = 0, g = 0, b = 0;
  if (h < 60) { r = c; g = x; }
  else if (h < 120) { r = x; g = c; }
  else if (h < 180) { g = c; b = x; }
  else if (h < 240) { g = x; b = c; }
  else if (h < 300) { r = x; b = c; }
  else { r = c; b = x; }
  const to = (v: number) => Math.round((v + m) * 255).toString(16).padStart(2, '0');
  return `#${to(r)}${to(g)}${to(b)}`;
}

function hexToRgb(hex: string): string {
  const h = hex.replace('#', '');
  return `${parseInt(h.slice(0, 2), 16)}, ${parseInt(h.slice(2, 4), 16)}, ${parseInt(h.slice(4, 6), 16)}`;
}

function hexLuminance(hex: string): number {
  const h = hex.replace('#', '');
  const r = parseInt(h.slice(0, 2), 16) / 255;
  const g = parseInt(h.slice(2, 4), 16) / 255;
  const b = parseInt(h.slice(4, 6), 16) / 255;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** Main accent as hex - used by the preview chip and readout in Settings. */
export function accentHex(state: ThemeState): string {
  return hslToHex(state.hue, state.sat, state.light);
}
export function accent2Hex(state: ThemeState): string {
  return hslToHex(state.hue2, state.sat2, state.light2);
}

const FONT_STACKS: Record<FontKey, string> = {
  bevietnam: "'Be Vietnam Pro', system-ui, sans-serif",
  outfit: "'Outfit', 'Be Vietnam Pro', system-ui, sans-serif",
  fraunces: "'Fraunces', Georgia, serif",
};

let animTimer = 0;

/** Apply a theme to the document. Instant for slider drags (animate=false). */
export function applyTheme(state: ThemeState, animate = false): void {
  const root = document.documentElement;

  if (animate) {
    root.classList.add('theme-anim');
    window.clearTimeout(animTimer);
    animTimer = window.setTimeout(() => root.classList.remove('theme-anim'), 420);
  }

  const sea = state.mode === 'sea';
  const a = hslToHex(state.hue, state.sat, state.light);
  const aDeep = hslToHex(state.hue, state.sat, Math.max(12, state.light - 16));
  const aBright = sea
    ? hslToHex(state.hue, Math.min(100, state.sat + 4), Math.max(22, Math.min(38, state.light - 22)))
    : hslToHex(state.hue, Math.min(100, state.sat + 6), Math.min(92, state.light + 12));
  const b = hslToHex(state.hue2, state.sat2, state.light2);

  root.style.setProperty('--acc', a);
  root.style.setProperty('--acc-deep', aDeep);
  root.style.setProperty('--acc-bright', aBright);
  root.style.setProperty('--acc-2', b);
  root.style.setProperty('--acc-grad', state.accentMode === 'gradient'
    ? `linear-gradient(${state.angle}deg, ${a} 0%, ${b} 100%)`
    : a);
  root.style.setProperty('--acc-rgb', hexToRgb(a));
  root.style.setProperty('--acc-2-rgb', hexToRgb(b));
  root.style.setProperty('--acc-glow', `rgba(${hexToRgb(a)}, 0.18)`);
  root.style.setProperty('--acc-soft', `rgba(${hexToRgb(a)}, 0.12)`);
  root.style.setProperty('--acc-line', `rgba(${hexToRgb(a)}, 0.44)`);
  root.style.setProperty('--acc-hue', String(state.hue));
  /* Auto-select crisp dark or white ink on filled accent buttons across all presets. */
  const avgLum = state.accentMode === 'gradient'
    ? (hexLuminance(a) + hexLuminance(b)) / 2
    : hexLuminance(a);
  root.style.setProperty('--acc-ink', avgLum > 0.56 ? '#0a0d12' : '#ffffff');

  /* glass: dark mode panel opacity scales with the glass setting so the
     Minecraft backdrop stays visible; Sea light mode uses daylight slate. */
  const glass = state.glass / 100;
  const darkPanelA = (0.56 + glass * 0.30).toFixed(3);
  const darkPanel2A = (0.68 + glass * 0.24).toFixed(3);
  const seaPanelA = (0.60 + glass * 0.28).toFixed(3);
  const seaPanel2A = (0.76 + glass * 0.20).toFixed(3);
  root.style.setProperty('--panel', sea ? `rgba(246, 251, 255, ${seaPanelA})` : `rgba(17, 22, 31, ${darkPanelA})`);
  root.style.setProperty('--panel-2', sea ? `rgba(255, 255, 255, ${seaPanel2A})` : `rgba(22, 28, 39, ${darkPanel2A})`);
  root.style.setProperty('--glass-a', (glass * (sea ? 0.85 : 0.65)).toFixed(3));
  root.style.setProperty('--bg-glow', (state.bgGlow / 100).toFixed(2));
  root.style.setProperty('--bd-w', String(state.border / 100));
  const wpCss = resolveWallpaperCss(state.wallpaper);
  root.style.setProperty('--mc-bg-img', wpCss);
  root.style.setProperty('--mc-bg-op', wpCss === 'none' ? '0' : (state.bgOpacity / 100).toFixed(2));
  root.style.setProperty('--mc-bg-dim', (state.bgDim / 100).toFixed(2));

  root.style.setProperty('--r-lg', `${state.radius}px`);
  root.style.setProperty('--r-md', `${Math.round(state.radius * 0.72)}px`);
  root.style.setProperty('--r-sm', `${Math.max(5, Math.round(state.radius * 0.5))}px`);
  root.style.setProperty('--sidebar-w', `${state.sidebarWidth}px`);
  root.style.setProperty('--font-display', FONT_STACKS[state.font]);
  root.style.setProperty('--font-head', FONT_STACKS[state.font]);

  root.dataset.mode = state.mode;
  root.dataset.density = state.density;
  root.dataset.motion = state.motion ? 'full' : 'reduced';
  root.dataset.backdrop = wpCss === 'none' ? 'none' : 'minecraft';
  root.dataset.sidebar = state.sidebar;

  /* Pin the resolved surface colour inline - WebKit misses var() invalidation
     on :root for background-color. Cached per mode; no getComputedStyle hot path. */
  const bg = resolvedBg(state.mode);
  if (bg) {
    const shell = getShell();
    if (shell) shell.style.backgroundColor = bg;
  }
}

/* cached surface colour - --bg only changes with the theme mode */
let bgCache = { mode: '', value: '' };
function resolvedBg(mode: string): string {
  if (bgCache.mode !== mode || !bgCache.value) {
    const root = document.documentElement;
    bgCache = { mode, value: getComputedStyle(root).getPropertyValue('--bg').trim() };
  }
  return bgCache.value;
}

/* cached shell element */
let shellEl: HTMLElement | null | undefined;
function getShell(): HTMLElement | null {
  if (shellEl === undefined) shellEl = document.querySelector<HTMLElement>('.window');
  return shellEl;
}

/** Apply the saved theme immediately (call before first paint). */
export function initTheme(): ThemeState {
  const state = getTheme();
  applyTheme(state);
  saveTheme(state);
  return state;
}
