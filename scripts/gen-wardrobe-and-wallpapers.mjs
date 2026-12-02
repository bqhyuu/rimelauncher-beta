import { deflateSync } from 'node:zlib';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const skinsDir = join(root, 'public', 'wardrobe', 'skins');
const capesDir = join(root, 'public', 'wardrobe', 'capes');
const wallDir = join(root, 'public', 'wallpapers');
mkdirSync(skinsDir, { recursive: true });
mkdirSync(capesDir, { recursive: true });
mkdirSync(wallDir, { recursive: true });

// ---- Shared PNG encoder (RGBA & RGB) ----
const crcTable = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const t = Buffer.from(type, 'ascii');
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([t, data])));
  return Buffer.concat([len, t, data, crc]);
}

function encodePng(w, h, channels, buf) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = channels === 4 ? 6 : 2;
  const stride = 1 + w * channels;
  const raw = Buffer.alloc(h * stride);
  for (let y = 0; y < h; y++) {
    raw[y * stride] = 0;
    raw.set(buf.subarray(y * w * channels, (y + 1) * w * channels), y * stride + 1);
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', deflateSync(raw, { level: 9 })),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
}

function hexRgba(s, a = 255) {
  const h = s.replace('#', '');
  return [
    parseInt(h.slice(0, 2), 16),
    parseInt(h.slice(2, 4), 16),
    parseInt(h.slice(4, 6), 16),
    a,
  ];
}

function mixRgba(c1, c2, t) {
  return [
    Math.round(c1[0] * (1 - t) + c2[0] * t),
    Math.round(c1[1] * (1 - t) + c2[1] * t),
    Math.round(c1[2] * (1 - t) + c2[2] * t),
    Math.round(c1[3] * (1 - t) + c2[3] * t),
  ];
}

function shadeRgba(c, f) {
  return [
    Math.max(0, Math.min(255, Math.round(c[0] * f))),
    Math.max(0, Math.min(255, Math.round(c[1] * f))),
    Math.max(0, Math.min(255, Math.round(c[2] * f))),
    c[3],
  ];
}

function hash2(x, y, seed = 1) {
  let h = (x * 374761393 + y * 668265263 + seed * 1442695041) | 0;
  h = ((h ^ (h >>> 13)) * 1274126177) | 0;
  h ^= h >>> 16;
  return (h >>> 0) / 4294967296;
}

// ---- 64x64 Minecraft Skin Builder ----
class SkinCanvas {
  constructor() {
    this.buf = new Uint8ClampedArray(64 * 64 * 4);
  }
  px(x, y, c) {
    if (x < 0 || y < 0 || x >= 64 || y >= 64) return;
    const i = (y * 64 + x) * 4;
    this.buf[i] = c[0];
    this.buf[i + 1] = c[1];
    this.buf[i + 2] = c[2];
    this.buf[i + 3] = c[3] ?? 255;
  }
  rect(x, y, w, h, c, jitter = 0, seed = 1) {
    for (let dy = 0; dy < h; dy++) {
      for (let dx = 0; dx < w; dx++) {
        const f = jitter ? 1 - jitter * 0.5 + hash2(x + dx, y + dy, seed) * jitter : 1;
        this.px(x + dx, y + dy, shadeRgba(c, f));
      }
    }
  }
  box(ox, oy, w, h, d, c, seed = 1, jitter = 0.08) {
    // Minecraft UV box layout:
    // top:    [ox+d, oy, w, d]
    // bottom: [ox+d+w, oy, w, d]
    // right:  [ox, oy+d, d, h]
    // front:  [ox+d, oy+d, w, h]
    // left:   [ox+d+w, oy+d, d, h]
    // back:   [ox+d+w+d, oy+d, w, h]
    this.rect(ox + d, oy, w, d, shadeRgba(c, 1.08), jitter, seed + 1);
    this.rect(ox + d + w, oy, w, d, shadeRgba(c, 0.78), jitter, seed + 2);
    this.rect(ox, oy + d, d, h, shadeRgba(c, 0.92), jitter, seed + 3);
    this.rect(ox + d, oy + d, w, h, c, jitter, seed + 4);
    this.rect(ox + d + w, oy + d, d, h, shadeRgba(c, 0.92), jitter, seed + 5);
    this.rect(ox + d + w + d, oy + d, w, h, shadeRgba(c, 0.86), jitter, seed + 6);
  }
}

