/**
 * Icon system - hand-authored rounded duotone geometry on a 24px grid
 * (Phosphor-ish feel, but drawn from scratch: two-tone fills, wider
 * counters). Every icon is a stroke path plus an optional low-opacity
 * fill layer, so the set reads as one consistent language.
 */

interface Ico {
  /** stroke geometry */
  s: string;
  /** optional duotone fill layer (rendered at low opacity, no stroke) */
  f?: string;
  /** render geometry as a solid fill - for brand marks (Discord logo, …) */
  solid?: boolean;
}

const ICONS: Record<string, Ico> = {
  // navigation
  home: {
    s: '<path d="M4 10.6 12 4l8 6.6V19a1.6 1.6 0 0 1-1.6 1.6h-3.6v-6.2H9.2v6.2H5.6A1.6 1.6 0 0 1 4 19z"/>',
    f: '<path d="M4 10.6 12 4l8 6.6V19a1.6 1.6 0 0 1-1.6 1.6h-3.6v-6.2H9.2v6.2H5.6A1.6 1.6 0 0 1 4 19z"/>',
  },
  layers: {
    s: '<path d="M12 3.2 3.4 7.6 12 12l8.6-4.4z"/><path d="m3.4 12.2 8.6 4.4 8.6-4.4"/><path d="m3.4 16.6 8.6 4.4 8.6-4.4"/>',
    f: '<path d="M12 3.2 3.4 7.6 12 12l8.6-4.4z"/>',
  },
  servers: {
    s: '<rect x="3.2" y="4" width="17.6" height="7" rx="2.2"/><rect x="3.2" y="13" width="17.6" height="7" rx="2.2"/><path d="M7 7.5h.02M7 16.5h.02"/>',
    f: '<rect x="3.2" y="4" width="17.6" height="7" rx="2.2"/>',
  },
  user: {
    s: '<circle cx="12" cy="8.2" r="3.7"/><path d="M4.6 20.4c0-3.7 3.3-6.1 7.4-6.1s7.4 2.4 7.4 6.1"/>',
    f: '<circle cx="12" cy="8.2" r="3.7"/>',
  },
  sliders: {
    s: '<path d="M4 7.5h9M17.5 7.5H20M4 16.5h3.5M12 16.5h8"/><circle cx="15.2" cy="7.5" r="2.3"/><circle cx="9.7" cy="16.5" r="2.3"/>',
    f: '<circle cx="15.2" cy="7.5" r="2.3"/><circle cx="9.7" cy="16.5" r="2.3"/>',
  },

  // content types
  cube: {
    s: '<path d="M12 2.9 20.4 7v10L12 21.1 3.6 17V7z"/><path d="M3.6 7 12 11.1 20.4 7M12 11.1v10"/>',
    f: '<path d="M12 2.9 20.4 7 12 11.1 3.6 7z"/>',
  },
  package: {
    s: '<path d="M4.2 8.4h15.6v10.2a1.6 1.6 0 0 1-1.6 1.6H5.8a1.6 1.6 0 0 1-1.6-1.6z"/><path d="M3.2 4.4h17.6v4H3.2z"/><path d="M10 12.4h4"/>',
    f: '<path d="M3.2 4.4h17.6v4H3.2z"/>',
  },
  sparkle: {
    s: '<path d="M11.4 3.4 13 8.9l5.5 1.6-5.5 1.6-1.6 5.5-1.6-5.5L4.3 10.5 9.8 8.9z"/><path d="m18.4 16.2.7 2.3 2.3.7-2.3.7-.7 2.3-.7-2.3-2.3-.7 2.3-.7z"/>',
    f: '<path d="M11.4 3.4 13 8.9l5.5 1.6-5.5 1.6-1.6 5.5-1.6-5.5L4.3 10.5 9.8 8.9z"/>',
  },

  // actions
  search: {
    s: '<circle cx="10.6" cy="10.6" r="6.4"/><path d="m20 20-4.9-4.9"/>',
    f: '<circle cx="10.6" cy="10.6" r="6.4"/>',
  },
  sort: {
    s: '<path d="M4 7h16M6.6 12h10.8M9.4 17h5.2"/>',
  },
  refresh: {
    s: '<path d="M20 12a8 8 0 1 1-2.5-5.8"/><path d="M20 4.4V9h-4.6"/>',
  },
  folder: {
    s: '<path d="M3.4 7.6A2.2 2.2 0 0 1 5.6 5.4h3.5l2.1 2.3h7.2a2.2 2.2 0 0 1 2.2 2.2v7.9a2.2 2.2 0 0 1-2.2 2.2H5.6a2.2 2.2 0 0 1-2.2-2.2z"/>',
    f: '<path d="M3.4 7.6A2.2 2.2 0 0 1 5.6 5.4h3.5l2.1 2.3h7.2a2.2 2.2 0 0 1 2.2 2.2v7.9a2.2 2.2 0 0 1-2.2 2.2H5.6a2.2 2.2 0 0 1-2.2-2.2z"/>',
  },
  download: {
    s: '<path d="M12 3.6v11.2M7.4 10.4 12 15l4.6-4.6"/><path d="M4.4 19.6h15.2"/>',
  },
  trash: {
    s: '<path d="M4.4 7h15.2M9.4 7V4.7h5.2V7M6.4 7l.9 12.3a1.7 1.7 0 0 0 1.7 1.6h6a1.7 1.7 0 0 0 1.7-1.6L17.6 7"/>',
  },
  plus: { s: '<path d="M12 5.2v13.6M5.2 12h13.6"/>' },
  check: { s: '<path d="m5 12.6 4.6 4.6L19 7.4"/>' },
  close: { s: '<path d="m6.2 6.2 11.6 11.6M17.8 6.2 6.2 17.8"/>' },
  minimize: { s: '<path d="M4.4 12h15.2"/>' },
  maximize: { s: '<rect x="4.6" y="4.6" width="14.8" height="14.8" rx="2.6"/>' },
  copy: {
    s: '<rect x="9" y="9" width="11.4" height="11.4" rx="2.4"/><path d="M6.6 15H5.4A1.8 1.8 0 0 1 3.6 13.2V5.4A1.8 1.8 0 0 1 5.4 3.6h7.8A1.8 1.8 0 0 1 15 5.4v1.2"/>',
  },
  external: {
    s: '<path d="M14 4.4h5.6V10"/><path d="M19.6 4.4 11 13"/><path d="M18 14.2v4.4a1.6 1.6 0 0 1-1.6 1.6H5.6A1.6 1.6 0 0 1 4 18.6V7.8a1.6 1.6 0 0 1 1.6-1.6h4.4"/>',
  },
  star: {
    s: '<path d="m12 3.4 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-3-5.6 3 1.1-6.2L3 10l6.2-.9z"/>',
    f: '<path d="m12 3.4 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-3-5.6 3 1.1-6.2L3 10l6.2-.9z"/>',
  },
  heart: {
    s: '<path d="M12 20.4 4.5 13a4.7 4.7 0 0 1 6.6-6.7l.9.9.9-.9A4.7 4.7 0 0 1 19.5 13z"/>',
    f: '<path d="M12 20.4 4.5 13a4.7 4.7 0 0 1 6.6-6.7l.9.9.9-.9A4.7 4.7 0 0 1 19.5 13z"/>',
  },
  discord: {
    s: '<path d="M8.5 5.6C10 5.1 11 5.1 12 5.1s2 0 3.5.5c2.4.8 3.9 3.1 4.4 7.8-.1 1.6-1.5 3.3-3 4.1-.6.3-1.2-.1-1.5-.7l-.6-1.2c-1.9.5-3.8.5-5.7 0l-.6 1.2c-.3.6-.9 1-1.5.7-1.5-.8-2.9-2.5-3-4.1.5-4.7 2-7 4.4-7.8z"/><path d="M9.8 11.4h.02M14.2 11.4h.02" stroke-width="2.2"/>',
    f: '<path d="M8.5 5.6C10 5.1 11 5.1 12 5.1s2 0 3.5.5c2.4.8 3.9 3.1 4.4 7.8-.1 1.6-1.5 3.3-3 4.1-.6.3-1.2-.1-1.5-.7l-.6-1.2c-1.9.5-3.8.5-5.7 0l-.6 1.2c-.3.6-.9 1-1.5.7-1.5-.8-2.9-2.5-3-4.1.5-4.7 2-7 4.4-7.8z"/>',
  },
  'discord-logo': {
    s: '<path d="M20.317 4.3698a19.7913 19.7913 0 00-4.8851-1.5152.0741.0741 0 00-.0785.0371c-.211.3753-.4447.8648-.6083 1.2495-1.8447-.2762-3.68-.2762-5.4868 0-.1636-.3933-.4058-.8742-.6177-1.2495a.077.077 0 00-.0785-.037 19.7363 19.7363 0 00-4.8852 1.515.0699.0699 0 00-.0321.0277C.5334 9.0458-.319 13.5799.0992 18.0578a.0824.0824 0 00.0312.0561c2.0528 1.5076 4.0413 2.4228 5.9929 3.0294a.0777.0777 0 00.0842-.0276c.4616-.6304.8731-1.2952 1.226-1.9942a.076.076 0 00-.0416-.1057c-.6528-.2476-1.2743-.5495-1.8722-.8923a.077.077 0 01-.0076-.1276c.1258-.0943.2517-.1923.3718-.2914a.0743.0743 0 01.0776-.0105c3.9278 1.7933 8.18 1.7933 12.0614 0a.0743.0743 0 01.0785.0095c.1202.099.246.1981.3728.2924a.077.077 0 01-.0066.1276 12.2986 12.2986 0 01-1.873.8914.0766.0766 0 00-.0407.1067c.3604.698.7719 1.3628 1.225 1.9932a.076.076 0 00.0842.0286c1.961-.6067 3.9495-1.5219 6.0023-3.0294a.077.077 0 00.0313-.0552c.5004-5.177-.8382-9.6739-3.5485-13.6604a.061.061 0 00-.0312-.0286zM8.02 15.3312c-1.1825 0-2.1569-1.0857-2.1569-2.419 0-1.3332.9555-2.4189 2.157-2.4189 1.2108 0 2.1757 1.0952 2.1568 2.419 0 1.3332-.9555 2.4189-2.1569 2.4189zm7.9748 0c-1.1825 0-2.1569-1.0857-2.1569-2.419 0-1.3332.9554-2.4189 2.1569-2.4189 1.2108 0 2.1757 1.0952 2.1568 2.419 0 1.3332-.946 2.4189-2.1568 2.4189z"/>',
    solid: true,
  },
  warning: {
    s: '<path d="M12 3.8 21 19.6H3z"/><path d="M12 9.8v4.2M12 17h.02"/>',
    f: '<path d="M12 3.8 21 19.6H3z"/>',
  },
  filter: { s: '<path d="M4 6.2h16l-6.2 7.2v6.2l-3.6-1.9v-4.3z"/>' },
  grid: {
    s: '<rect x="4" y="4" width="7" height="7" rx="1.8"/><rect x="13" y="4" width="7" height="7" rx="1.8"/><rect x="4" y="13" width="7" height="7" rx="1.8"/><rect x="13" y="13" width="7" height="7" rx="1.8"/>',
  },
  list: {
    s: '<path d="M8.4 6.6h11.2M8.4 12h11.2M8.4 17.4h11.2"/><circle cx="4.6" cy="6.6" r="1.3" fill="currentColor" stroke="none"/><circle cx="4.6" cy="12" r="1.3" fill="currentColor" stroke="none"/><circle cx="4.6" cy="17.4" r="1.3" fill="currentColor" stroke="none"/>',
  },
  chevronDown: { s: '<path d="m6.2 9.6 5.8 5.8 5.8-5.8"/>' },
  chevronRight: { s: '<path d="m9.6 6.2 5.8 5.8-5.8 5.8"/>' },
  arrowRight: { s: '<path d="M4.4 12h15.2M13.4 5.8l6.2 6.2-6.2 6.2"/>' },
  power: { s: '<path d="M12 3.6v8.2"/><path d="M7.1 6.7a7.6 7.6 0 1 0 9.8 0"/>' },
  stop: { s: '<rect x="6.4" y="6.4" width="11.2" height="11.2" rx="2.2"/>' },

  // settings sections
  gamepad: {
    s: '<path d="M8.2 8.2h7.6a5 5 0 0 1 4.9 6l-.6 2.5a2.5 2.5 0 0 1-4.3 1.1L14.4 16.4H9.6l-1.4 1.4a2.5 2.5 0 0 1-4.3-1.1l-.6-2.5a5 5 0 0 1 4.9-6z"/><path d="M8.2 11.2v3M6.7 12.7h3M15.6 11.6h.02M17.4 13.4h.02"/>',
    f: '<path d="M8.2 8.2h7.6a5 5 0 0 1 4.9 6l-.6 2.5a2.5 2.5 0 0 1-4.3 1.1L14.4 16.4H9.6l-1.4 1.4a2.5 2.5 0 0 1-4.3-1.1l-.6-2.5a5 5 0 0 1 4.9-6z"/>',
  },
  chip: {
    s: '<rect x="6.6" y="6.6" width="10.8" height="10.8" rx="2.2"/><path d="M10 3.2v3.4M14 3.2v3.4M10 17.4v3.4M14 17.4v3.4M3.2 10h3.4M3.2 14h3.4M17.4 10h3.4M17.4 14h3.4"/>',
    f: '<rect x="6.6" y="6.6" width="10.8" height="10.8" rx="2.2"/>',
  },
  palette: {
    s: '<path d="M12 3.6a8.4 8.4 0 0 0 0 16.8c1.4 0 2.1-.9 2.1-1.9 0-1.4-1.2-1.7-1.2-2.9 0-.9.7-1.6 1.7-1.6h1.9a4.1 4.1 0 0 0 4.1-4.1c0-3.6-3.8-6.3-8.6-6.3z"/><circle cx="8.2" cy="10.2" r="1.15" fill="currentColor" stroke="none"/><circle cx="12" cy="7.6" r="1.15" fill="currentColor" stroke="none"/><circle cx="15.8" cy="10.2" r="1.15" fill="currentColor" stroke="none"/>',
  },
  brush: {
    s: '<path d="M15.4 4.4 19.6 8.6 10.2 18H6v-4.2z"/><path d="m13 6.8 4.2 4.2"/>',
    f: '<path d="M15.4 4.4 19.6 8.6 10.2 18H6v-4.2z"/>',
  },
  sun: {
    s: '<circle cx="12" cy="12" r="4.1"/><path d="M12 2.6v2.3M12 19.1v2.3M4.3 4.3l1.6 1.6M18.1 18.1l1.6 1.6M2.6 12h2.3M19.1 12h2.3M4.3 19.7l1.6-1.6M18.1 5.9l1.6-1.6"/>',
    f: '<circle cx="12" cy="12" r="4.1"/>',
  },
  moon: {
    s: '<path d="M20.2 14.6A8.6 8.6 0 0 1 9.4 3.8a8.6 8.6 0 1 0 10.8 10.8z"/>',
    f: '<path d="M20.2 14.6A8.6 8.6 0 0 1 9.4 3.8a8.6 8.6 0 1 0 10.8 10.8z"/>',
  },
  droplet: {
    s: '<path d="M12 3.4c3.4 3.6 5.6 6.4 5.6 9.2a5.6 5.6 0 0 1-11.2 0c0-2.8 2.2-5.6 5.6-9.2z"/>',
    f: '<path d="M12 3.4c3.4 3.6 5.6 6.4 5.6 9.2a5.6 5.6 0 0 1-11.2 0c0-2.8 2.2-5.6 5.6-9.2z"/>',
  },
  spark: {
    s: '<path d="M12 3.4 13.6 9l5.6 1.6-5.6 1.6L12 17.8l-1.6-5.6L4.8 10.6 10.4 9z"/>',
    f: '<path d="M12 3.4 13.6 9l5.6 1.6-5.6 1.6L12 17.8l-1.6-5.6L4.8 10.6 10.4 9z"/>',
  },
  type: {
    s: '<path d="M5 6.4V4.6h14v1.8M12 4.6v14.8M9 19.4h6"/>',
  },
  blocks: {
    s: '<rect x="3.6" y="3.6" width="7.4" height="7.4" rx="1.4"/><rect x="13" y="3.6" width="7.4" height="7.4" rx="1.4"/><rect x="3.6" y="13" width="7.4" height="7.4" rx="1.4"/><rect x="13" y="13" width="7.4" height="7.4" rx="1.4"/>',
    f: '<rect x="3.6" y="3.6" width="7.4" height="7.4" rx="1.4"/><rect x="13" y="13" width="7.4" height="7.4" rx="1.4"/>',
  },
  terminal: {
    s: '<rect x="3.4" y="4.6" width="17.2" height="14.8" rx="2.4"/><path d="m7.6 10 2.8 2.4-2.8 2.4M12.6 14.8h3.8"/>',
    f: '<rect x="3.4" y="4.6" width="17.2" height="14.8" rx="2.4"/>',
  },

  // custom faceted / duotone glyphs (non-lucide, no emojis)
  snowflake: {
    s: '<path d="M12 2.4v19.2M3.7 7.2l16.6 9.6M20.3 7.2 3.7 16.8"/><path d="m9.6 4.6 2.4 2 2.4-2M9.6 19.4l2.4-2 2.4 2M4.8 10.6l2.8-.6-.5-2.8M19.2 13.4l-2.8.6.5 2.8M19.2 10.6l-2.8-.6.5-2.8M4.8 13.4l2.8.6-.5 2.8"/>',
    f: '<polygon points="12,7.6 15.8,9.8 15.8,14.2 12,16.4 8.2,14.2 8.2,9.8"/>',
  },
  heartSolid: {
    s: '<path d="M12 20.6C7 17.1 3.4 13.7 3.4 9.5a4.8 4.8 0 0 1 8.6-2.9 4.8 4.8 0 0 1 8.6 2.9c0 4.2-3.6 7.6-8.6 11.1z"/>',
    solid: true,
  },
  shieldCheck: {
    s: '<path d="M12 2.8 4.4 5.9v5.4c0 4.9 3.2 8.7 7.6 10 4.4-1.3 7.6-5.1 7.6-10V5.9z"/><path d="m8.8 12.1 2.2 2.3 4.5-4.8" stroke-width="2"/>',
    f: '<path d="M12 2.8 4.4 5.9v5.4c0 4.9 3.2 8.7 7.6 10 4.4-1.3 7.6-5.1 7.6-10V5.9z"/>',
  },
  releaseTag: {
    s: '<path d="M4.2 11.6V5.6A1.4 1.4 0 0 1 5.6 4.2h6l8.2 8.2a1.8 1.8 0 0 1 0 2.5l-4.9 4.9a1.8 1.8 0 0 1-2.5 0z"/><circle cx="8.6" cy="8.6" r="1.4" fill="currentColor" stroke="none"/>',
    f: '<path d="M4.2 11.6V5.6A1.4 1.4 0 0 1 5.6 4.2h6l8.2 8.2a1.8 1.8 0 0 1 0 2.5l-4.9 4.9a1.8 1.8 0 0 1-2.5 0z"/>',
  },
  ellipsis: {
    s: '<polygon points="6,10.2 7.8,12 6,13.8 4.2,12"/><polygon points="12,10.2 13.8,12 12,13.8 10.2,12"/><polygon points="18,10.2 19.8,12 18,13.8 16.2,12"/>',
    solid: true,
  },
  checkMini: {
    s: '<path d="m5.5 12.6 4.2 4.1 8.8-9.2" stroke-width="2.2"/>',
  },
  arrowDown: {
    s: '<path d="M12 5v13.5M7.4 14l4.6 4.6 4.6-4.6" stroke-width="2"/>',
  },
  image: {
    s: '<rect x="3.6" y="4.6" width="16.8" height="14.8" rx="2.4"/><circle cx="9.2" cy="9.6" r="1.5" fill="currentColor" stroke="none"/><path d="m4.4 17.4 4.8-4.8 3.2 3.2 2.4-2.4 4.8 4"/>',
    f: '<rect x="3.6" y="4.6" width="16.8" height="14.8" rx="2.4"/>',
  },
  compass: {
    s: '<circle cx="12" cy="12" r="8.6"/><polygon points="15.4,8.6 13.4,13.4 8.6,15.4 10.6,10.6"/>',
    f: '<circle cx="12" cy="12" r="8.6"/>',
  },
  shirt: {
    s: '<path d="M8.5 4.4 4 7l2.2 3.6 2.3-1.1V19.6h7V9.5l2.3 1.1L20 7l-4.5-2.6a3.5 3.5 0 0 1-7 0z"/>',
    f: '<path d="M8.5 4.4 4 7l2.2 3.6 2.3-1.1V19.6h7V9.5l2.3 1.1L20 7l-4.5-2.6a3.5 3.5 0 0 1-7 0z"/>',
  },
  rotate: {
    s: '<path d="M20 11a8 8 0 0 0-14.6-4.4M4 4.4V9h4.6"/><path d="M4 13a8 8 0 0 0 14.6 4.4M20 19.6V15h-4.6"/>',
  },
  upload: {
    s: '<path d="M12 15.2V4.2M7.6 8.6 12 4.2l4.4 4.4"/><path d="M4.4 19.6h15.2"/>',
  },
};

export type IconName = keyof typeof ICONS;

/** Render one icon as an SVG string. */
export function icon(name: string, size = 18): string {
  const def = ICONS[name];
  if (!def) return '';
  if (def.solid) {
    return `<svg class="ico" width="${size}" height="${size}" viewBox="0 0 24 24" fill="currentColor" stroke="none" aria-hidden="true" focusable="false">${def.s}</svg>`;
  }
  const fill = def.f
    ? `<g fill="currentColor" stroke="none" opacity=".17">${def.f}</g>`
    : '';
  return `<svg class="ico" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${fill}${def.s}</svg>`;
}

/** Replace every `[data-icon]` placeholder with its SVG. */
export function hydrateIcons(root: ParentNode = document): void {
  root.querySelectorAll<HTMLElement>('[data-icon]').forEach(el => {
    const name = el.dataset.icon || '';
    const size = Number(el.dataset.iconSize || 18);
    el.innerHTML = icon(name, size);
  });
}
