#!/usr/bin/env node
/**
 * Fast, high-fidelity 1920x1080 3D Minecraft Voxel Shader Renderer (WebGL2).
 * Builds a real 3D culled voxel chunk mesh with Minecraft-style per-vertex AO,
 * 16x16 pixel-art procedural texture atlas, directional shadow mapping,
 * planar reflective rippled water, warm lantern lighting, and atmospheric fog.
 * Renders all 3 scenes in ~5 seconds total.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { spawn } from 'node:child_process';

const ROOT = process.cwd();
const W = 1920;
const H = 1080;

const HTML = `<!DOCTYPE html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;padding:0;overflow:hidden;background:#070d16;}
canvas{display:block;width:${W}px;height:${H}px;}
</style></head><body>
<canvas id="c" width="${W}" height="${H}"></canvas>
<script>window.onerror = (m,u,l) => { document.title = "ERR:" + m + "@" + l; };
try {
const W = ${W}, H = ${H};
const params = new URLSearchParams(location.search);
const SCENE_NAME = params.get('scene') || 'fjord';
const SCENE = SCENE_NAME === 'dawn' ? 1 : SCENE_NAME === 'taiga' ? 2 : 0;

const canvas = document.getElementById('c');
const gl = canvas.getContext('webgl2', { preserveDrawingBuffer: true, antialias: true });
if (!gl) throw new Error('No WebGL2');

// Deterministic RNG & 2D noise
function hash2(x, y) {
  let n = Math.sin(x * 127.1 + y * 311.7) * 43758.5453123;
  return n - Math.floor(n);
}
function vnoise(x, y) {
  const ix = Math.floor(x), iy = Math.floor(y);
  let fx = x - ix, fy = y - iy;
  fx = fx * fx * (3 - 2 * fx);
  fy = fy * fy * (3 - 2 * fy);
  const a = hash2(ix, iy), b = hash2(ix + 1, iy);
  const c = hash2(ix, iy + 1), d = hash2(ix + 1, iy + 1);
  return (a * (1 - fx) + b * fx) * (1 - fy) + (c * (1 - fx) + d * fx) * fy;
}
function fbm(x, y, oct = 5) {
  let v = 0, a = 0.5;
  for (let i = 0; i < oct; i++) {
    v += a * vnoise(x, y);
    const nx = x * 0.8 + y * 0.6;
    const ny = -x * 0.6 + y * 0.8;
    x = nx * 2.02 + 17.1; y = ny * 2.02 + 31.7;
    a *= 0.5;
  }
  return v;
}

// World grid: X in [-76..75] (152), Y in [0..63] (64, water=8), Z in [0..151] (152)
const SX = 152, SY = 64, SZ = 152, OX = 76, WATER_Y = 8;
const grid = new Uint8Array(SX * SY * SZ);
const idx = (x, y, z) => ((y * SZ + z) * SX + (x + OX));
const inBounds = (x, y, z) => x >= -OX && x < SX - OX && y >= 0 && y < SY && z >= 0 && z < SZ;
const getB = (x, y, z) => inBounds(x, y, z) ? grid[idx(x, y, z)] : 0;
const setB = (x, y, z, v) => { if (inBounds(x, y, z)) grid[idx(x, y, z)] = v; };

// Block IDs:
// 0 air, 1 snow, 2 snow_side, 3 stone, 4 deepslate, 5 spruce_log, 6 spruce_leaves,
// 7 spruce_planks, 8 cobble, 9 lantern, 10 window_glow, 11 dark_roof, 12 ice, 13 moss_grass

function riverCenter(z) {
  if (SCENE === 1) return -5 + Math.sin(z * 0.036) * 14;
  if (SCENE === 2) return 2 + Math.sin(z * 0.048) * 7;
  return -3 + Math.sin(z * 0.036) * 11 + Math.cos(z * 0.017) * 5;
}
function riverHalfWidth(z) {
  if (SCENE === 1) return 11 + 4 * Math.sin(z * 0.025 + 1.0);
  if (SCENE === 2) return 5.5 + 1.8 * Math.sin(z * 0.04);
  return 9.5 + 3.8 * Math.sin(z * 0.024 + 0.5) + Math.max(0, (z - 55) * 0.07);
}
function smoothstep(e0, e1, x) {
  const t = Math.max(0, Math.min(1, (x - e0) / (e1 - e0)));
  return t * t * (3 - 2 * t);
}

const hMap = new Int16Array(SX * SZ);
const cabCenter = SCENE === 2 ? [-10, 32] : [-17, 42];

// 1. Generate voxel terrain
for (let z = 0; z < SZ; z++) {
  const rc = riverCenter(z);
  const rw = riverHalfWidth(z);
  const distF = smoothstep(20, 125, z);
  for (let x = -OX; x < SX - OX; x++) {
    const dRiver = Math.abs(x - rc);
    const bankT = smoothstep(rw - 1.5, rw + 15, dRiver);
    const sideF = smoothstep(rw + 3, rw + 50, dRiver);
    const offX = SCENE === 1 ? 14.3 : SCENE === 2 ? -9.1 : 3.7;
    const offZ = SCENE === 1 ? 5.2 : SCENE === 2 ? 19.4 : -2.1;
    const n1 = fbm((x + offX) * 0.022, (z + offZ) * 0.022, 5);
    let ridge = 1.0 - Math.abs(vnoise((x + 5.2) * 0.028, (z + 9.1) * 0.028) * 2 - 1);
    ridge = Math.pow(ridge, 1.75);

    let h;
    if (SCENE === 2) {
      const hills = (n1 * 12 + ridge * 9) * bankT;
      const farP = Math.pow(Math.max(0, ridge * 0.72 + n1 * 0.45), 1.35) * 32 * smoothstep(68, 138, z);
      h = WATER_Y - 3 + (5 + hills + farP) * bankT;
    } else if (SCENE === 1) {
      const shore = (n1 * 10 + ridge * 14) * sideF;
      const peaks = (ridge * 40 + n1 * 20) * smoothstep(42, 128, z) * smoothstep(rw - 2, rw + 18, dRiver);
      const gap = 1.0 - 0.36 * Math.exp(-Math.pow((x + 8) / 25, 2));
      h = WATER_Y - 3 + (4.5 + (shore + peaks) * gap) * bankT;
    } else {
      // Flagship Glacial Fjord Dusk
      const shore = (n1 * 11 + ridge * 13) * sideF;
      const peaks = (ridge * 40 + n1 * 19) * distF * smoothstep(rw - 3, rw + 19, dRiver);
      // Open upper-left/center saddle for calm UI legibility; dramatic peaks right & far-left
      const gap = 1.0 - 0.42 * Math.exp(-Math.pow((x + 9) / 27, 2)) * smoothstep(28, 95, z);
      h = WATER_Y - 3 + (4.8 + (shore + peaks) * gap) * bankT;
    }

    // Flatten cozy cabin terrace
    const dCab = Math.hypot(x - cabCenter[0], (z - cabCenter[1]) * 1.1);
    if (dCab < 11.5) {
      const t = smoothstep(11.5, 5.5, dCab);
      h = h * (1 - t) + (WATER_Y + 3.2) * t;
    }

    const hi = Math.max(2, Math.min(SY - 3, Math.floor(h)));
    hMap[z * SX + (x + OX)] = hi;
  }
}

for (let z = 0; z < SZ; z++) {
  const rc = riverCenter(z), rw = riverHalfWidth(z);
  for (let x = -OX; x < SX - OX; x++) {
    const hi = hMap[z * SX + (x + OX)];
    const hx = x + 1 < SX - OX ? hMap[z * SX + (x + 1 + OX)] : hi;
    const hz = z + 1 < SZ ? hMap[(z + 1) * SX + (x + OX)] : hi;
    const slope = Math.max(Math.abs(hx - hi), Math.abs(hz - hi));

    for (let y = 0; y <= hi; y++) {
      if (y === hi && hi >= WATER_Y + 1) {
        if (slope >= 3 && hi < WATER_Y + 22) setB(x, y, z, 3);
        else if (SCENE === 1 && hi <= WATER_Y + 3 && hash2(x * 0.4, z * 0.4) > 0.45) setB(x, y, z, 13);
        else setB(x, y, z, 1);
      } else if (y >= hi - 1 && hi >= WATER_Y + 10) {
        setB(x, y, z, 3);
      } else {
        setB(x, y, z, y < WATER_Y + 3 ? 4 : 3);
      }
    }
    // Shore ice sheets on snowy fjord banks
    if (hi < WATER_Y && SCENE !== 1) {
      const dR = Math.abs(x - rc);
      if (dR > rw - 2.3 && hash2(x * 0.37, z * 0.37) > 0.42) {
        setB(x, WATER_Y, z, 12);
      }
    }
  }
}

// 2. Build cozy alpine timber cabin + stone chimney + wooden dock + lanterns
const lights = [];
function buildCabin(cx, cy, cz) {
  // Foundation & stone porch
  for (let dx = -1; dx <= 9; dx++)
    for (let dz = -1; dz <= 7; dz++)
      for (let dy = -3; dy <= 0; dy++)
        setB(cx + dx, cy + dy, cz + dz, dy === 0 && (dx === -1 || dx === 9 || dz === -1 || dz === 7) ? 0 : 8);

  // Walls
  for (let dy = 1; dy <= 4; dy++) {
    for (let dx = 0; dx <= 8; dx++) {
      for (let dz = 0; dz <= 6; dz++) {
        const ex = dx === 0 || dx === 8, ez = dz === 0 || dz === 6;
        if (ex && ez) setB(cx + dx, cy + dy, cz + dz, 5);
        else if (ex || ez) {
          let blk = 7;
          if (dy === 2 || dy === 3) {
            if (dz === 0 && (dx === 2 || dx === 3 || dx === 6)) blk = 10;
            if (dx === 0 && (dz === 2 || dz === 4)) blk = 10;
          }
          setB(cx + dx, cy + dy, cz + dz, blk);
        } else {
          setB(cx + dx, cy + dy, cz + dz, 0);
        }
      }
    }
  }
  // Pitched dark-oak & snow roof
  for (let ry = 0; ry <= 4; ry++) {
    const y = cy + 5 + ry;
    const minX = ry - 1, maxX = 8 - ry + 1;
    for (let dz = -1; dz <= 7; dz++) {
      setB(cx + minX, y, cz + dz, 11);
      setB(cx + maxX, y, cz + dz, 11);
      if (ry >= 1) {
        setB(cx + minX, y + 1, cz + dz, 1); // snow layer on slope
        setB(cx + maxX, y + 1, cz + dz, 1);
      }
      if (dz === 0 || dz === 6) {
        for (let dx = minX + 1; dx < maxX; dx++) {
          setB(cx + dx, y, cz + dz, (ry === 1 && dx === 4) ? 10 : 7);
        }
      }
    }
  }
  // Ridge cap snow
  for (let dz = -1; dz <= 7; dz++) setB(cx + 4, cy + 10, cz + dz, 1);

  // Cobblestone chimney
  for (let dy = 2; dy <= 11; dy++) {
    setB(cx + 7, cy + dy, cz + 5, 8);
    if (dy <= 10) setB(cx + 6, cy + dy, cz + 5, 8);
  }

  // Wooden pier jutting toward the fjord (+X since cabin is on -X right bank)
  const py = WATER_Y + 1;
  for (let dx = 9; dx <= 15; dx++) {
    for (let dz = 1; dz <= 3; dz++) {
      setB(cx + dx, py, cz + dz, 7);
      if ((dx === 9 || dx === 12 || dx === 15) && (dz === 1 || dz === 3)) {
        for (let y = py - 1; y >= WATER_Y - 3; y--) setB(cx + dx, y, cz + dz, 5);
      }
    }
  }
  // Dock lantern post at pier tip
  for (let y = py + 1; y <= py + 3; y++) setB(cx + 15, y, cz + 1, 5);
  setB(cx + 15, py + 4, cz + 1, 9);
  lights.push([cx + 15.5, py + 4.5, cz + 1.5, 1.05]);

  // Path lantern by cabin front
  for (let y = cy + 1; y <= cy + 3; y++) setB(cx + 10, y, cz - 2, 5);
  setB(cx + 10, cy + 4, cz - 2, 9);
  lights.push([cx + 10.5, cy + 4.5, cz - 1.5, 0.9]);

  // Cabin glow light
  lights.push([cx + 4.5, cy + 3.0, cz - 0.5, 1.15]);
  lights.push([cx + 8.5, cy + 3.0, cz + 3.0, 0.95]);

  // Second small cottage further along right bank in flagship & taiga scenes
  if (SCENE !== 1) {
    const bx = cx - 10, bz = cz + 16;
    const by = hMap[bz * SX + (bx + OX)];
    for (let dy = -2; dy <= 3; dy++)
      for (let dx = 0; dx <= 5; dx++)
        for (let dz = 0; dz <= 4; dz++) {
          if (dy <= 0) setB(bx + dx, by + dy, bz + dz, 8);
          else if (dx === 0 || dx === 5 || dz === 0 || dz === 4) {
            const win = dy === 2 && ((dz === 0 && dx === 2) || (dx === 0 && dz === 2));
            setB(bx + dx, by + dy, bz + dz, win ? 10 : ((dx === 0 || dx === 5) && (dz === 0 || dz === 4) ? 5 : 7));
          }
        }
    for (let ry = 0; ry <= 3; ry++)
      for (let dz = -1; dz <= 5; dz++) {
        setB(bx + ry - 1, by + 4 + ry, bz + dz, 11);
        setB(bx + 6 - ry, by + 4 + ry, bz + dz, 11);
        setB(bx + ry - 1, by + 5 + ry, bz + dz, 1);
        setB(bx + 6 - ry, by + 5 + ry, bz + dz, 1);
      }
    lights.push([bx + 2.0, by + 2.5, bz - 0.5, 0.75]);
  }

  // Lantern bridge in taiga scene
  if (SCENE === 2) {
    const bz = 21;
    for (let x = -5; x <= 7; x++) {
      const arch = Math.round(Math.sin(((x + 5) / 12) * Math.PI) * 1.4);
      for (let dz = 0; dz <= 2; dz++) {
        setB(x, WATER_Y + 1 + arch, bz + dz, 7);
        if (dz === 0 || dz === 2) setB(x, WATER_Y + 2 + arch, bz + dz, (x % 3 === 0) ? 5 : 0);
      }
    }
    setB(-2, WATER_Y + 4, bz, 5);
    setB(-2, WATER_Y + 5, bz, 9);
    lights.push([-1.5, WATER_Y + 5.5, bz + 0.5, 0.95]);
  }
}

buildCabin(cabCenter[0] - 3, WATER_Y + 3, cabCenter[1] - 3);

// 3. Plant Minecraft spruce pine forest
for (let gz = 2; gz < Math.floor(SZ / 5) - 2; gz++) {
  for (let gx = -Math.floor(OX / 5) + 1; gx < Math.floor((SX - OX) / 5) - 1; gx++) {
    const r = hash2(gx + 13.7, gz + 29.1);
    if (r > (SCENE === 2 ? 0.62 : 0.48)) continue;
    const tx = gx * 5 + Math.floor(hash2(gx + 3.1, gz + 7.9) * 3);
    const tz = gz * 5 + Math.floor(hash2(gx + 9.4, gz + 1.3) * 3);
    if (tz < 10 || tz > SZ - 6 || tx < -OX + 4 || tx > SX - OX - 5) continue;
    if (Math.abs(tx - riverCenter(tz)) < riverHalfWidth(tz) + 2.5) continue;
    if (Math.hypot(tx - cabCenter[0], tz - cabCenter[1]) < 12.5) continue;
    if (SCENE !== 1 && Math.hypot(tx - (cabCenter[0] + 12), tz - (cabCenter[1] + 14)) < 7.5) continue;

    const baseH = hMap[tz * SX + (tx + OX)];
    if (baseH < WATER_Y + 1 || baseH > WATER_Y + 24) continue;
    const th = 6 + Math.floor(hash2(gx + 41.3, gz + 11.9) * 5);

    for (let dy = 1; dy <= th; dy++) setB(tx, baseH + dy, tz, 5);
    const crownTop = baseH + th + 2;
    for (let dy = 3; dy <= th + 2; dy++) {
      const ft = (th + 2) - dy;
      const rad = ft === 0 ? 0 : ft === 1 ? 1 : ft === 2 ? 1 : ft === 3 ? 2 : ft === 4 ? 1 : ft === 5 ? 2 : ft === 6 ? 3 : 2;
      for (let ox = -rad; ox <= rad; ox++) {
        for (let oz = -rad; oz <= rad; oz++) {
          if (Math.abs(ox) + Math.abs(oz) > rad + 1) continue;
          if (ox === 0 && oz === 0 && dy <= th) continue;
          const isSnowCap = (ft === 0) || (ft === 1 && Math.abs(ox) + Math.abs(oz) <= 1);
          setB(tx + ox, baseH + dy, tz + oz, isSnowCap ? 1 : 6);
        }
      }
    }
    setB(tx, crownTop, tz, 1);
  }
}

// 4. Build procedural 16x16 pixel-art Minecraft texture atlas (16 tiles x 16px = 256x16)
const ATLAS_TILES = 16;
const TILE_PX = 16;
const atlasData = new Uint8Array(ATLAS_TILES * TILE_PX * TILE_PX * 4);
function putTex(tile, px, py, r, g, b) {
  const i = (py * (ATLAS_TILES * TILE_PX) + tile * TILE_PX + px) * 4;
  atlasData[i] = Math.max(0, Math.min(255, Math.round(r)));
  atlasData[i + 1] = Math.max(0, Math.min(255, Math.round(g)));
  atlasData[i + 2] = Math.max(0, Math.min(255, Math.round(b)));
  atlasData[i + 3] = 255;
}

for (let t = 0; t < ATLAS_TILES; t++) {
  for (let py = 0; py < 16; py++) {
    for (let px = 0; px < 16; px++) {
      const n1 = hash2(px + t * 23, py + t * 11);
      const n2 = hash2(Math.floor(px / 2) + t * 7, Math.floor(py / 2) + t * 17);
      let r = 200, g = 200, b = 200;
      if (t === 1) { // Snow top
        const f = n1 * 0.5 + n2 * 0.5;
        r = 216 + f * 30; g = 228 + f * 24; b = 242 + f * 13;
      } else if (t === 2) { // Snow side skirt
        if (py < 6 || (py === 6 && n1 > 0.45)) {
          r = 218 + n1 * 26; g = 230 + n1 * 20; b = 244 + n1 * 10;
        } else {
          r = 76 + n1 * 28; g = 88 + n1 * 28; b = 104 + n1 * 28;
        }
      } else if (t === 3) { // Stone
        const band = hash2(Math.floor(px / 3) + 4, py);
        const f = n1 * 0.5 + band * 0.5;
        r = 84 + f * 48; g = 94 + f * 48; b = 110 + f * 48;
      } else if (t === 4) { // Deepslate
        const f = n1 * 0.6 + n2 * 0.4;
        r = 44 + f * 32; g = 54 + f * 34; b = 68 + f * 38;
      } else if (t === 5) { // Spruce log bark
        const bk = hash2(px, Math.floor(py / 3) + 2);
        r = 48 + bk * 34; g = 34 + bk * 24; b = 22 + bk * 18;
      } else if (t === 6) { // Spruce leaves - deep rich pine needles, zero horizontal stripe noise
        const f = n1 * 0.55 + n2 * 0.45;
        r = 18 + f * 22; g = 44 + f * 34; b = 38 + f * 28;
      } else if (t === 7) { // Spruce planks
        const seam = (py % 4 === 0) ? 0.68 : 1.0;
        const gr = hash2(Math.floor(px / 4) + 9, py);
        r = (92 + gr * 34) * seam; g = (62 + gr * 26) * seam; b = (38 + gr * 18) * seam;
      } else if (t === 8) { // Cobblestone
        const mortar = ((px + Math.floor(py / 4) * 2) % 5 === 0 || py % 4 === 0) ? 0.7 : 1.0;
        r = (76 + n2 * 48) * mortar; g = (84 + n2 * 48) * mortar; b = (98 + n2 * 50) * mortar;
      } else if (t === 9) { // Lantern (iron frame + warm amber core)
        const edge = px < 2 || px > 13 || py < 2 || py > 13;
        if (edge) { r = 36; g = 42; b = 52; }
        else { r = 255; g = 204 - n1 * 24; b = 104 - n1 * 20; }
      } else if (t === 10) { // Cabin window glow with muntins
        const mullion = px === 0 || px === 15 || py === 0 || py === 15 || px === 8 || py === 8;
        if (mullion) { r = 56; g = 38; b = 24; }
        else { r = 255; g = 194 + n2 * 28; b = 98 + n2 * 24; }
      } else if (t === 11) { // Dark oak roof
        const slat = (py % 4 === 0) ? 0.68 : 1.0;
        r = (42 + n1 * 26) * slat; g = (32 + n1 * 20) * slat; b = (28 + n1 * 18) * slat;
      } else if (t === 12) { // Glacial ice
        r = 126 + n2 * 54; g = 176 + n2 * 46; b = 214 + n2 * 34;
      } else if (t === 13) { // Mossy alpine grass
        r = 56 + n1 * 32; g = 98 + n1 * 38; b = 68 + n1 * 26;
      }
      putTex(t, px, py, r, g, b);
    }
  }
}

// 5. Build culled voxel face mesh with Minecraft smooth per-vertex AO
// Vertex layout: pos(3), norm(3), uv(2), tile(1), ao(1), emissive(1) = 11 floats
const verts = [];
const FACES = [
  { d: [0, 1, 0], corners: [[0,1,0],[0,1,1],[1,1,1],[1,1,0]], uvs: [[0,0],[0,1],[1,1],[1,0]] }, // +Y
  { d: [0,-1, 0], corners: [[0,0,1],[0,0,0],[1,0,0],[1,0,1]], uvs: [[0,0],[0,1],[1,1],[1,0]] }, // -Y
  { d: [1, 0, 0], corners: [[1,0,1],[1,0,0],[1,1,0],[1,1,1]], uvs: [[0,1],[1,1],[1,0],[0,0]] }, // +X
  { d:[-1, 0, 0], corners: [[0,0,0],[0,0,1],[0,1,1],[0,1,0]], uvs: [[0,1],[1,1],[1,0],[0,0]] }, // -X
  { d: [0, 0, 1], corners: [[0,0,1],[1,0,1],[1,1,1],[0,1,1]], uvs: [[0,1],[1,1],[1,0],[0,0]] }, // +Z
  { d: [0, 0,-1], corners: [[1,0,0],[0,0,0],[0,1,0],[1,1,0]], uvs: [[0,1],[1,1],[1,0],[0,0]] }, // -Z
];

function isOcc(x, y, z) {
  const b = getB(x, y, z);
  return b !== 0 && b !== 12;
}
function vertAO(x, y, z, d, c) {
  // Sample 3 neighbor blocks on the plane of the face adjacent to corner c
  const nx = x + d[0], ny = y + d[1], nz = z + d[2];
  let s1 = 0, s2 = 0, cr = 0;
  if (d[1] !== 0) {
    const ox = c[0] ? 1 : -1, oz = c[2] ? 1 : -1;
    s1 = isOcc(nx + ox, ny, nz) ? 1 : 0;
    s2 = isOcc(nx, ny, nz + oz) ? 1 : 0;
    cr = isOcc(nx + ox, ny, nz + oz) ? 1 : 0;
  } else if (d[0] !== 0) {
    const oy = c[1] ? 1 : -1, oz = c[2] ? 1 : -1;
    s1 = isOcc(nx, ny + oy, nz) ? 1 : 0;
    s2 = isOcc(nx, ny, nz + oz) ? 1 : 0;
    cr = isOcc(nx, ny + oy, nz + oz) ? 1 : 0;
  } else {
    const ox = c[0] ? 1 : -1, oy = c[1] ? 1 : -1;
    s1 = isOcc(nx + ox, ny, nz) ? 1 : 0;
    s2 = isOcc(nx, ny + oy, nz) ? 1 : 0;
    cr = isOcc(nx + ox, ny + oy, nz) ? 1 : 0;
  }
  const occ = (s1 && s2) ? 3 : (s1 + s2 + cr);
  return [1.0, 0.80, 0.62, 0.44][occ];
}

for (let y = 1; y < SY - 1; y++) {
  for (let z = 1; z < SZ - 1; z++) {
    for (let x = -OX + 1; x < SX - OX - 1; x++) {
      const b = getB(x, y, z);
      if (b === 0) continue;
      const em = (b === 9 || b === 10) ? 1.0 : 0.0;
      for (let f = 0; f < 6; f++) {
        const fc = FACES[f];
        const nb = getB(x + fc.d[0], y + fc.d[1], z + fc.d[2]);
        if (nb !== 0 && !(b !== 12 && nb === 12)) continue;
        // Use snow_side texture on vertical faces of snow blocks
        const tile = (b === 1 && fc.d[1] === 0 && getB(x, y - 1, z) !== 1) ? 2 : b;
        const aos = fc.corners.map(c => vertAO(x, y, z, fc.d, c));
        const order = (aos[0] + aos[2] > aos[1] + aos[3]) ? [0, 1, 2, 0, 2, 3] : [1, 2, 3, 1, 3, 0];
        for (const k of order) {
          const c = fc.corners[k];
          verts.push(
            x + c[0], y + c[1], z + c[2],
            fc.d[0], fc.d[1], fc.d[2],
            fc.uvs[k][0], fc.uvs[k][1],
            tile, aos[k], em
          );
        }
      }
    }
  }
}
const vertexArray = new Float32Array(verts);
const vertCount = vertexArray.length / 11;

// Matrix math helpers
function mat4Persp(fov, aspect, near, far) {
  const f = 1 / Math.tan(fov / 2), nf = 1 / (near - far);
  return new Float32Array([f/aspect,0,0,0, 0,f,0,0, 0,0,(far+near)*nf,-1, 0,0,2*far*near*nf,0]);
}
function mat4Ortho(l, r, b, t, n, f) {
  return new Float32Array([
    2/(r-l),0,0,0, 0,2/(t-b),0,0, 0,0,-2/(f-n),0,
    -(r+l)/(r-l), -(t+b)/(t-b), -(f+n)/(f-n), 1
  ]);
}
function sub(a, b) { return [a[0]-b[0], a[1]-b[1], a[2]-b[2]]; }
function cross(a, b) { return [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]]; }
function norm(a) { const l = Math.hypot(a[0],a[1],a[2]) || 1; return [a[0]/l, a[1]/l, a[2]/l]; }
function dot(a, b) { return a[0]*b[0]+a[1]*b[1]+a[2]*b[2]; }
function mat4LookAt(eye, target, up) {
  const z = norm(sub(eye, target));
  const x = norm(cross(up, z));
  const y = cross(z, x);
  return new Float32Array([
    x[0],y[0],z[0],0, x[1],y[1],z[1],0, x[2],y[2],z[2],0,
    -dot(x,eye), -dot(y,eye), -dot(z,eye), 1
  ]);
}
function mat4Mul(a, b) {
  const o = new Float32Array(16);
  for (let c = 0; c < 4; c++)
    for (let r = 0; r < 4; r++)
      o[c*4+r] = a[r]*b[c*4] + a[4+r]*b[c*4+1] + a[8+r]*b[c*4+2] + a[12+r]*b[c*4+3];
  return o;
}

function makeProg(vs, fs) {
  const comp = (t, s) => {
    const sh = gl.createShader(t);
    gl.shaderSource(sh, s);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(sh));
    return sh;
  };
  const p = gl.createProgram();
  gl.attachShader(p, comp(gl.VERTEX_SHADER, vs));
  gl.attachShader(p, comp(gl.FRAGMENT_SHADER, fs));
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p));
  return p;
}

// Upload atlas texture
const atlasTex = gl.createTexture();
gl.bindTexture(gl.TEXTURE_2D, atlasTex);
gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, ATLAS_TILES * TILE_PX, TILE_PX, 0, gl.RGBA, gl.UNSIGNED_BYTE, atlasData);
gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

// Upload voxel VBO/VAO
const vao = gl.createVertexArray();
gl.bindVertexArray(vao);
const vbo = gl.createBuffer();
gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
gl.bufferData(gl.ARRAY_BUFFER, vertexArray, gl.STATIC_DRAW);
const stride = 11 * 4;
[ [0,3,0], [1,3,12], [2,2,24], [3,1,32], [4,1,36], [5,1,40] ].forEach(([loc, sz, off]) => {
  gl.enableVertexAttribArray(loc);
  gl.vertexAttribPointer(loc, sz, gl.FLOAT, false, stride, off);
});

// Shaders:
// 1. Shadow depth pass
const shProg = makeProg(\`#version 300 es
layout(location=0) in vec3 aPos;
uniform mat4 uLightVP;
void main() { gl_Position = uLightVP * vec4(aPos, 1.0); }
\`, \`#version 300 es
precision highp float;
void main() {}
\`);

// 2. Sky background pass
const skyProg = makeProg(\`#version 300 es
out vec2 vNdc;
void main() {
  vec2 p = vec2((gl_VertexID & 1) * 4 - 1, (gl_VertexID >> 1) * 4 - 1);
  vNdc = p;
  gl_Position = vec4(p, 0.9999, 1.0);
}
\`, \`#version 300 es
precision highp float;
in vec2 vNdc;
out vec4 fragColor;
uniform vec3 uCamFw, uCamRt, uCamUp;
uniform float uTanHalfFov, uAspect;
uniform int uScene;
uniform float uFlipY;

float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}
float vn(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash12(i), hash12(i+vec2(1,0)), f.x), mix(hash12(i+vec2(0,1)), hash12(i+vec2(1,1)), f.x), f.y);
}
void main() {
  vec3 rd = normalize(uCamFw + uCamRt * (vNdc.x * uAspect * uTanHalfFov) + uCamUp * (vNdc.y * uTanHalfFov));
  if (uFlipY < 0.0) rd.y = abs(rd.y);
  float y = clamp(rd.y, 0.0, 1.0);
  vec3 col;
  if (uScene == 1) {
    // Alpine Dawn: crisp morning azure sky + warm sunlit apricot horizon
    vec3 zen = vec3(0.09, 0.24, 0.45);
    vec3 mid = vec3(0.28, 0.49, 0.68);
    vec3 hor = vec3(0.88, 0.72, 0.54);
    col = mix(hor, mid, smoothstep(0.0, 0.22, y));
    col = mix(col, zen, smoothstep(0.18, 0.75, y));
    vec3 sun = normalize(vec3(-0.22, 0.16, 0.96));
    float sd = max(dot(rd, sun), 0.0);
    col += vec3(1.0, 0.80, 0.50) * pow(sd, 12.0) * 0.55;
    col += vec3(1.0, 0.95, 0.84) * smoothstep(0.9975, 0.9993, sd) * 1.4;
    if (rd.y > 0.03) {
      vec2 cp = floor(rd.xz / (rd.y + 0.14) * 3.0);
      float cl = smoothstep(0.56, 0.78, vn(cp * 0.45 + 3.1));
      col = mix(col, vec3(0.98, 0.92, 0.86), cl * 0.34 * smoothstep(0.03, 0.20, rd.y));
    }
  } else if (uScene == 2) {
    // Lantern Taiga: deep conifer twilight
    vec3 zen = vec3(0.015, 0.035, 0.068);
    vec3 mid = vec3(0.038, 0.075, 0.125);
    vec3 hor = vec3(0.095, 0.155, 0.215);
    col = mix(hor, mid, smoothstep(0.0, 0.24, y));
    col = mix(col, zen, smoothstep(0.20, 0.78, y));
    if (rd.y > 0.06) {
      vec2 sp = floor(rd.xz / (rd.y + 0.32) * 180.0);
      col += vec3(0.76, 0.88, 1.0) * step(0.9935, hash12(sp)) * smoothstep(0.08, 0.45, rd.y) * 0.65;
    }
  } else {
    // Flagship Glacial Fjord Blue-Hour Twilight - deep, serene, non-glare slate-navy sky (ZERO violet/purple)
    vec3 zen = vec3(0.012, 0.030, 0.068);
    vec3 mid = vec3(0.036, 0.085, 0.158);
    vec3 hor = vec3(0.115, 0.225, 0.335);
    col = mix(hor, mid, smoothstep(0.0, 0.24, y));
    col = mix(col, zen, smoothstep(0.20, 0.76, y));
    vec3 moon = normalize(vec3(-0.18, 0.24, 0.95));
    float md = max(dot(rd, moon), 0.0);
    col += vec3(0.26, 0.48, 0.68) * pow(md, 14.0) * 0.32;
    col += vec3(0.88, 0.95, 1.0) * smoothstep(0.9982, 0.9994, md) * 1.1;
    if (rd.y > 0.07) {
      vec2 sp = floor(rd.xz / (rd.y + 0.34) * 195.0);
      col += vec3(0.76, 0.89, 1.0) * step(0.9932, hash12(sp)) * smoothstep(0.08, 0.46, rd.y) * 0.70;
    }
    if (rd.y > 0.04) {
      vec2 cp = floor(rd.xz / (rd.y + 0.13) * 3.4);
      float cl = smoothstep(0.58, 0.80, vn(cp * 0.42 + vec2(4.1, 2.7)));
      col = mix(col, vec3(0.11, 0.20, 0.30), cl * 0.28 * smoothstep(0.04, 0.22, rd.y));
    }
  }
  fragColor = vec4(col, 1.0);
}
\`);

// 3. Voxel world pass
const voxProg = makeProg(\`#version 300 es
layout(location=0) in vec3 aPos;
layout(location=1) in vec3 aNorm;
layout(location=2) in vec2 aUv;
layout(location=3) in float aTile;
layout(location=4) in float aAo;
layout(location=5) in float aEm;

uniform mat4 uVP, uLightVP;
out vec3 vPos, vNorm;
out vec2 vUv;
out float vTile, vAo, vEm;
out vec4 vLightPos;

void main() {
  vPos = aPos;
  vNorm = aNorm;
  vUv = aUv;
  vTile = aTile;
  vAo = aAo;
  vEm = aEm;
  vLightPos = uLightVP * vec4(aPos, 1.0);
  gl_Position = uVP * vec4(aPos, 1.0);
}
\`, \`#version 300 es
precision highp float;
in vec3 vPos, vNorm;
in vec2 vUv;
in float vTile, vAo, vEm;
in vec4 vLightPos;
out vec4 fragColor;

uniform sampler2D uAtlas;
uniform sampler2D uShadow;
uniform vec3 uCamPos, uLightDir, uLightCol, uAmbCol, uFogCol;
uniform vec4 uLights[6];
uniform int uLightCount;
uniform float uClipY; // >0 clips below water plane for reflection

void main() {
  if (uClipY > 0.0 && vPos.y < uClipY) discard;

  vec2 uv = vec2((vTile + clamp(vUv.x, 0.002, 0.998)) / 16.0, clamp(vUv.y, 0.002, 0.998));
  vec3 alb = pow(texture(uAtlas, uv).rgb, vec3(2.2));

  if (vEm > 0.5) {
    // Emissive lantern/window - keep frame dark, core glowing amber
    float lum = dot(alb, vec3(0.3, 0.6, 0.1));
    vec3 col = lum > 0.18 ? alb * 2.2 : alb * 0.45;
    float d = length(vPos - uCamPos);
    float fogT = 1.0 - exp(-pow(d / 138.0, 1.65));
    fragColor = vec4(mix(col, uFogCol, clamp(fogT, 0.0, 0.88)), 1.0);
    return;
  }

  // 3x3 PCF shadow map lookup
  vec3 proj = vLightPos.xyz / vLightPos.w * 0.5 + 0.5;
  float sh = 1.0;
  if (proj.x > 0.01 && proj.x < 0.99 && proj.y > 0.01 && proj.y < 0.99 && proj.z < 1.0) {
    float bias = max(0.0022 * (1.0 - dot(vNorm, uLightDir)), 0.0008);
    float acc = 0.0;
    vec2 ts = vec2(1.0 / 2048.0);
    for (int ox = -1; ox <= 1; ox++) {
      for (int oy = -1; oy <= 1; oy++) {
        float d = texture(uShadow, proj.xy + vec2(ox, oy) * ts).r;
        acc += (proj.z - bias > d) ? 0.18 : 1.0;
      }
    }
    sh = acc / 9.0;
  }

  float ndl = max(dot(vNorm, uLightDir), 0.0);
  float hemi = 0.62 + 0.38 * vNorm.y;
  vec3 col = alb * (uAmbCol * hemi * vAo + uLightCol * ndl * sh * vAo * 1.05);

  // Warm cabin & lantern point lights
  vec3 warm = vec3(1.0, 0.64, 0.25);
  for (int i = 0; i < 6; i++) {
    if (i >= uLightCount) break;
    vec3 toL = uLights[i].xyz - vPos;
    float d2 = dot(toL, toL);
    if (d2 < 340.0) {
      float d = sqrt(d2);
      float att = 1.0 / (1.0 + 0.07 * d + 0.026 * d2);
      float nl = max(dot(vNorm, toL / d), 0.18);
      col += alb * warm * att * nl * uLights[i].w * 2.4;
    }
  }

  // Atmospheric valley mist + height haze
  float dist = length(vPos - uCamPos);
  float fogT = 1.0 - exp(-pow(dist / 162.0, 1.7));
  float lowMist = exp(-max(0.0, vPos.y - 8.5) * 0.12) * smoothstep(26.0, 118.0, dist) * 0.22;
  col = mix(col, uFogCol, clamp(fogT + lowMist, 0.0, 0.88));
  fragColor = vec4(col, 1.0);
}
\`);

// 4. Reflective water pass
const waterProg = makeProg(\`#version 300 es
layout(location=0) in vec3 aPos;
uniform mat4 uVP;
out vec3 vPos;
out vec4 vClip;
void main() {
  vPos = aPos;
  vClip = uVP * vec4(aPos, 1.0);
  gl_Position = vClip;
}
\`, \`#version 300 es
precision highp float;
in vec3 vPos;
in vec4 vClip;
out vec4 fragColor;

uniform sampler2D uRefl;
uniform vec3 uCamPos, uFogCol, uDeepCol;
uniform vec4 uLights[6];
uniform int uLightCount;

float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}
float vn(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash12(i), hash12(i+vec2(1,0)), f.x), mix(hash12(i+vec2(0,1)), hash12(i+vec2(1,1)), f.x), f.y);
}

void main() {
  vec2 ndc = vClip.xy / vClip.w * 0.5 + 0.5;
  float w1 = vn(vPos.xz * 0.85) - 0.5;
  float w2 = vn(vPos.xz * 2.1 + 7.3) - 0.5;
  vec2 distort = vec2(w1 * 0.012 + w2 * 0.006, w2 * 0.016);
  vec2 rUv = clamp(vec2(ndc.x, 1.0 - ndc.y) + distort, 0.004, 0.996);
  vec3 refl = texture(uRefl, rUv).rgb;

  vec3 viewDir = normalize(uCamPos - vPos);
  vec3 wn = normalize(vec3(w1 * 0.09, 1.0, w2 * 0.09));
  float fresnel = pow(1.0 - max(dot(viewDir, wn), 0.0), 3.2);
  vec3 col = mix(uDeepCol, refl, clamp(0.28 + fresnel * 0.68, 0.0, 0.95));

  // Subtle warm lantern reflection glow on water ripples (clean specular streaks, zero blotches)
  for (int i = 0; i < 6; i++) {
    if (i >= uLightCount) break;
    vec2 dd = vPos.xz - uLights[i].xz;
    float dL = length(dd);
    float streak = exp(-abs(dd.x) * 0.35) * exp(-dL * 0.14);
    col += vec3(1.0, 0.62, 0.22) * streak * (0.35 + 0.65 * abs(w2 * 2.0)) * uLights[i].w * 0.38;
  }

  float dist = length(vPos - uCamPos);
  float fogT = 1.0 - exp(-pow(dist / 162.0, 1.7));
  col = mix(col, uFogCol, clamp(fogT, 0.0, 0.88));
  fragColor = vec4(col, 1.0);
}
\`);

// 5. Post-process ACES tone mapping + subtle falling snow + vignette
const postProg = makeProg(\`#version 300 es
out vec2 vUv;
void main() {
  vec2 p = vec2((gl_VertexID & 1) * 4 - 1, (gl_VertexID >> 1) * 4 - 1);
  vUv = p * 0.5 + 0.5;
  gl_Position = vec4(p, 0.0, 1.0);
}
\`, \`#version 300 es
precision highp float;
in vec2 vUv;
out vec4 fragColor;
uniform sampler2D uSceneTex;
uniform int uScene;

float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}
void main() {
  vec3 col = texture(uSceneTex, vUv).rgb;
  // Soft subtle winter snowflakes (non-distracting)
  if (uScene != 1) {
    vec2 sp = floor(gl_FragCoord.xy * 0.26);
    float fl = step(0.9987, hash12(sp + 42.1));
    col += vec3(0.75, 0.88, 1.0) * fl * 0.26;
  }
  col *= (uScene == 1) ? 0.94 : 1.08;
  col = (col * (2.51 * col + 0.03)) / (col * (2.43 * col + 0.59) + 0.14);
  col = pow(clamp(col, 0.0, 1.0), vec3(1.0 / 2.2));
  vec2 vp = vUv - 0.5;
  col *= 1.0 - dot(vp, vp) * 0.28;
  fragColor = vec4(col, 1.0);
}
\`);

// Water quad VAO
const waterVao = gl.createVertexArray();
gl.bindVertexArray(waterVao);
const waterVbo = gl.createBuffer();
gl.bindBuffer(gl.ARRAY_BUFFER, waterVbo);
const wy = WATER_Y + 0.35;
gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([
  -OX, wy, 0,  SX-OX, wy, 0,  SX-OX, wy, SZ,
  -OX, wy, 0,  SX-OX, wy, SZ, -OX, wy, SZ
]), gl.STATIC_DRAW);
gl.enableVertexAttribArray(0);
gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);

// Create FBO helper
function makeColorFBO(w, h, useFloat = false) {
  const fbo = gl.createFramebuffer();
  gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
  const tex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.texImage2D(gl.TEXTURE_2D, 0, useFloat ? gl.RGBA16F : gl.RGBA8, w, h, 0, gl.RGBA, useFloat ? gl.HALF_FLOAT : gl.UNSIGNED_BYTE, null);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
  const rb = gl.createRenderbuffer();
  gl.bindRenderbuffer(gl.RENDERBUFFER, rb);
  gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT24, w, h);
  gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, rb);
  return { fbo, tex };
}

// Shadow FBO (2048x2048 depth texture)
const SH_SIZE = 2048;
const shFbo = gl.createFramebuffer();
gl.bindFramebuffer(gl.FRAMEBUFFER, shFbo);
const shTex = gl.createTexture();
gl.bindTexture(gl.TEXTURE_2D, shTex);
gl.texImage2D(gl.TEXTURE_2D, 0, gl.DEPTH_COMPONENT24, SH_SIZE, SH_SIZE, 0, gl.DEPTH_COMPONENT, gl.UNSIGNED_INT, null);
gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, shTex, 0);
gl.drawBuffers([gl.NONE]);

const hasHalfFloat = !!gl.getExtension('EXT_color_buffer_float');
const reflFbo = makeColorFBO(960, 540, hasHalfFloat);
const sceneFbo = makeColorFBO(W, H, hasHalfFloat);

// Scene camera & lighting parameters
// Remember: +X is to the LEFT in standard right-handed lookAt(+Z), so placing cabin at -16 puts it on the RIGHT!
const camPos = SCENE === 1 ? [6.0, WATER_Y + 13.5, 4.0]
             : SCENE === 2 ? [4.0, WATER_Y + 10.5, 5.5]
             : [9.0, WATER_Y + 14.0, 4.0];
const camTarget = SCENE === 1 ? [-2.0, WATER_Y + 9.0, 62.0]
                : SCENE === 2 ? [2.0, WATER_Y + 6.5, 46.0]
                : [-1.0, WATER_Y + 8.5, 62.0];
const lightDir = SCENE === 1 ? norm([-0.38, 0.32, 0.87]) : norm([-0.34, 0.46, 0.82]);
const lightCol = SCENE === 1 ? [1.28, 0.96, 0.72] : SCENE === 2 ? [0.34, 0.50, 0.68] : [0.42, 0.62, 0.84];
const ambCol   = SCENE === 1 ? [0.28, 0.42, 0.58] : SCENE === 2 ? [0.065, 0.115, 0.18] : [0.085, 0.155, 0.25];
const fogCol   = SCENE === 1 ? [0.68, 0.66, 0.64] : SCENE === 2 ? [0.055, 0.10, 0.15] : [0.075, 0.15, 0.24];
const deepCol  = SCENE === 1 ? [0.04, 0.16, 0.28] : [0.014, 0.045, 0.092];

const lightVP = mat4Mul(
  mat4Ortho(-95, 95, -75, 75, 1, 260),
  mat4LookAt([lightDir[0]*120, 20 + lightDir[1]*120, 62 + lightDir[2]*120], [0, 14, 62], [0, 1, 0])
);

const fov = 52 * Math.PI / 180;
const proj = mat4Persp(fov, W / H, 0.5, 300);
const view = mat4LookAt(camPos, camTarget, [0, 1, 0]);
const vp = mat4Mul(proj, view);

// Mirrored camera for water reflection
const mirPos = [camPos[0], 2 * wy - camPos[1], camPos[2]];
const mirTgt = [camTarget[0], 2 * wy - camTarget[1], camTarget[2]];
const mirView = mat4LookAt(mirPos, mirTgt, [0, 1, 0]);
const mirVP = mat4Mul(proj, mirView);

const flatLights = new Float32Array(24);
lights.slice(0, 6).forEach((l, i) => {
  flatLights[i*4] = l[0]; flatLights[i*4+1] = l[1]; flatLights[i*4+2] = l[2];
  flatLights[i*4+3] = SCENE === 1 ? l[3] * 0.25 : l[3];
});

function drawSky(pos, tgt, flipY) {
  gl.disable(gl.DEPTH_TEST);
  gl.useProgram(skyProg);
  const fw = norm(sub(tgt, pos));
  const rt = norm(cross(fw, [0, 1, 0]));
  const up = cross(rt, fw);
  gl.uniform3fv(gl.getUniformLocation(skyProg, 'uCamFw'), fw);
  gl.uniform3fv(gl.getUniformLocation(skyProg, 'uCamRt'), rt);
  gl.uniform3fv(gl.getUniformLocation(skyProg, 'uCamUp'), up);
  gl.uniform1f(gl.getUniformLocation(skyProg, 'uTanHalfFov'), Math.tan(fov / 2));
  gl.uniform1f(gl.getUniformLocation(skyProg, 'uAspect'), W / H);
  gl.uniform1i(gl.getUniformLocation(skyProg, 'uScene'), SCENE);
  gl.uniform1f(gl.getUniformLocation(skyProg, 'uFlipY'), flipY);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  gl.enable(gl.DEPTH_TEST);
}

function drawVoxels(curVP, curPos, clipY) {
  gl.useProgram(voxProg);
  gl.bindVertexArray(vao);
  gl.activeTexture(gl.TEXTURE0);
  gl.bindTexture(gl.TEXTURE_2D, atlasTex);
  gl.uniform1i(gl.getUniformLocation(voxProg, 'uAtlas'), 0);
  gl.activeTexture(gl.TEXTURE1);
  gl.bindTexture(gl.TEXTURE_2D, shTex);
  gl.uniform1i(gl.getUniformLocation(voxProg, 'uShadow'), 1);
  gl.uniformMatrix4fv(gl.getUniformLocation(voxProg, 'uVP'), false, curVP);
  gl.uniformMatrix4fv(gl.getUniformLocation(voxProg, 'uLightVP'), false, lightVP);
  gl.uniform3fv(gl.getUniformLocation(voxProg, 'uCamPos'), curPos);
  gl.uniform3fv(gl.getUniformLocation(voxProg, 'uLightDir'), lightDir);
  gl.uniform3fv(gl.getUniformLocation(voxProg, 'uLightCol'), lightCol);
  gl.uniform3fv(gl.getUniformLocation(voxProg, 'uAmbCol'), ambCol);
  gl.uniform3fv(gl.getUniformLocation(voxProg, 'uFogCol'), fogCol);
  gl.uniform4fv(gl.getUniformLocation(voxProg, 'uLights'), flatLights);
  gl.uniform1i(gl.getUniformLocation(voxProg, 'uLightCount'), Math.min(lights.length, 6));
  gl.uniform1f(gl.getUniformLocation(voxProg, 'uClipY'), clipY);
  gl.drawArrays(gl.TRIANGLES, 0, vertCount);
}

gl.enable(gl.DEPTH_TEST);
gl.enable(gl.CULL_FACE);

// Pass 1: Shadow map
gl.bindFramebuffer(gl.FRAMEBUFFER, shFbo);
gl.viewport(0, 0, SH_SIZE, SH_SIZE);
gl.clear(gl.DEPTH_BUFFER_BIT);
gl.cullFace(gl.FRONT);
gl.useProgram(shProg);
gl.bindVertexArray(vao);
gl.uniformMatrix4fv(gl.getUniformLocation(shProg, 'uLightVP'), false, lightVP);
gl.drawArrays(gl.TRIANGLES, 0, vertCount);
gl.cullFace(gl.BACK);

// Pass 2: Planar reflection into reflFbo
gl.bindFramebuffer(gl.FRAMEBUFFER, reflFbo.fbo);
gl.viewport(0, 0, 960, 540);
gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
drawSky(mirPos, mirTgt, -1.0);
drawVoxels(mirVP, mirPos, wy - 0.1);

// Pass 3: Full-res scene into sceneFbo
gl.bindFramebuffer(gl.FRAMEBUFFER, sceneFbo.fbo);
gl.viewport(0, 0, W, H);
gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
drawSky(camPos, camTarget, 1.0);
drawVoxels(vp, camPos, -1.0);

// Pass 4: Water plane
gl.disable(gl.CULL_FACE);
gl.useProgram(waterProg);
gl.bindVertexArray(waterVao);
gl.activeTexture(gl.TEXTURE0);
gl.bindTexture(gl.TEXTURE_2D, reflFbo.tex);
gl.uniform1i(gl.getUniformLocation(waterProg, 'uRefl'), 0);
gl.uniformMatrix4fv(gl.getUniformLocation(waterProg, 'uVP'), false, vp);
gl.uniform3fv(gl.getUniformLocation(waterProg, 'uCamPos'), camPos);
gl.uniform3fv(gl.getUniformLocation(waterProg, 'uFogCol'), fogCol);
gl.uniform3fv(gl.getUniformLocation(waterProg, 'uDeepCol'), deepCol);
gl.uniform4fv(gl.getUniformLocation(waterProg, 'uLights'), flatLights);
gl.uniform1i(gl.getUniformLocation(waterProg, 'uLightCount'), Math.min(lights.length, 6));
gl.drawArrays(gl.TRIANGLES, 0, 6);

// Pass 5: ACES Tone Mapping to screen
gl.bindFramebuffer(gl.FRAMEBUFFER, null);
gl.viewport(0, 0, W, H);
gl.disable(gl.DEPTH_TEST);
gl.useProgram(postProg);
gl.activeTexture(gl.TEXTURE0);
gl.bindTexture(gl.TEXTURE_2D, sceneFbo.tex);
gl.uniform1i(gl.getUniformLocation(postProg, 'uSceneTex'), 0);
gl.uniform1i(gl.getUniformLocation(postProg, 'uScene'), SCENE);
gl.drawArrays(gl.TRIANGLES, 0, 3);
gl.finish();
document.title = 'DONE:' + SCENE_NAME + ':' + vertCount;
} catch (e) { document.title = "ERR:" + (e?.message || e); }
</script>
</body></html>`;

const server = http.createServer((req, res) => {
  res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Connection': 'close' });
  res.end(HTML);
});

await new Promise((r) => server.listen(0, '127.0.0.1', r));
const port = server.address().port;

// Use Chrome CDP directly - instant, reports any console error, never hangs on keep-alive

const userDir = fs.mkdtempSync(path.join(os.tmpdir(), 'snowy-gl-'));
const chrome = spawn('google-chrome', [
  '--headless=new',
  '--no-sandbox',
  '--disable-gpu-sandbox',
  '--use-gl=angle',
  '--use-angle=swiftshader',
  '--enable-webgl',
  '--ignore-gpu-blocklist',
  `--window-size=${W},${H}`,
  '--remote-debugging-port=9233',
  `--user-data-dir=${userDir}`,
  'about:blank',
], { stdio: 'ignore' });

async function waitCdp() {
  for (let i = 0; i < 60; i++) {
    try {
      const r = await fetch('http://127.0.0.1:9233/json/list');
      const list = await r.json();
      const page = list.find((t) => t.type === 'page');
      if (page?.webSocketDebuggerUrl) return page.webSocketDebuggerUrl;
    } catch {}
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error('Chrome CDP failed to start');
}

const wsUrl = await waitCdp();
const ws = new WebSocket(wsUrl);
await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
let mid = 0;
const pending = new Map();
ws.onmessage = (ev) => {
  const m = JSON.parse(ev.data);
  if (m.id && pending.has(m.id)) {
    const { res, rej } = pending.get(m.id);
    pending.delete(m.id);
    if (m.error) rej(new Error(m.error.message));
    else res(m.result);
  }
};
const send = (method, params = {}) => new Promise((res, rej) => {
  const id = ++mid;
  pending.set(id, { res, rej });
  ws.send(JSON.stringify({ id, method, params }));
});

await send('Page.enable');
await send('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 1, mobile: false });

const targets = [
  { scene: 'fjord', jpgs: ['public/mc-bg.jpg', 'website/public/images/mc-backdrop.jpg'] },
  { scene: 'dawn', jpgs: ['public/wallpapers/alpine-dawn.jpg'] },
  { scene: 'taiga', jpgs: ['public/wallpapers/lantern-taiga.jpg'] },
];

for (const t of targets) {
  console.log(`Rendering ${t.scene} (${W}x${H})...`);
  await send('Page.navigate', { url: `http://127.0.0.1:${port}/?scene=${t.scene}` });
  let title = '';
  for (let i = 0; i < 120; i++) {
    const ev = await send('Runtime.evaluate', { expression: 'document.title', returnByValue: true });
    title = ev?.result?.value || '';
    if (title.startsWith('DONE:') || title.startsWith('ERR:')) break;
    await new Promise((r) => setTimeout(r, 150));
  }
  console.log('  status:', title);
  if (!title.startsWith('DONE:')) throw new Error('Render failed: ' + title);

  const shot = await send('Page.captureScreenshot', { format: 'jpeg', quality: 92 });
  const buf = Buffer.from(shot.data, 'base64');
  for (const rel of t.jpgs) {
    const out = path.join(ROOT, rel);
    fs.mkdirSync(path.dirname(out), { recursive: true });
    fs.writeFileSync(out, buf);
    console.log(`  wrote ${rel} (${(buf.length / 1024).toFixed(1)} KB)`);
  }
}

ws.close();
chrome.kill();
server.close();
fs.rmSync(userDir, { recursive: true, force: true });
console.log('All Minecraft backdrops rendered.');