const SKIN_SPECS = [
  { id: 'snowy-explorer', name: 'Snowy Explorer', model: 'classic', category: 'Winter', skin: '#e6be9a', hair: '#2c3d55', eye: '#38bdf8', top: '#1e3a5f', trim: '#7dd3fc', pants: '#172235', boots: '#334155', visor: '#38bdf8', hood: true },
  { id: 'aurora-valkyrie', name: 'Aurora Valkyrie', model: 'slim', category: 'Winter', skin: '#f3d2bd', hair: '#a5f3fc', eye: '#818cf8', top: '#e2e8f0', trim: '#2dd4bf', pants: '#1e293b', boots: '#0f172a', crown: '#38bdf8' },
  { id: 'obsidian-knight', name: 'Obsidian Knight', model: 'classic', category: 'Armor', skin: '#c89b7b', hair: '#18181b', eye: '#c084fc', top: '#27272a', trim: '#a855f7', pants: '#18181b', boots: '#3f3f46', visor: '#c084fc', hood: true },
  { id: 'cherry-ronin', name: 'Cherry Ronin', model: 'slim', category: 'Style', skin: '#f5d0c5', hair: '#271c28', eye: '#f472b6', top: '#be185d', trim: '#fbcfe8', pants: '#1f1726', boots: '#3b2d38', ribbon: '#f472b6' },
  { id: 'cyber-strider', name: 'Cyber Strider', model: 'slim', category: 'Modern', skin: '#dca782', hair: '#0f172a', eye: '#22d3ee', top: '#111827', trim: '#22d3ee', pants: '#1e293b', boots: '#06b6d4', visor: '#22d3ee' },
  { id: 'crimson-mage', name: 'Crimson Mage', model: 'classic', category: 'Fantasy', skin: '#e8c1a0', hair: '#451a03', eye: '#fbbf24', top: '#7f1d1d', trim: '#fbbf24', pants: '#450a0a', boots: '#292524', hood: true },
  { id: 'emerald-ranger', name: 'Emerald Ranger', model: 'classic', category: 'Fantasy', skin: '#d8a47f', hair: '#5c3a21', eye: '#34d399', top: '#14532d', trim: '#a3e635', pants: '#422006', boots: '#291a0d', hood: true },
  { id: 'royal-monarch', name: 'Royal Monarch', model: 'classic', category: 'Fantasy', skin: '#f1c7a4', hair: '#3b2416', eye: '#3b82f6', top: '#1e3a8a', trim: '#facc15', pants: '#172554', boots: '#78350f', crown: '#facc15' },
  { id: 'ender-phantom', name: 'Ender Phantom', model: 'slim', category: 'Fantasy', skin: '#2a2038', hair: '#09090b', eye: '#e879f9', top: '#181024', trim: '#d946ef', pants: '#0f0a17', boots: '#4c1d95', hood: true },
  { id: 'creeper-hoodie', name: 'Creeper Hoodie', model: 'classic', category: 'Modern', skin: '#e5b88f', hair: '#4a2e16', eye: '#16a34a', top: '#16a34a', trim: '#052e16', pants: '#1e293b', boots: '#f8fafc', hood: true },
  { id: 'frost-fox', name: 'Frost Fox', model: 'slim', category: 'Winter', skin: '#f6d5be', hair: '#f8fafc', eye: '#38bdf8', top: '#0284c7', trim: '#f8fafc', pants: '#1e293b', boots: '#e2e8f0', ears: '#e2e8f0' },
  { id: 'deep-diver', name: 'Deep Diver', model: 'classic', category: 'Armor', skin: '#c9936d', hair: '#1e293b', eye: '#2dd4bf', top: '#0f766e', trim: '#fb923c', pants: '#115e59', boots: '#78350f', visor: '#67e8f9', hood: true },
  { id: 'redstone-engineer', name: 'Redstone Engineer', model: 'classic', category: 'Modern', skin: '#ddb088', hair: '#4a2b13', eye: '#ef4444', top: '#78350f', trim: '#ef4444', pants: '#27272a', boots: '#18181b', visor: '#ef4444' },
  { id: 'astral-pilot', name: 'Astral Pilot', model: 'slim', category: 'Armor', skin: '#e7c3a4', hair: '#1e293b', eye: '#60a5fa', top: '#f1f5f9', trim: '#f59e0b', pants: '#cbd5e1', boots: '#334155', visor: '#0ea5e9', hood: true },
  { id: 'shadow-shinobi', name: 'Shadow Shinobi', model: 'slim', category: 'Style', skin: '#d4a37f', hair: '#0f172a', eye: '#38bdf8', top: '#0f172a', trim: '#38bdf8', pants: '#020617', boots: '#1e293b', ribbon: '#38bdf8' },
  { id: 'sunlit-traveler', name: 'Sunlit Traveler', model: 'classic', category: 'Style', skin: '#c68b59', hair: '#29180d', eye: '#f59e0b', top: '#b45309', trim: '#fde68a', pants: '#1e3a8a', boots: '#451a03' },
];

