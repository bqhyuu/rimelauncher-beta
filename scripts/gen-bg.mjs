import { deflateSync } from 'node:zlib';
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
const W = 1280, H = 720, B = 16;
const root = join(dirname(fileURLToPath(import.meta.url)), '..');
function mulberry32(a) {
  return function () {
    a |= 0; a = (a + 0x6D2B79F5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
function hash2(x, y) {
  let h = (x * 374761393 + y * 668265263) | 0;
  h = ((h ^ (h >>> 13)) * 1274126177) | 0;
  h ^= h >>> 16;
  return (h >>> 0) / 4294967296;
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
const hex = (s) => [parseInt(s.slice(1, 3), 16), parseInt(s.slice(3, 5), 16), parseInt(s.slice(5, 7), 16)];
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
const shade = (c, f) => [c[0] * f, c[1] * f, c[2] * f];
const q = (v) => Math.round(v / B) * B;
const HORIZON = 520;
const WATER_Y = 576;
const SUN = { x: 880, y: 176, s: 64, glow: 280 };
const nSurf1 = noise1D(11, 6), nSurf2 = noise1D(23, 14);
const nFar = noise1D(37, 9), nNear = noise1D(51, 13);
const surfY = (x) => q(545 + (nSurf1(x / W) - 0.5) * 170 + (nSurf2(x / W) - 0.5) * 56);
const farY = (x) => q(398 - nFar(x / W) * 118);
const nearY = (x) => q(446 - nNear(x / W) * 66);
const C_GRASS = hex('#4f8f3d'), C_GRASS_HI = hex('#5da04a');
const C_DIRT = hex('#5f4128'), C_STONE = hex('#565a61');
const C_SAND = hex('#d2c188');
const C_WATER = hex('#2e6aa8'), C_WATER_HI = hex('#5b8ec9');
const C_FAR = hex('#1e3459'), C_NEAR = hex('#16294a');
const C_SNOW = hex('#dce7f2');
const C_TRUNK = hex('#4a3220'), C_LEAF = hex('#2f6b2a');
const C_CLOUD = hex('#eef4fb'), C_STAR = hex('#eaf2fc');
const C_SUN = hex('#ffe9b8'), C_GLOW = hex('#ff9d5c');
const SKY = [
  [0.00, hex('#070d1c')], [0.34, hex('#0d1a36')], [0.56, hex('#1d3a6b')],
  [0.72, hex('#3a6aa8')], [0.86, hex('#7fa3d4')], [1.00, hex('#a9c4e4')],
];
function skyColor(y) {
  const t = Math.min(y / HORIZON, 1);
  for (let i = 1; i < SKY.length; i++) {
    if (t <= SKY[i][0]) {
      const [t0, c0] = SKY[i - 1], [t1, c1] = SKY[i];
      const u = (t - t0) / (t1 - t0);
      return [c0[0] + (c1[0] - c0[0]) * u, c0[1] + (c1[1] - c0[1]) * u, c0[2] + (c1[2] - c0[2]) * u];
    }
  }
  return SKY[SKY.length - 1][1];
}
for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) put(x, y, skyColor(y));
{
  const r = mulberry32(7);
  for (let i = 0; i < 150; i++) {
    const sx = Math.floor(r() * W), sy = Math.floor(r() * 300);
    const a = 0.15 + r() * 0.55, s = r() < 0.25 ? 2 : 1;
    for (let dy = 0; dy < s; dy++) for (let dx = 0; dx < s; dx++) blend(sx + dx, sy + dy, C_STAR, a);
  }
}
const scx = SUN.x + SUN.s / 2, scy = SUN.y + SUN.s / 2;
for (let y = 0; y < HORIZON + 60; y++) for (let x = 0; x < W; x++) {
  const d = Math.hypot(x - scx, y - scy);
  if (d < SUN.glow) blend(x, y, C_GLOW, (1 - d / SUN.glow) * 0.34);
}
for (let y = SUN.y; y < SUN.y + SUN.s; y++) for (let x = SUN.x; x < SUN.x + SUN.s; x++) put(x, y, C_SUN);
for (let x = 0; x < W; x++) {
  const bx = Math.floor(x / B);
  const fy = farY(x);
  for (let y = fy; y < H; y++) {
    const j = 0.92 + 0.16 * hash2(bx, Math.floor(y / B));
    put(x, y, y < fy + B && fy < 330 ? shade(C_SNOW, j) : shade(C_FAR, j));
  }
}
for (let x = 0; x < W; x++) {
  const bx = Math.floor(x / B);
  const ny = nearY(x);
  for (let y = ny; y < H; y++) {
    const j = 0.92 + 0.16 * hash2(bx + 7, Math.floor(y / B));
    put(x, y, y < ny + B && ny < 400 ? shade(C_SNOW, j * 0.96) : shade(C_NEAR, j));
  }
}
for (let x = 0; x < W; x++) {
  const bx = Math.floor(x / B);
  const s = surfY(x);
  const under = s >= WATER_Y;
  for (let y = s; y < H; y++) {
    const by = Math.floor(y / B);
    const j = 0.90 + 0.20 * hash2(bx, by);
    let c;
    if (y < s + B) c = under ? C_SAND : (y < s + 6 ? C_GRASS_HI : C_GRASS);
    else if (y < s + 4 * B) c = C_DIRT;
    else c = C_STONE;
    put(x, y, shade(c, j));
  }
}
for (let x = 0; x < W; x++) {
  const s = surfY(x);
  if (s <= WATER_Y) continue;
  const bx = Math.floor(x / B);
  for (let y = WATER_Y; y < s; y++) {
    const by = Math.floor(y / B);
    const j = 0.94 + 0.12 * hash2(bx + 13, by);
    const c = y < WATER_Y + 6 ? C_WATER_HI : (hash2(bx, by + 31) < 0.18 ? C_WATER_HI : C_WATER);
    put(x, y, shade(c, j));
  }
}
{
  const r = mulberry32(99);
  let tx = 70;
  while (tx < W - 70) {
    if (r() < 0.8) {
      const s = surfY(tx);
      if (s < WATER_Y - 8) {
        const tb = Math.round(tx / B) * B;
        for (let y = s - 3 * B; y < s; y++) {
          const j = 0.9 + 0.2 * hash2(tb / B, Math.floor(y / B) + 5);
          for (let x = tb; x < tb + B; x++) put(x, y, shade(C_TRUNK, j));
        }
        for (let ry = 0; ry < 4; ry++) {
          for (let cx = -2; cx <= 2; cx++) {
            if ((ry === 0 || ry === 3) && Math.abs(cx) === 2) continue;
            const x0 = tb + cx * B, y0 = s - 7 * B + ry * B;
            for (let y = y0; y < y0 + B; y++) for (let x = x0; x < x0 + B; x++) {
              const j = 0.86 + 0.26 * hash2(Math.floor(x / B), Math.floor(y / B) + 9);
              let c = C_LEAF;
              if (ry === 0 && hash2(Math.floor(x / B) + 3, Math.floor(y / B)) < 0.45) c = C_SNOW;
              put(x, y, shade(c, j));
            }
          }
        }
      }
    }
    tx += 90 + r() * 170;
  }
}
{
  const r = mulberry32(1234);
  for (let i = 0; i < 6; i++) {
    const cx = Math.floor(r() * W), cy = 46 + Math.floor(r() * 170);
    const a = 0.5 + r() * 0.25;
    const rows = [[-2, 2], [-3, 3], [-2, 2]];
    rows.forEach(([a0, a1], ry) => {
      for (let c = a0; c <= a1; c++) {
        if (hash2(i * 31 + c, ry) < 0.18) continue;
        const x0 = cx + c * B, y0 = cy + ry * B;
        for (let y = y0; y < y0 + B; y++) for (let x = x0; x < x0 + B; x++) blend(x, y, C_CLOUD, a);
      }
    });
  }
}
const crcTable = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xEDB88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();
function crc32(buf) {
  let c = 0xFFFFFFFF;
  for (let i = 0; i < buf.length; i++) c = crcTable[(c ^ buf[i]) & 0xFF] ^ (c >>> 8);
  return (c ^ 0xFFFFFFFF) >>> 0;
}
function chunk(type, data) {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const t = Buffer.from(type, 'ascii');
  const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(Buffer.concat([t, data])));
  return Buffer.concat([len, t, data, crc]);
}
const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(W, 0); ihdr.writeUInt32BE(H, 4);
ihdr[8] = 8; ihdr[9] = 2;
const stride = 1 + W * 3;
const raw = Buffer.alloc(H * stride);
for (let y = 0; y < H; y++) {
  raw[y * stride] = 0;
  raw.set(img.subarray(y * W * 3, (y + 1) * W * 3), y * stride + 1);
}
const png = Buffer.concat([
  Buffer.from([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]),
  chunk('IHDR', ihdr),
  chunk('IDAT', deflateSync(raw, { level: 9 })),
  chunk('IEND', Buffer.alloc(0)),
]);
const out = join(root, 'public', 'mc-bg.png');
writeFileSync(out, png);
console.log(`mc-bg written: ${out} (${(png.length / 1024).toFixed(0)} KB, ${W}x${H})`);