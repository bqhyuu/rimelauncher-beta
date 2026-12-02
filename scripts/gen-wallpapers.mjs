#!/usr/bin/env node
/**
 * Generates 7 crisp 1280x720 atmospheric Minecraft biome wallpapers (PNG)
 * with smooth sky gradients, stars/particles, aurora/nebula light shafts,
 * multi-layer voxel-stepped mountain & tree silhouettes, and water reflections.
 */
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const W = 1280;
const H = 720;
const OUT_DIR = path.resolve('public/wallpapers');
fs.mkdirSync(OUT_DIR, { recursive: true });

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c ^= buf[i];
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const t = Buffer.from(type, 'ascii');
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([t, data])), 0);
  return Buffer.concat([len, t, data, crc]);
}

function encodeRgbPng(w, h, rgb) {
  const stride = w * 3;
  const raw = Buffer.alloc(h * (1 + stride));
  for (let y = 0; y < h; y++) {
    raw[y * (1 + stride)] = 0;
    rgb.copy(raw, y * (1 + stride) + 1, y * stride, (y + 1) * stride);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 2; // RGB
  const idat = zlib.deflateSync(raw, { level: 6 });
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', idat),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
}

function lerp(a, b, t) {
  return a + (b - a) * t;
}

function hash(n) {
  let x = Math.sin(n * 127.1 + 311.7) * 43758.5453123;
  return x - Math.floor(x);
}

function noise1D(x, seed) {
  const i = Math.floor(x);
  const f = x - i;
  const u = f * f * (3 - 2 * f);
  return lerp(hash(i + seed * 57.0), hash(i + 1 + seed * 57.0), u);
}

function fbm(x, seed) {
  return (
    0.55 * noise1D(x, seed) +
    0.28 * noise1D(x * 2.03, seed + 11) +
    0.17 * noise1D(x * 4.11, seed + 23)
  );
}

const SCENES = [
  {
    id: 'aurora-peaks',
    skyTop: [6, 13, 28],
    skyMid: [12, 34, 62],
    skyBot: [28, 78, 112],
    aurora: [46, 226, 186],
    aurora2: [126, 108, 252],
    sun: null,
    layers: [
      { y: 0.48, amp: 0.16, block: 8, col: [19, 36, 61], snow: [162, 212, 240] },
      { y: 0.58, amp: 0.14, block: 10, col: [13, 25, 44], snow: [195, 232, 252] },
      { y: 0.69, amp: 0.09, block: 12, col: [8, 16, 30], trees: true },
    ],
    waterY: 0.76,
    glowCol: [255, 196, 110],
    seed: 1,
  },
  {
    id: 'cherry-grove',
    skyTop: [24, 14, 44],
    skyMid: [76, 36, 88],
    skyBot: [198, 96, 144],
    aurora: [255, 146, 194],
    aurora2: [168, 98, 230],
    sun: { x: 0.72, y: 0.30, r: 44, col: [255, 226, 206] },
    layers: [
      { y: 0.52, amp: 0.14, block: 8, col: [56, 28, 68] },
      { y: 0.62, amp: 0.12, block: 10, col: [38, 19, 49], snow: [244, 142, 186] },
      { y: 0.72, amp: 0.08, block: 12, col: [22, 12, 32], trees: true },
    ],
    waterY: 0.79,
    glowCol: [255, 168, 212],
    seed: 2,
  },
  {
    id: 'nether-basalt',
    skyTop: [18, 6, 8],
    skyMid: [58, 14, 14],
    skyBot: [168, 48, 18],
    aurora: [255, 98, 28],
    aurora2: [190, 34, 24],
    sun: null,
    ceiling: true,
    layers: [
      { y: 0.50, amp: 0.18, block: 12, col: [44, 24, 28] },
      { y: 0.62, amp: 0.14, block: 14, col: [28, 16, 20] },
      { y: 0.73, amp: 0.09, block: 16, col: [17, 10, 14] },
    ],
    waterY: 0.80,
    lava: true,
    glowCol: [255, 134, 36],
    seed: 3,
  },
  {
    id: 'lush-caverns',
    skyTop: [6, 18, 18],
    skyMid: [12, 42, 38],
    skyBot: [26, 86, 68],
    aurora: [72, 232, 152],
    aurora2: [246, 194, 84],
    sun: null,
    ceiling: true,
    layers: [
      { y: 0.52, amp: 0.15, block: 10, col: [14, 38, 34], snow: [52, 156, 104] },
      { y: 0.63, amp: 0.12, block: 12, col: [10, 27, 24], snow: [74, 190, 124] },
      { y: 0.74, amp: 0.08, block: 12, col: [6, 17, 16], trees: true },
    ],
    waterY: 0.80,
    glowCol: [255, 214, 102],
    seed: 4,
  },
  {
    id: 'deep-dark',
    skyTop: [3, 8, 15],
    skyMid: [6, 20, 32],
    skyBot: [10, 44, 58],
    aurora: [24, 206, 224],
    aurora2: [14, 118, 156],
    sun: null,
    ceiling: true,
    layers: [
      { y: 0.52, amp: 0.14, block: 12, col: [7, 22, 32] },
      { y: 0.63, amp: 0.11, block: 14, col: [5, 15, 23], snow: [18, 168, 188] },
      { y: 0.74, amp: 0.07, block: 16, col: [3, 9, 15] },
    ],
    waterY: 0.82,
    glowCol: [42, 232, 244],
    seed: 5,
  },
  {
    id: 'end-void',
    skyTop: [8, 4, 18],
    skyMid: [22, 10, 44],
    skyBot: [56, 22, 92],
    aurora: [192, 84, 255],
    aurora2: [112, 56, 220],
    sun: { x: 0.50, y: 0.27, r: 48, col: [216, 148, 255] },
    layers: [
      { y: 0.56, amp: 0.12, block: 12, col: [42, 28, 66], snow: [214, 206, 156] },
      { y: 0.67, amp: 0.10, block: 14, col: [26, 16, 46], snow: [228, 220, 168] },
      { y: 0.77, amp: 0.07, block: 16, col: [15, 9, 28] },
    ],
    waterY: 0.85,
    glowCol: [216, 116, 255],
    seed: 6,
  },
  {
    id: 'ocean-monument',
    skyTop: [4, 16, 30],
    skyMid: [8, 44, 68],
    skyBot: [20, 108, 134],
    aurora: [56, 224, 214],
    aurora2: [52, 148, 236],
    sun: { x: 0.28, y: 0.24, r: 42, col: [186, 246, 255] },
    layers: [
      { y: 0.54, amp: 0.13, block: 12, col: [12, 52, 72], snow: [74, 192, 186] },
      { y: 0.65, amp: 0.10, block: 14, col: [8, 36, 52], snow: [96, 222, 212] },
      { y: 0.75, amp: 0.06, block: 16, col: [5, 22, 34] },
    ],
    waterY: 0.78,
    glowCol: [134, 252, 244],
    seed: 7,
  },
];

for (const sc of SCENES) {
  const buf = Buffer.alloc(W * H * 3);

  // Precompute voxel heightmaps per layer
  const heights = sc.layers.map((L, idx) => {
    const arr = new Int32Array(W);
    for (let x = 0; x < W; x++) {
      const bx = Math.floor(x / L.block) * L.block;
      const n = fbm((bx / W) * 6.2, sc.seed * 10 + idx * 3);
      let h = Math.floor((L.y - (n - 0.5) * L.amp * 2) * H);
      h = Math.floor(h / L.block) * L.block;
      arr[x] = h;
    }
    if (L.trees) {
      for (let tx = 40; tx < W - 40; tx += 46) {
        if (hash(tx + sc.seed * 19) > 0.42) {
          const baseH = arr[tx];
          const th = 28 + Math.floor(hash(tx * 3 + sc.seed) * 32);
          for (let dx = -14; dx <= 14; dx++) {
            const wHere = Math.abs(dx);
            const stepH = Math.max(0, th - wHere * 2.2);
            if (tx + dx >= 0 && tx + dx < W) {
              arr[tx + dx] = Math.min(arr[tx + dx], Math.floor((baseH - stepH) / 6) * 6);
            }
          }
        }
      }
    }
    return arr;
  });

  const ceilMap = sc.ceiling
    ? Int32Array.from({ length: W }, (_, x) => {
        const bx = Math.floor(x / 14) * 14;
        return Math.floor((0.08 + fbm((bx / W) * 7.5, sc.seed * 31) * 0.14) * H);
      })
    : null;

  const waterPx = Math.floor(sc.waterY * H);

  for (let y = 0; y < H; y++) {
    const ty = y / H;
    for (let x = 0; x < W; x++) {
      let r, g, b;
      const mirrorY = y >= waterPx ? Math.max(0, waterPx - (y - waterPx) - 1) : y;
      const mty = mirrorY / H;

      // Sky gradient
      if (mty < 0.42) {
        const k = mty / 0.42;
        r = lerp(sc.skyTop[0], sc.skyMid[0], k);
        g = lerp(sc.skyTop[1], sc.skyMid[1], k);
        b = lerp(sc.skyTop[2], sc.skyMid[2], k);
      } else {
        const k = Math.min(1, (mty - 0.42) / 0.40);
        r = lerp(sc.skyMid[0], sc.skyBot[0], k);
        g = lerp(sc.skyMid[1], sc.skyBot[1], k);
        b = lerp(sc.skyMid[2], sc.skyBot[2], k);
      }

      // Aurora / light curtain waves
      const ax = x / W;
      const wave = Math.sin(ax * 7.5 + sc.seed * 1.7) * 0.07 + Math.cos(ax * 13.0 - sc.seed) * 0.03;
      const bandDist = Math.abs(mty - (0.24 + wave));
      if (bandDist < 0.18) {
        const str = Math.pow(1 - bandDist / 0.18, 2.2) * (0.42 + 0.35 * Math.sin(ax * 19 + sc.seed));
        const mix = 0.5 + 0.5 * Math.sin(ax * 5 + sc.seed);
        const ac = [
          lerp(sc.aurora[0], sc.aurora2[0], mix),
          lerp(sc.aurora[1], sc.aurora2[1], mix),
          lerp(sc.aurora[2], sc.aurora2[2], mix),
        ];
        r += ac[0] * str * 0.65;
        g += ac[1] * str * 0.65;
        b += ac[2] * str * 0.65;
      }

      // Square Minecraft moon / sun
      if (sc.sun) {
        const sx = sc.sun.x * W;
        const sy = sc.sun.y * H;
        const dx = Math.abs(x - sx);
        const dy = Math.abs(mirrorY - sy);
        const maxD = Math.max(dx, dy);
        if (maxD < sc.sun.r) {
          r = sc.sun.col[0];
          g = sc.sun.col[1];
          b = sc.sun.col[2];
        } else if (maxD < sc.sun.r * 2.8) {
          const glow = Math.pow(1 - (maxD - sc.sun.r) / (sc.sun.r * 1.8), 2.4) * 0.45;
          r += sc.sun.col[0] * glow;
          g += sc.sun.col[1] * glow;
          b += sc.sun.col[2] * glow;
        }
      }

      // Terrain layers (painter's order)
      for (let li = 0; li < sc.layers.length; li++) {
        const L = sc.layers[li];
        const hy = heights[li][x];
        if (mirrorY >= hy) {
          const depth = mirrorY - hy;
          if (L.snow && depth < 6) {
            r = L.snow[0];
            g = L.snow[1];
            b = L.snow[2];
          } else {
            const fog = Math.min(0.32, (depth / H) * 0.5);
            r = lerp(L.col[0], sc.skyBot[0], fog * (0.5 - li * 0.15));
            g = lerp(L.col[1], sc.skyBot[1], fog * (0.5 - li * 0.15));
            b = lerp(L.col[2], sc.skyBot[2], fog * (0.5 - li * 0.15));
          }
        }
      }

      // Cave ceiling if underground biome
      if (ceilMap && mirrorY < ceilMap[x]) {
        r = sc.skyTop[0] * 0.7;
        g = sc.skyTop[1] * 0.7;
        b = sc.skyTop[2] * 0.7;
      }

      // Water / lava shading on lower reflection plane
      if (y >= waterPx) {
        const rip = Math.sin(y * 0.35 + x * 0.04) * 6;
        if (sc.lava) {
          const lGlow = 0.65 + 0.25 * Math.sin(x * 0.03 + y * 0.15);
          r = lerp(r, 245, 0.62 * lGlow) + rip;
          g = lerp(g, 92, 0.55 * lGlow);
          b = lerp(b, 18, 0.65);
        } else {
          r = r * 0.68 + rip * 0.4;
          g = g * 0.76 + rip * 0.5;
          b = b * 0.88 + 10;
        }
      }

      const idx = (y * W + x) * 3;
      buf[idx] = Math.max(0, Math.min(255, Math.round(r)));
      buf[idx + 1] = Math.max(0, Math.min(255, Math.round(g)));
      buf[idx + 2] = Math.max(0, Math.min(255, Math.round(b)));
    }
  }

  // Crisp square voxel stars / spore / ember particles
  for (let i = 0; i < 160; i++) {
    const px = Math.floor(hash(i * 13.7 + sc.seed) * (W - 6)) + 3;
    const py = Math.floor(hash(i * 29.3 + sc.seed * 7) * (waterPx - 20)) + 8;
    const sz = i % 5 === 0 ? 3 : 2;
    const col = i % 3 === 0 ? sc.glowCol : [235, 246, 255];
    for (let dy = 0; dy < sz; dy++) {
      for (let dx = 0; dx < sz; dx++) {
        const idx = ((py + dy) * W + (px + dx)) * 3;
        buf[idx] = col[0];
        buf[idx + 1] = col[1];
        buf[idx + 2] = col[2];
      }
    }
  }

  fs.writeFileSync(path.join(OUT_DIR, `${sc.id}.png`), encodeRgbPng(W, H, buf));
}
console.log('Generated 7 HD 1280x720 Minecraft biome wallpapers.');