function buildSkinPng(spec, idx) {
  const c = new SkinCanvas();
  const s = hexRgba(spec.skin);
  const hair = hexRgba(spec.hair);
  const eye = hexRgba(spec.eye);
  const top = hexRgba(spec.top);
  const trim = hexRgba(spec.trim);
  const pants = hexRgba(spec.pants);
  const boots = hexRgba(spec.boots);
  const armW = spec.model === 'slim' ? 3 : 4;
  const seed = (idx + 1) * 31;

  // Base head
  c.box(0, 0, 8, 8, 8, s, seed, 0.05);
  // Hair cap (top, sides, back)
  c.rect(8, 0, 8, 8, hair, 0.08, seed + 10);
  c.rect(0, 8, 8, 3, hair, 0.08, seed + 11);
  c.rect(16, 8, 8, 3, hair, 0.08, seed + 12);
  c.rect(24, 8, 8, 8, hair, 0.08, seed + 13);
  c.rect(8, 8, 8, 2, hair, 0.08, seed + 14);
  c.px(8, 10, hair);
  c.px(15, 10, hair);
  // Eyes & mouth
  c.px(9, 12, [255, 255, 255, 255]);
  c.px(10, 12, eye);
  c.px(13, 12, eye);
  c.px(14, 12, [255, 255, 255, 255]);
  c.px(11, 14, shadeRgba(s, 0.78));
  c.px(12, 14, shadeRgba(s, 0.78));

  // Hat / overlay layer (32, 0)
  if (spec.hood) {
    c.rect(40, 0, 8, 8, top, 0.08, seed + 20);
    c.rect(32, 8, 8, 8, top, 0.08, seed + 21);
    c.rect(48, 8, 8, 8, top, 0.08, seed + 22);
    c.rect(56, 8, 8, 8, top, 0.08, seed + 23);
    c.rect(40, 8, 8, 2, trim, 0.05, seed + 24);
    for (let y = 10; y < 16; y++) {
      c.px(40, y, trim);
      c.px(47, y, trim);
    }
  }
  if (spec.visor) {
    const v = hexRgba(spec.visor, 215);
    c.rect(41, 11, 6, 2, v, 0.05, seed + 25);
  }
  if (spec.crown) {
    const cr = hexRgba(spec.crown);
    c.rect(40, 9, 8, 2, cr);
    c.px(40, 8, cr);
    c.px(43, 8, cr);
    c.px(44, 8, cr);
    c.px(47, 8, cr);
  }
  if (spec.ribbon) {
    const rb = hexRgba(spec.ribbon);
    c.rect(40, 10, 8, 1, rb);
    c.rect(56, 10, 8, 1, rb);
  }
  if (spec.ears) {
    const er = hexRgba(spec.ears);
    c.rect(40, 7, 2, 2, er);
    c.rect(46, 7, 2, 2, er);
    c.rect(40, 0, 8, 3, er);
  }

  // Torso (16, 16)
  c.box(16, 16, 8, 12, 4, top, seed + 30, 0.08);
  // Front collar / stripe / belt
  c.rect(22, 20, 4, 2, shadeRgba(s, 0.95));
  c.rect(23, 22, 2, 8, trim);
  c.rect(20, 30, 8, 2, shadeRgba(pants, 0.85));
  c.rect(23, 30, 2, 2, trim);
  // Jacket overlay (16, 32)
  c.box(16, 32, 8, 12, 4, shadeRgba(top, 0.9), seed + 35, 0.07);
  // Cut open center on jacket front so base stripe peeks through
  c.rect(22, 36, 4, 10, [0, 0, 0, 0]);
  c.rect(21, 36, 1, 10, trim);
  c.rect(26, 36, 1, 10, trim);

  // Right Arm (40, 16) & Left Arm (32, 48)
  c.box(40, 16, armW, 12, 4, top, seed + 40, 0.07);
  c.box(32, 48, armW, 12, 4, top, seed + 45, 0.07);
  // Hands at bottom of arms (rows 29..32 & 61..64)
  c.rect(44, 29, armW, 3, s, 0.04, seed + 41);
  c.rect(40, 29, 4, 3, s, 0.04, seed + 42);
  c.rect(44 + armW, 29, 4, 3, s, 0.04, seed + 43);
  c.rect(44 + armW + 4, 29, armW, 3, s, 0.04, seed + 44);
  c.rect(44 + armW, 16, armW, 4, s); // bottom face

  c.rect(36, 61, armW, 3, s, 0.04, seed + 46);
  c.rect(32, 61, 4, 3, s, 0.04, seed + 47);
  c.rect(36 + armW, 61, 4, 3, s, 0.04, seed + 48);
  c.rect(36 + armW + 4, 61, armW, 3, s, 0.04, seed + 49);
  c.rect(36 + armW, 48, armW, 4, s);
  // Cuffs
  c.rect(44, 27, armW, 2, trim);
  c.rect(36, 59, armW, 2, trim);

  // Right Leg (0, 16) & Left Leg (16, 48)
  c.box(0, 16, 4, 12, 4, pants, seed + 50, 0.07);
  c.box(16, 48, 4, 12, 4, pants, seed + 55, 0.07);
  // Boots at bottom 4px of legs
  c.rect(0, 28, 16, 4, boots, 0.06, seed + 51);
  c.rect(8, 16, 4, 4, boots);
  c.rect(16, 60, 16, 4, boots, 0.06, seed + 56);
  c.rect(24, 48, 4, 4, boots);

  return encodePng(64, 64, 4, c.buf);
}

// ---- 64x32 Minecraft Cape + Elytra Builder ----
const CAPE_SPECS = [
  { id: 'snowy-borealis', name: 'Snowy Borealis', category: 'Aurora & Ice', bg1: '#0b1d3a', bg2: '#1d4ed8', accent: '#7dd3fc', crest: 'snowflake' },
  { id: 'migrator-crest', name: 'Migrator Crest', category: 'Royal & Classic', bg1: '#450a0a', bg2: '#b91c1c', accent: '#facc15', crest: 'chevron' },
  { id: 'cherry-blossom', name: 'Cherry Blossom', category: 'Elemental', bg1: '#3b0764', bg2: '#be185d', accent: '#fbcfe8', crest: 'petals' },
  { id: 'dragon-egg', name: 'Dragon Egg', category: 'Royal & Classic', bg1: '#09090b', bg2: '#3b0764', accent: '#e879f9', crest: 'diamond' },
  { id: 'emerald-veteran', name: 'Emerald Veteran', category: 'Royal & Classic', bg1: '#052e16', bg2: '#15803d', accent: '#86efac', crest: 'diamond' },
  { id: 'golden-crown', name: 'Golden Crown', category: 'Royal & Classic', bg1: '#0f172a', bg2: '#1e3a8a', accent: '#fde047', crest: 'crown' },
  { id: 'nether-blaze', name: 'Nether Blaze', category: 'Elemental', bg1: '#1c1917', bg2: '#9a3412', accent: '#fb923c', crest: 'flame' },
  { id: 'sculk-warden', name: 'Sculk Warden', category: 'Aurora & Ice', bg1: '#020617', bg2: '#0f172a', accent: '#22d3ee', crest: 'ribs' },
  { id: 'creeper-classic', name: 'Creeper Classic', category: 'Royal & Classic', bg1: '#14532d', bg2: '#22c55e', accent: '#052e16', crest: 'creeper' },
  { id: 'cobalt-star', name: 'Cobalt Polar Star', category: 'Aurora & Ice', bg1: '#0c1445', bg2: '#1e40af', accent: '#e0f2fe', crest: 'star' },
  { id: 'prismarine-wave', name: 'Prismarine Wave', category: 'Aurora & Ice', bg1: '#042f2e', bg2: '#0d9488', accent: '#99f6e4', crest: 'chevron' },
  { id: 'redstone-pulse', name: 'Redstone Pulse', category: 'Elemental', bg1: '#18181b', bg2: '#3f3f46', accent: '#ef4444', crest: 'circuit' },
  { id: 'amethyst-geode', name: 'Amethyst Geode', category: 'Elemental', bg1: '#1e1b4b', bg2: '#6d28d9', accent: '#ddd6fe', crest: 'diamond' },
  { id: 'copper-oxidized', name: 'Oxidized Copper', category: 'Elemental', bg1: '#134e4a', bg2: '#0f766e', accent: '#fb923c', crest: 'frame' },
  { id: 'sunburst-horizon', name: 'Sunburst Horizon', category: 'Elemental', bg1: '#7c2d12', bg2: '#ea580c', accent: '#fef08a', crest: 'stripes' },
  { id: 'frost-monolith', name: 'Frost Monolith', category: 'Aurora & Ice', bg1: '#1e293b', bg2: '#475569', accent: '#f8fafc', crest: 'snowflake' },
];

function drawCrest(px, w, h, crest, accent, bg1) {
  const cx = Math.floor(w / 2);
  const cy = Math.floor(h / 2);
  if (crest === 'snowflake') {
    for (let i = -3; i <= 3; i++) {
      px(cx, cy + i, accent);
      px(cx + i, cy, accent);
    }
    for (let i = -2; i <= 2; i++) {
      px(cx + i, cy + i, accent);
      px(cx + i, cy - i, accent);
    }
  } else if (crest === 'diamond') {
    for (let dy = -4; dy <= 4; dy++) {
      for (let dx = -3; dx <= 3; dx++) {
        if (Math.abs(dx) + Math.abs(dy) <= 4) px(cx + dx, cy + dy, accent);
      }
    }
    px(cx, cy, bg1);
  } else if (crest === 'crown') {
    for (let x = 2; x < 8; x++) px(x, cy + 2, accent);
    px(2, cy, accent); px(2, cy + 1, accent);
    px(5, cy - 1, accent); px(4, cy + 1, accent); px(5, cy + 1, accent);
    px(7, cy, accent); px(7, cy + 1, accent);
  } else if (crest === 'creeper') {
    px(2, 4, accent); px(3, 4, accent); px(2, 5, accent); px(3, 5, accent);
    px(6, 4, accent); px(7, 4, accent); px(6, 5, accent); px(7, 5, accent);
    px(4, 6, accent); px(5, 6, accent);
    for (let y = 7; y <= 9; y++) for (let x = 3; x <= 6; x++) px(x, y, accent);
    px(3, 10, accent); px(6, 10, accent);
  } else if (crest === 'chevron') {
    for (let y = 3; y < 12; y++) {
      const span = Math.floor((y - 3) / 2);
      px(cx - span, y, accent);
      px(cx + span - 1, y, accent);
    }
  } else if (crest === 'star') {
    for (let i = -4; i <= 4; i++) px(cx, cy + i, accent);
    for (let i = -3; i <= 3; i++) px(cx + i, cy, accent);
    px(cx - 1, cy - 1, accent); px(cx + 1, cy - 1, accent);
    px(cx - 1, cy + 1, accent); px(cx + 1, cy + 1, accent);
  } else if (crest === 'flame') {
    for (let y = 4; y <= 11; y++) {
      const r = y < 7 ? y - 3 : 12 - y;
      for (let dx = -r; dx <= r; dx++) px(cx + dx, y, accent);
    }
  } else if (crest === 'ribs') {
    for (const y of [4, 7, 10, 13]) {
      for (let x = 2; x <= 7; x++) px(x, y, accent);
    }
    for (let y = 3; y <= 13; y++) { px(cx, y, accent); px(cx - 1, y, accent); }
  } else if (crest === 'circuit') {
    for (let y = 2; y <= 13; y++) px(cx, y, accent);
    px(cx - 2, 4, accent); px(cx - 1, 4, accent);
    px(cx + 1, 8, accent); px(cx + 2, 8, accent);
    px(cx - 2, 11, accent); px(cx - 1, 11, accent);
  } else if (crest === 'stripes') {
    for (let y = 1; y < 15; y += 3) for (let x = 1; x < 9; x++) px(x, y, accent);
  } else if (crest === 'petals') {
    for (const [x, y] of [[2, 3], [7, 4], [4, 6], [6, 9], [3, 11], [7, 13], [5, 14]]) {
      px(x, y, accent);
      px(x + 1, y, accent);
    }
  } else {
    for (let x = 1; x < 9; x++) { px(x, 1, accent); px(x, 14, accent); }
    for (let y = 1; y < 15; y++) { px(1, y, accent); px(8, y, accent); }
  }
}

function buildCapePng(spec, idx) {
  const buf = new Uint8ClampedArray(64 * 32 * 4);
  const bg1 = hexRgba(spec.bg1);
  const bg2 = hexRgba(spec.bg2);
  const acc = hexRgba(spec.accent);
  const px = (x, y, c) => {
    if (x < 0 || y < 0 || x >= 64 || y >= 32) return;
    const i = (y * 64 + x) * 4;
    buf[i] = c[0]; buf[i + 1] = c[1]; buf[i + 2] = c[2]; buf[i + 3] = c[3] ?? 255;
  };
  // Fill Cape UV box (0..22 x 0..17)
  for (let y = 0; y < 17; y++) {
    for (let x = 0; x < 22; x++) {
      const t = Math.min(1, Math.max(0, (y - 1) / 15));
      const base = mixRgba(bg1, bg2, t);
      const j = 0.94 + hash2(x, y, idx + 7) * 0.12;
      px(x, y, shadeRgba(base, j));
    }
  }
  // Subtle border along Cape front (1..11, 1..17)
  const borderCol = mixRgba(bg2, acc, 0.35);
  for (let x = 1; x < 11; x++) { px(x, 1, borderCol); px(x, 16, borderCol); }
  for (let y = 1; y < 17; y++) { px(1, y, borderCol); px(10, y, borderCol); }
  // Draw emblem onto front (offset 1,1 -> 10x16) and back (offset 12,1 -> 10x16)
  drawCrest((x, y, c) => { px(1 + x, 1 + y, c); px(12 + x, 1 + y, c); }, 10, 16, spec.crest, acc, bg1);

  // Fill Elytra UV region (22..46 x 0..22) so Elytra matches cape palette!
  for (let y = 0; y < 22; y++) {
    for (let x = 22; x < 46; x++) {
      const t = y / 21;
      const col = (x === 24 || x === 34) ? acc : mixRgba(bg1, bg2, t);
      px(x, y, col);
    }
  }
  return encodePng(64, 32, 4, buf);
}

// ---- 7 Voxel Minecraft Wallpapers (1280x720) ----
function mulberry32(a) {
  return function () {
    a |= 0; a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
function noise1D(seed, n) {
  const r = mulberry32(seed);
  const p = Array.from({ length: n + 2 }, () => r());
  return (t) => {
    t = Math.min(Math.max(t, 0), 1);
    const x = t * n, i = Math.floor(x), f = x - i, u = f * f * (3 - 2 * f);
    return p[i] * (1 - u) + p[i + 1] * u;
  };
}

function renderWallpaper(theme) {
  const W = 1280, H = 720, B = 16;
  const img = new Uint8ClampedArray(W * H * 3);
  const put = (x, y, c) => {
    if (x < 0 || y < 0 || x >= W || y >= H) return;
    const i = (y * W + x) * 3;
    img[i] = c[0]; img[i + 1] = c[1]; img[i + 2] = c[2];
  };
  const blend = (x, y, c, a) => {
    if (x < 0 || y < 0 || x >= W || y >= H) return;
    const i = (y * W + x) * 3;
    img[i] = img[i] * (1 - a) + c[0] * a;
    img[i + 1] = img[i + 1] * (1 - a) + c[1] * a;
    img[i + 2] = img[i + 2] * (1 - a) + c[2] * a;
  };
  const q = (v) => Math.round(v / B) * B;
  const shade3 = (c, f) => [c[0] * f, c[1] * f, c[2] * f];

  const skyStops = theme.sky.map(([t, h]) => [t, hexRgba(h)]);
  for (let y = 0; y < H; y++) {
    const t = Math.min(1, y / H);
    let col = skyStops[skyStops.length - 1][1];
    for (let i = 1; i < skyStops.length; i++) {
      if (t <= skyStops[i][0]) {
        const [t0, c0] = skyStops[i - 1], [t1, c1] = skyStops[i];
        const u = (t - t0) / Math.max(0.0001, t1 - t0);
        col = [c0[0] + (c1[0] - c0[0]) * u, c0[1] + (c1[1] - c0[1]) * u, c0[2] + (c1[2] - c0[2]) * u];
        break;
      }
    }
    for (let x = 0; x < W; x++) put(x, y, col);
  }

  // Stars / particles
  if (theme.stars) {
    const r = mulberry32(theme.seed + 13);
    const sc = hexRgba(theme.stars);
    for (let i = 0; i < 160; i++) {
      const sx = Math.floor(r() * W), sy = Math.floor(r() * (theme.starsFull ? H : 380));
      const a = 0.2 + r() * 0.65, sz = r() < 0.25 ? 3 : 2;
      for (let dy = 0; dy < sz; dy++) for (let dx = 0; dx < sz; dx++) blend(sx + dx, sy + dy, sc, a);
    }
  }

  // Aurora ribbons
  if (theme.aurora) {
    const a1 = hexRgba(theme.aurora[0]), a2 = hexRgba(theme.aurora[1]);
    const nA = noise1D(theme.seed + 51, 8);
    for (let x = 0; x < W; x += 2) {
      const yc = 120 + nA(x / W) * 140;
      const col = mixRgba(a1, a2, (Math.sin(x * 0.008) + 1) * 0.5);
      for (let y = Math.max(0, Math.floor(yc - 70)); y < Math.min(420, Math.floor(yc + 90)); y++) {
        const dist = Math.abs(y - yc);
        const alpha = Math.max(0, (1 - dist / 85) * 0.34);
        blend(x, y, col, alpha);
        blend(x + 1, y, col, alpha);
      }
    }
  }

  // Sun / Moon / Portal orb
  if (theme.orb) {
    const { x: ox, y: oy, s, col, glow } = theme.orb;
    const oc = hexRgba(col), gc = hexRgba(glow);
    const cx = ox + s / 2, cy = oy + s / 2;
    for (let y = Math.max(0, oy - 200); y < Math.min(H, oy + s + 200); y++) {
      for (let x = Math.max(0, ox - 200); x < Math.min(W, ox + s + 200); x++) {
        const d = Math.hypot(x - cx, y - cy);
        if (d < 220) blend(x, y, gc, (1 - d / 220) * 0.36);
      }
    }
    for (let y = oy; y < oy + s; y++) for (let x = ox; x < ox + s; x++) put(x, y, oc);
  }

  // Far & near voxel mountains
  const nFar = noise1D(theme.seed + 3, 10);
  const nNear = noise1D(theme.seed + 7, 13);
  const nSurf = noise1D(theme.seed + 19, 11);
  const farCol = hexRgba(theme.far), nearCol = hexRgba(theme.near);
  const capCol = hexRgba(theme.cap);
  const topCol = hexRgba(theme.top), subCol = hexRgba(theme.sub), deepCol = hexRgba(theme.deep);
  const liquidCol = theme.liquid ? hexRgba(theme.liquid) : null;

  for (let x = 0; x < W; x++) {
    const bx = Math.floor(x / B);
    const fy = q(theme.farBase - nFar(x / W) * theme.farAmp);
    for (let y = fy; y < H; y++) {
      const j = 0.92 + 0.16 * hash2(bx, Math.floor(y / B), theme.seed);
      put(x, y, y < fy + B && fy < theme.farBase - theme.farAmp * 0.45 ? shade3(capCol, j) : shade3(farCol, j));
    }
    const ny = q(theme.nearBase - nNear(x / W) * theme.nearAmp);
    for (let y = ny; y < H; y++) {
      const j = 0.92 + 0.16 * hash2(bx + 5, Math.floor(y / B), theme.seed + 2);
      put(x, y, y < ny + B && ny < theme.nearBase - theme.nearAmp * 0.45 ? shade3(capCol, j * 0.95) : shade3(nearCol, j));
    }
  }

  // Foreground terrain + optional liquid
  const liqY = theme.liqY ?? 9999;
  for (let x = 0; x < W; x++) {
    const bx = Math.floor(x / B);
    const sy = q(theme.surfBase + (nSurf(x / W) - 0.5) * theme.surfAmp);
    for (let y = sy; y < H; y++) {
      const by = Math.floor(y / B);
      const j = 0.9 + 0.2 * hash2(bx, by, theme.seed + 9);
      const c = y < sy + B ? topCol : y < sy + 4 * B ? subCol : deepCol;
      put(x, y, shade3(c, j));
    }
    if (liquidCol && sy > liqY) {
      for (let y = liqY; y < sy; y++) {
        const by = Math.floor(y / B);
        const j = 0.92 + 0.16 * hash2(bx + 17, by, theme.seed + 11);
        put(x, y, shade3(liquidCol, y < liqY + 8 ? j * 1.15 : j));
      }
    }
  }

  // Voxel trees / pillars / lanterns
  if (theme.trees) {
    const r = mulberry32(theme.seed + 88);
    const trunk = hexRgba(theme.trees.trunk), leaf = hexRgba(theme.trees.leaf);
    let tx = 64;
    while (tx < W - 64) {
      if (r() < 0.78) {
        const sy = q(theme.surfBase + (nSurf(tx / W) - 0.5) * theme.surfAmp);
        if (sy < liqY - B) {
          const tb = Math.round(tx / B) * B;
          const th = 3 + Math.floor(r() * 2);
          for (let y = sy - th * B; y < sy; y++) {
            for (let x = tb; x < tb + B; x++) put(x, y, shade3(trunk, 0.92 + 0.14 * hash2(tb / B, Math.floor(y / B), 3)));
          }
          for (let ry = 0; ry < 3; ry++) {
            for (let cx = -2; cx <= 2; cx++) {
              if (ry === 0 && Math.abs(cx) === 2) continue;
              const x0 = tb + cx * B, y0 = sy - (th + 3 - ry) * B;
              for (let y = y0; y < y0 + B; y++) for (let x = x0; x < x0 + B; x++) {
                put(x, y, shade3(leaf, 0.88 + 0.24 * hash2(Math.floor(x / B), Math.floor(y / B), 11)));
              }
            }
          }
        }
      }
      tx += 96 + r() * 160;
    }
  }

  // Glowing accents (glowberries, sculk nodes, sea lanterns)
  if (theme.glowDots) {
    const r = mulberry32(theme.seed + 201);
    const gc = hexRgba(theme.glowDots);
    for (let i = 0; i < 42; i++) {
      const gx = q(40 + r() * (W - 80));
      const gy = q((theme.glowMinY ?? 180) + r() * ((theme.glowMaxY ?? 560) - (theme.glowMinY ?? 180)));
      for (let dy = -16; dy < 32; dy++) {
        for (let dx = -16; dx < 32; dx++) {
          const d = Math.hypot(dx - 8, dy - 8);
          if (d < 24) blend(gx + dx, gy + dy, gc, (1 - d / 24) * 0.28);
        }
      }
      for (let dy = 0; dy < B; dy++) for (let dx = 0; dx < B; dx++) put(gx + dx, gy + dy, gc);
    }
  }

  return encodePng(W, H, 3, img);
}

const WALLPAPERS = [
  { id: 'aurora-peaks', name: 'Aurora Peaks', seed: 101, sky: [[0, '#040914'], [0.45, '#091830'], [0.85, '#122c4f'], [1, '#1d446e']], stars: '#e0f2fe', aurora: ['#2dd4bf', '#818cf8'], far: '#142844', near: '#0f1f38', cap: '#e2f1ff', top: '#e2f1ff', sub: '#334155', deep: '#1e293b', farBase: 410, farAmp: 170, nearBase: 470, nearAmp: 110, surfBase: 550, surfAmp: 90, liqY: 592, liquid: '#1d4ed8', trees: { trunk: '#3b2416', leaf: '#14532d' } },
  { id: 'cherry-grove', name: 'Cherry Grove', seed: 202, sky: [[0, '#1e1b4b'], [0.38, '#581c87'], [0.7, '#be185d'], [1, '#fb923c']], stars: '#fde68a', orb: { x: 900, y: 170, s: 72, col: '#fef08a', glow: '#f472b6' }, far: '#4c1d4b', near: '#3b1540', cap: '#f9a8d4', top: '#65a30d', sub: '#5c3a21', deep: '#44403c', farBase: 410, farAmp: 120, nearBase: 460, nearAmp: 85, surfBase: 540, surfAmp: 110, liqY: 584, liquid: '#38bdf8', trees: { trunk: '#3b1d2a', leaf: '#f472b6' } },
  { id: 'nether-basalt', name: 'Nether Basalt', seed: 303, sky: [[0, '#1c0505'], [0.5, '#450a0a'], [0.85, '#7f1d1d'], [1, '#b45309']], stars: '#fb923c', starsFull: true, orb: { x: 260, y: 190, s: 64, col: '#fed7aa', glow: '#ef4444' }, far: '#291517', near: '#1c1113', cap: '#44403c', top: '#27272a', sub: '#18181b', deep: '#09090b', farBase: 360, farAmp: 160, nearBase: 430, farAmp2: 90, nearAmp: 110, surfBase: 545, surfAmp: 100, liqY: 576, liquid: '#ea580c', glowDots: '#fb923c', glowMinY: 460, glowMaxY: 660 },
  { id: 'lush-caverns', name: 'Lush Caverns', seed: 404, sky: [[0, '#071a12'], [0.45, '#0c291d'], [0.85, '#133d2c'], [1, '#091f16']], far: '#143326', near: '#0d261c', cap: '#4d7c0f', top: '#4d7c0f', sub: '#3f2e21', deep: '#292524', farBase: 330, farAmp: 110, nearBase: 420, nearAmp: 90, surfBase: 550, surfAmp: 100, liqY: 584, liquid: '#0284c7', glowDots: '#fde047', glowMinY: 110, glowMaxY: 440, trees: { trunk: '#422006', leaf: '#22c55e' } },
  { id: 'deep-dark', name: 'Deep Dark', seed: 505, sky: [[0, '#020617'], [0.5, '#07101f'], [1, '#030812']], stars: '#22d3ee', starsFull: true, far: '#0f172a', near: '#090f1d', cap: '#0e7490', top: '#0f172a', sub: '#090d16', deep: '#020617', farBase: 370, farAmp: 140, nearBase: 440, nearAmp: 95, surfBase: 540, surfAmp: 90, glowDots: '#22d3ee', glowMinY: 380, glowMaxY: 670 },
  { id: 'end-void', name: 'End Void', seed: 606, sky: [[0, '#090314'], [0.5, '#17072b'], [1, '#06020d']], stars: '#f0abfc', starsFull: true, orb: { x: 880, y: 150, s: 64, col: '#e879f9', glow: '#7e22ce' }, far: '#1e0b36', near: '#120624', cap: '#3b0764', top: '#d9cf9c', sub: '#a89f68', deep: '#1e1b4b', farBase: 390, farAmp: 130, nearBase: 460, nearAmp: 85, surfBase: 556, surfAmp: 75, glowDots: '#d946ef', glowMinY: 220, glowMaxY: 560 },
  { id: 'ocean-monument', name: 'Ocean Monument', seed: 707, sky: [[0, '#0c4a6e'], [0.45, '#075985'], [0.85, '#083344'], [1, '#042f2e']], stars: '#a5f3fc', orb: { x: 600, y: 90, s: 80, col: '#bae6fd', glow: '#2dd4bf' }, far: '#115e59', near: '#0f4c4a', cap: '#5eead4', top: '#2dd4bf', sub: '#0f766e', deep: '#134e4a', farBase: 380, farAmp: 140, nearBase: 450, nearAmp: 90, surfBase: 555, surfAmp: 85, glowDots: '#5eead4', glowMinY: 360, glowMaxY: 660 },
];

for (let i = 0; i < SKIN_SPECS.length; i++) {
  const s = SKIN_SPECS[i];
  writeFileSync(join(skinsDir, `${s.id}.png`), buildSkinPng(s, i));
}
for (let i = 0; i < CAPE_SPECS.length; i++) {
  const c = CAPE_SPECS[i];
  writeFileSync(join(capesDir, `${c.id}.png`), buildCapePng(c, i));
}
for (const w of WALLPAPERS) {
  writeFileSync(join(wallDir, `${w.id}.png`), renderWallpaper(w));
}

// Generate src/ui/wardrobeData.ts
const tsOut = `/** Built-in Minecraft Skin, Cape & Scenic Wallpaper presets (100% local, zero external dependency). */

export interface SkinPreset {
  id: string;
  name: string;
  model: 'classic' | 'slim';
  category: string;
  url: string;
}

export interface CapePreset {
  id: string;
  name: string;
  category: string;
  url: string;
}

export interface WallpaperPreset {
  id: string;
  name: string;
  url: string;
  accentHint: string;
}

export const SKIN_PRESETS: SkinPreset[] = ${JSON.stringify(
  SKIN_SPECS.map((s) => ({
    id: s.id,
    name: s.name,
    model: s.model,
    category: s.category,
    url: `/wardrobe/skins/${s.id}.png`,
  })),
  null,
  2,
)};

export const CAPE_PRESETS: CapePreset[] = ${JSON.stringify(
  CAPE_SPECS.map((c) => ({
    id: c.id,
    name: c.name,
    category: c.category,
    url: `/wardrobe/capes/${c.id}.png`,
  })),
  null,
  2,
)};

export const WALLPAPER_PRESETS: WallpaperPreset[] = ${JSON.stringify(
  [
    { id: 'overworld-dawn', name: 'Overworld Dawn', url: '/mc-bg.jpg?v=2', accentHint: '#38bdf8' },
    ...WALLPAPERS.map((w) => ({
      id: w.id,
      name: w.name,
      url: `/wallpapers/${w.id}.png`,
      accentHint: w.sky[w.sky.length - 1][1],
    })),
  ],
  null,
  2,
)};
`;

writeFileSync(join(root, 'src', 'ui', 'wardrobeData.ts'), tsOut);
console.log(
  `Generated ${SKIN_SPECS.length} skins, ${CAPE_SPECS.length} capes, ${WALLPAPERS.length} wallpapers + src/ui/wardrobeData.ts`,
);
