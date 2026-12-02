/**
 * 3D voxel Minecraft skin & cape renderer.
 * Uses WebGL1 with hardware depth buffer (zero Z-fighting, zero diagonal seams,
 * crisp NEAREST texels, alpha-cutout overlays) and falls back cleanly to an
 * anti-seam Canvas2D renderer if WebGL is unavailable.
 */

export type SkinModel = 'classic' | 'slim';

interface Vec3 {
  x: number;
  y: number;
  z: number;
}

interface BoxUV {
  u: number;
  v: number;
  w: number;
  h: number;
  d: number;
}

interface FaceDef {
  pts: [Vec3, Vec3, Vec3, Vec3];
  uv: [number, number, number, number]; // [sx, sy, sw, sh] in texels
  shade: number;
  overlay?: boolean;
}

interface PartMesh {
  faces: FaceDef[];
  pivot: Vec3;
  rotX: number;
  rotY: number;
  rotZ: number;
  isCape?: boolean;
}

function makeBoxFaces(
  cx: number,
  cy: number,
  cz: number,
  bw: number,
  bh: number,
  bd: number,
  uv: BoxUV,
  inflate = 0,
): FaceDef[] {
  const hw = bw / 2 + inflate;
  const hh = bh / 2 + inflate;
  const hd = bd / 2 + inflate;
  const x0 = cx - hw, x1 = cx + hw;
  const y0 = cy - hh, y1 = cy + hh;
  const z0 = cz - hd, z1 = cz + hd;
  const { u, v, w, h, d } = uv;
  const overlay = inflate > 0;

  // Minecraft UV layout (CW in WebGL NDC after Y flip):
  // Front (+Z): [u+d, v+d, w, h]
  // Back (-Z):  [u+d+w+d, v+d, w, h]
  // Right (-X): [u, v+d, d, h]
  // Left (+X):  [u+d+w, v+d, d, h]
  // Top (-Y):   [u+d, v, w, d]
  // Bottom (+Y):[u+d+w, v, w, d]
  return [
    {
      pts: [
        { x: x0, y: y0, z: z1 },
        { x: x1, y: y0, z: z1 },
        { x: x1, y: y1, z: z1 },
        { x: x0, y: y1, z: z1 },
      ],
      uv: [u + d, v + d, w, h],
      shade: 1.0,
      overlay,
    },
    {
      pts: [
        { x: x1, y: y0, z: z0 },
        { x: x0, y: y0, z: z0 },
        { x: x0, y: y1, z: z0 },
        { x: x1, y: y1, z: z0 },
      ],
      uv: [u + d + w + d, v + d, w, h],
      shade: 0.88,
      overlay,
    },
    {
      pts: [
        { x: x0, y: y0, z: z0 },
        { x: x0, y: y0, z: z1 },
        { x: x0, y: y1, z: z1 },
        { x: x0, y: y1, z: z0 },
      ],
      uv: [u, v + d, d, h],
      shade: 0.92,
      overlay,
    },
    {
      pts: [
        { x: x1, y: y0, z: z1 },
        { x: x1, y: y0, z: z0 },
        { x: x1, y: y1, z: z0 },
        { x: x1, y: y1, z: z1 },
      ],
      uv: [u + d + w, v + d, d, h],
      shade: 0.92,
      overlay,
    },
    {
      pts: [
        { x: x0, y: y0, z: z0 },
        { x: x1, y: y0, z: z0 },
        { x: x1, y: y0, z: z1 },
        { x: x0, y: y0, z: z1 },
      ],
      uv: [u + d, v, w, d],
      shade: 1.05,
      overlay,
    },
    {
      pts: [
        { x: x0, y: y1, z: z1 },
        { x: x1, y: y1, z: z1 },
        { x: x1, y: y1, z: z0 },
        { x: x0, y: y1, z: z0 },
      ],
      uv: [u + d + w, v, w, d],
      shade: 0.78,
      overlay,
    },
  ];
}

function makeCapeFaces(subdivide = false): FaceDef[] {
  const hw = 5;
  const hTotal = 16;
  const hd = 0.5;
  const x0 = -hw, x1 = hw;
  const z0 = -hd, z1 = hd;
  const strips = subdivide ? 4 : 1;
  const faces: FaceDef[] = [];

  for (let i = 0; i < strips; i++) {
    const y0 = (i * hTotal) / strips;
    const y1 = ((i + 1) * hTotal) / strips;
    const v0 = 1 + (i * 16) / strips;
    const vh = 16 / strips;
    // Outer cape face (facing -Z, visible from behind player) uses front UV [1,1,10,16]
    faces.push(
      {
        pts: [
          { x: x1, y: y0, z: z0 },
          { x: x0, y: y0, z: z0 },
          { x: x0, y: y1, z: z0 },
          { x: x1, y: y1, z: z0 },
        ],
        uv: [1, v0, 10, vh],
        shade: 1.0,
      },
      {
        pts: [
          { x: x0, y: y0, z: z1 },
          { x: x1, y: y0, z: z1 },
          { x: x1, y: y1, z: z1 },
          { x: x0, y: y1, z: z1 },
        ],
        uv: [12, v0, 10, vh],
        shade: 0.85,
      },
      {
        pts: [
          { x: x0, y: y0, z: z0 },
          { x: x0, y: y0, z: z1 },
          { x: x0, y: y1, z: z1 },
          { x: x0, y: y1, z: z0 },
        ],
        uv: [0, v0, 1, vh],
        shade: 0.9,
      },
      {
        pts: [
          { x: x1, y: y0, z: z1 },
          { x: x1, y: y0, z: z0 },
          { x: x1, y: y1, z: z0 },
          { x: x1, y: y1, z: z1 },
        ],
        uv: [11, v0, 1, vh],
        shade: 0.9,
      },
    );
  }
  faces.push(
    {
      pts: [
        { x: x0, y: 0, z: z0 },
        { x: x1, y: 0, z: z0 },
        { x: x1, y: 0, z: z1 },
        { x: x0, y: 0, z: z1 },
      ],
      uv: [1, 0, 10, 1],
      shade: 1.02,
    },
    {
      pts: [
        { x: x0, y: hTotal, z: z1 },
        { x: x1, y: hTotal, z: z1 },
        { x: x1, y: hTotal, z: z0 },
        { x: x0, y: hTotal, z: z0 },
      ],
      uv: [11, 0, 10, 1],
      shade: 0.78,
    },
  );
  return faces;
}

function rotatePoint(p: Vec3, rx: number, ry: number, rz: number): Vec3 {
  let { x, y, z } = p;
  if (rx !== 0) {
    const c = Math.cos(rx), s = Math.sin(rx);
    const ny = y * c - z * s;
    const nz = y * s + z * c;
    y = ny;
    z = nz;
  }
  if (ry !== 0) {
    const c = Math.cos(ry), s = Math.sin(ry);
    const nx = x * c + z * s;
    const nz = -x * s + z * c;
    x = nx;
    z = nz;
  }
  if (rz !== 0) {
    const c = Math.cos(rz), s = Math.sin(rz);
    const nx = x * c - y * s;
    const ny = x * s + y * c;
    x = nx;
    y = ny;
  }
  return { x, y, z };
}

function expandTri(
  p0: { x: number; y: number },
  p1: { x: number; y: number },
  p2: { x: number; y: number },
  pad: number,
): [{ x: number; y: number }, { x: number; y: number }, { x: number; y: number }] {
  const cx = (p0.x + p1.x + p2.x) / 3;
  const cy = (p0.y + p1.y + p2.y) / 3;
  const push = (p: { x: number; y: number }) => {
    const dx = p.x - cx;
    const dy = p.y - cy;
    const len = Math.hypot(dx, dy) || 1;
    return { x: p.x + (dx / len) * pad, y: p.y + (dy / len) * pad };
  };
  return [push(p0), push(p1), push(p2)];
}

function drawTexturedQuad(
  ctx: CanvasRenderingContext2D,
  tex: HTMLCanvasElement,
  sx: number,
  sy: number,
  sw: number,
  sh: number,
  p0: { x: number; y: number },
  p1: { x: number; y: number },
  p2: { x: number; y: number },
  p3: { x: number; y: number },
) {
  drawTri(ctx, tex, sx, sy, sx + sw, sy, sx + sw, sy + sh, p0, p1, p2);
  drawTri(ctx, tex, sx, sy, sx + sw, sy + sh, sx, sy + sh, p0, p2, p3);
}

function drawTri(
  ctx: CanvasRenderingContext2D,
  img: HTMLCanvasElement,
  u0: number,
  v0: number,
  u1: number,
  v1: number,
  u2: number,
  v2: number,
  p0: { x: number; y: number },
  p1: { x: number; y: number },
  p2: { x: number; y: number },
) {
  const du1 = u1 - u0, dv1 = v1 - v0;
  const du2 = u2 - u0, dv2 = v2 - v0;
  const det = du1 * dv2 - du2 * dv1;
  if (Math.abs(det) < 1e-6) return;

  const [e0, e1, e2] = expandTri(p0, p1, p2, 0.55);

  ctx.save();
  ctx.beginPath();
  ctx.moveTo(e0.x, e0.y);
  ctx.lineTo(e1.x, e1.y);
  ctx.lineTo(e2.x, e2.y);
  ctx.closePath();
  ctx.clip();

  const dx1 = p1.x - p0.x, dy1 = p1.y - p0.y;
  const dx2 = p2.x - p0.x, dy2 = p2.y - p0.y;

  const a = (dx1 * dv2 - dx2 * dv1) / det;
  const b = (dy1 * dv2 - dy2 * dv1) / det;
  const c = (du1 * dx2 - du2 * dx1) / det;
  const d = (du1 * dy2 - du2 * dy1) / det;
  const e = p0.x - a * u0 - c * v0;
  const f = p0.y - b * u0 - d * v0;

  ctx.transform(a, b, c, d, e, f);
  ctx.drawImage(img, 0, 0);
  ctx.restore();
}

function createDefaultSteveCanvas(): HTMLCanvasElement {
  const c = document.createElement('canvas');
  c.width = 64;
  c.height = 64;
  const g = c.getContext('2d')!;
  const box = (ox: number, oy: number, w: number, h: number, d: number, col: string) => {
    g.fillStyle = col;
    g.fillRect(ox + d, oy, w, d);
    g.fillRect(ox + d + w, oy, w, d);
    g.fillRect(ox, oy + d, d * 2 + w * 2, h);
  };
  box(0, 0, 8, 8, 8, '#b5865f');
  g.fillStyle = '#3a2a18';
  g.fillRect(8, 0, 8, 8);
  g.fillRect(0, 8, 32, 3);
  g.fillRect(24, 8, 8, 8);
  g.fillStyle = '#ffffff';
  g.fillRect(9, 12, 1, 1);
  g.fillRect(14, 12, 1, 1);
  g.fillStyle = '#4a3fbf';
  g.fillRect(10, 12, 1, 1);
  g.fillRect(13, 12, 1, 1);
  g.fillStyle = '#8a6244';
  g.fillRect(11, 14, 2, 1);

  box(16, 16, 8, 12, 4, '#00a8a8');
  box(40, 16, 4, 12, 4, '#00a8a8');
  box(32, 48, 4, 12, 4, '#00a8a8');
  g.fillStyle = '#b5865f';
  g.fillRect(40, 28, 16, 4);
  g.fillRect(32, 60, 16, 4);
  box(0, 16, 4, 12, 4, '#36459a');
  box(16, 48, 4, 12, 4, '#36459a');
  g.fillStyle = '#4a4a4a';
  g.fillRect(0, 29, 16, 3);
  g.fillRect(16, 61, 16, 3);
  return c;
}

function normalizeSkinTo64x64(img: HTMLImageElement): HTMLCanvasElement {
  const c = document.createElement('canvas');
  c.width = 64;
  c.height = 64;
  const g = c.getContext('2d')!;
  g.imageSmoothingEnabled = false;
  if (img.naturalWidth === img.naturalHeight * 2) {
    // Legacy 64x32 skin -> expand arms & legs to 64x64 layout
    g.drawImage(img, 0, 0, img.naturalWidth, img.naturalHeight, 0, 0, 64, 32);
    g.drawImage(c, 4, 16, 4, 4, 20, 48, 4, 4);
    g.drawImage(c, 8, 16, 4, 4, 24, 48, 4, 4);
    g.drawImage(c, 0, 20, 4, 12, 24, 52, 4, 12);
    g.drawImage(c, 4, 20, 4, 12, 20, 52, 4, 12);
    g.drawImage(c, 8, 20, 4, 12, 16, 52, 4, 12);
    g.drawImage(c, 12, 20, 4, 12, 28, 52, 4, 12);

    g.drawImage(c, 44, 16, 4, 4, 36, 48, 4, 4);
    g.drawImage(c, 48, 16, 4, 4, 40, 48, 4, 4);
    g.drawImage(c, 40, 20, 4, 12, 40, 52, 4, 12);
    g.drawImage(c, 44, 20, 4, 12, 36, 52, 4, 12);
    g.drawImage(c, 48, 20, 4, 12, 32, 52, 4, 12);
    g.drawImage(c, 52, 20, 4, 12, 44, 52, 4, 12);
  } else {
    g.drawImage(img, 0, 0, img.naturalWidth, img.naturalHeight, 0, 0, 64, 64);
  }
  return c;
}

/**
 * Detects pure 3px Slim (Alex) skins whose classic 4th-column arm margin
 * (x=54..55, y=20..31) is completely transparent while the 3px arm is opaque.
 */
function detectSlimTexture(tex: HTMLCanvasElement): boolean {
  const g = tex.getContext('2d');
  if (!g) return false;
  try {
    const data = g.getImageData(0, 0, 64, 64).data;
    const alphaAt = (x: number, y: number) => data[(y * 64 + x) * 4 + 3];
    let hasArmPixels = false;
    for (let y = 20; y < 32; y++) {
      if (alphaAt(44, y) > 20 || alphaAt(45, y) > 20 || alphaAt(46, y) > 20) {
        hasArmPixels = true;
      }
      if (alphaAt(54, y) > 10 || alphaAt(55, y) > 10) return false;
    }
    if (!hasArmPixels) return false;
    for (let y = 52; y < 64; y++) {
      if (alphaAt(46, y) > 10 || alphaAt(47, y) > 10) return false;
    }
    return true;
  } catch {
    return false;
  }
}

function normalizeCapeTo64x32(img: HTMLImageElement): HTMLCanvasElement {
  const c = document.createElement('canvas');
  c.width = 64;
  c.height = 32;
  const g = c.getContext('2d')!;
  g.imageSmoothingEnabled = false;
  if (img.naturalWidth === 22 && img.naturalHeight === 17) {
    g.drawImage(img, 0, 0);
  } else {
    g.drawImage(img, 0, 0, img.naturalWidth, img.naturalHeight, 0, 0, 64, 32);
  }
  return c;
}

type ShadedSet = Record<string, HTMLCanvasElement>;

function buildShadedSet(base: HTMLCanvasElement): ShadedSet {
  const levels = [1.0, 1.05, 1.02, 0.92, 0.9, 0.88, 0.86, 0.85, 0.78, 0.76];
  const out: ShadedSet = {};
  for (const lv of levels) {
    const key = lv.toFixed(2);
    if (lv >= 0.99) {
      out[key] = base;
      continue;
    }
    const c = document.createElement('canvas');
    c.width = base.width;
    c.height = base.height;
    const g = c.getContext('2d')!;
    g.imageSmoothingEnabled = false;
    g.drawImage(base, 0, 0);
    g.globalCompositeOperation = 'source-atop';
    g.fillStyle = `rgba(0, 0, 0, ${((1 - lv) * 0.72).toFixed(3)})`;
    g.fillRect(0, 0, c.width, c.height);
    g.globalCompositeOperation = 'source-over';
    out[key] = c;
  }
  return out;
}

/* ── WebGL1 hardware depth-buffered renderer ── */

const VERT_SRC = `
attribute vec3 aPos;
attribute vec2 aUv;
attribute float aShade;
uniform vec2 uRes;
uniform float uFov;
uniform float uCamZ;
uniform float uScale;
varying vec2 vUv;
varying float vShade;
void main() {
  float dist = max(8.0, uCamZ - aPos.z);
  float f = (uFov * uScale) / 28.0;
  float sx = (aPos.x * f) / (uRes.x * 0.5);
  float sy = -(aPos.y * f) / (uRes.y * 0.5);
  float zNear = 8.0;
  float zFar = 120.0;
  float sz = (dist * (zFar + zNear) - 2.0 * zFar * zNear) / (zFar - zNear);
  gl_Position = vec4(sx, sy, sz, dist);
  vUv = aUv;
  vShade = aShade;
}
`;

const FRAG_SRC = `
precision mediump float;
uniform sampler2D uTex;
varying vec2 vUv;
varying float vShade;
void main() {
  vec4 c = texture2D(uTex, vUv);
  if (c.a < 0.08) discard;
  float s = clamp(vShade, 0.7, 1.05);
  gl_FragColor = vec4(c.rgb * s, c.a);
}
`;

class WebGLSkinBackend {
  private gl: WebGLRenderingContext;
  private prog: WebGLProgram;
  private vbo: WebGLBuffer;
  private skinGlTex: WebGLTexture;
  private capeGlTex: WebGLTexture;
  private locPos: number;
  private locUv: number;
  private locShade: number;
  private uRes: WebGLUniformLocation | null;
  private uFov: WebGLUniformLocation | null;
  private uCamZ: WebGLUniformLocation | null;
  private uScale: WebGLUniformLocation | null;
  private uTex: WebGLUniformLocation | null;

  constructor(gl: WebGLRenderingContext) {
    this.gl = gl;
    const vs = this.compile(gl.VERTEX_SHADER, VERT_SRC);
    const fs = this.compile(gl.FRAGMENT_SHADER, FRAG_SRC);
    const prog = gl.createProgram();
    if (!prog) throw new Error('WebGL program error');
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      throw new Error(gl.getProgramInfoLog(prog) || 'WebGL link failed');
    }
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    this.prog = prog;

    const vbo = gl.createBuffer();
    if (!vbo) throw new Error('WebGL buffer error');
    this.vbo = vbo;

    this.skinGlTex = this.createTex();
    this.capeGlTex = this.createTex();

    this.locPos = gl.getAttribLocation(prog, 'aPos');
    this.locUv = gl.getAttribLocation(prog, 'aUv');
    this.locShade = gl.getAttribLocation(prog, 'aShade');
    this.uRes = gl.getUniformLocation(prog, 'uRes');
    this.uFov = gl.getUniformLocation(prog, 'uFov');
    this.uCamZ = gl.getUniformLocation(prog, 'uCamZ');
    this.uScale = gl.getUniformLocation(prog, 'uScale');
    this.uTex = gl.getUniformLocation(prog, 'uTex');
  }

  private compile(type: number, src: string): WebGLShader {
    const { gl } = this;
    const sh = gl.createShader(type);
    if (!sh) throw new Error('WebGL shader error');
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
      const log = gl.getShaderInfoLog(sh) || 'compile failed';
      gl.deleteShader(sh);
      throw new Error(log);
    }
    return sh;
  }

  private createTex(): WebGLTexture {
    const { gl } = this;
    const tex = gl.createTexture();
    if (!tex) throw new Error('WebGL texture error');
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return tex;
  }

  uploadSkin(tex: HTMLCanvasElement) {
    const { gl } = this;
    gl.bindTexture(gl.TEXTURE_2D, this.skinGlTex);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, 0);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, tex);
  }

  uploadCape(tex: HTMLCanvasElement) {
    const { gl } = this;
    gl.bindTexture(gl.TEXTURE_2D, this.capeGlTex);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, 0);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, tex);
  }

  render(
    W: number,
    H: number,
    parts: PartMesh[],
    pitch: number,
    yaw: number,
    fov: number,
    camZ: number,
    scale: number,
  ) {
    const { gl } = this;
    gl.viewport(0, 0, W, H);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LEQUAL);
    gl.frontFace(gl.CW);
    gl.cullFace(gl.BACK);

    gl.useProgram(this.prog);
    gl.uniform2f(this.uRes, W, H);
    gl.uniform1f(this.uFov, fov);
    gl.uniform1f(this.uCamZ, camZ);
    gl.uniform1f(this.uScale, scale);
    gl.uniform1i(this.uTex, 0);

    const skinBase: number[] = [];
    const skinOverlay: number[] = [];
    const capeBase: number[] = [];

    const pushFace = (
      buf: number[],
      wp: Vec3[],
      uv: [number, number, number, number],
      texW: number,
      texH: number,
      shade: number,
    ) => {
      const u0 = uv[0] / texW;
      const v0 = uv[1] / texH;
      const u1 = (uv[0] + uv[2]) / texW;
      const v1 = (uv[1] + uv[3]) / texH;
      const verts: Array<[Vec3, number, number]> = [
        [wp[0], u0, v0],
        [wp[1], u1, v0],
        [wp[2], u1, v1],
        [wp[0], u0, v0],
        [wp[2], u1, v1],
        [wp[3], u0, v1],
      ];
      for (const [p, u, v] of verts) {
        buf.push(p.x, p.y, p.z, u, v, shade);
      }
    };

    for (const part of parts) {
      const texW = 64;
      const texH = part.isCape ? 32 : 64;
      for (const face of part.faces) {
        const wp = face.pts.map((pt) => {
          const lp = rotatePoint(pt, part.rotX, part.rotY, part.rotZ);
          const world = {
            x: lp.x + part.pivot.x,
            y: lp.y + part.pivot.y - 8,
            z: lp.z + part.pivot.z,
          };
          return rotatePoint(world, pitch, yaw, 0);
        });
        const target = part.isCape ? capeBase : face.overlay ? skinOverlay : skinBase;
        pushFace(target, wp, face.uv, texW, texH, face.shade);
      }
    }

    gl.bindBuffer(gl.ARRAY_BUFFER, this.vbo);
    const stride = 6 * 4;
    gl.enableVertexAttribArray(this.locPos);
    gl.vertexAttribPointer(this.locPos, 3, gl.FLOAT, false, stride, 0);
    gl.enableVertexAttribArray(this.locUv);
    gl.vertexAttribPointer(this.locUv, 2, gl.FLOAT, false, stride, 3 * 4);
    gl.enableVertexAttribArray(this.locShade);
    gl.vertexAttribPointer(this.locShade, 1, gl.FLOAT, false, stride, 5 * 4);

    const drawBatch = (data: number[], tex: WebGLTexture, cull: boolean) => {
      if (!data.length) return;
      if (cull) gl.enable(gl.CULL_FACE);
      else gl.disable(gl.CULL_FACE);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.DYNAMIC_DRAW);
      gl.drawArrays(gl.TRIANGLES, 0, data.length / 6);
    };

    drawBatch(skinBase, this.skinGlTex, true);
    drawBatch(skinOverlay, this.skinGlTex, false);
    drawBatch(capeBase, this.capeGlTex, true);
  }
}

const HALF_PI = Math.PI / 2;
const AUTO_ROTATE_SPEED = 0.85;
const DEFAULT_OFFSET_YAW = 0.34;
const DEFAULT_BACK_OFFSET_YAW = -0.32;

export class SkinViewer3D {
  private canvas: HTMLCanvasElement;
  private glBackend: WebGLSkinBackend | null = null;
  private ctx: CanvasRenderingContext2D | null = null;
  private skinTex: HTMLCanvasElement;
  private skinShaded: ShadedSet;
  private textureIsSlim = false;
  private capeTex: HTMLCanvasElement | null = null;
  private capeShaded: ShadedSet | null = null;
  private model: SkinModel = 'classic';
  private baseYaw = 0;
  private targetBaseYaw: number | null = null;
  private offsetYaw = DEFAULT_OFFSET_YAW;
  private targetOffsetYaw: number | null = null;
  private yaw = DEFAULT_OFFSET_YAW;
  private readonly pitch = -0.07;
  private walking = true;
  private autoRotate = true;
  private spinPhase = Math.asin(DEFAULT_OFFSET_YAW / HALF_PI);
  private active = false;
  private rafId = 0;
  private dragging = false;
  private lastX = 0;
  private lastDx = 0;
  private t = 0;
  private lastTs = 0;

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    try {
      const gl = canvas.getContext('webgl', {
        alpha: true,
        antialias: true,
        depth: true,
        premultipliedAlpha: false,
      });
      if (gl) {
        this.glBackend = new WebGLSkinBackend(gl);
      }
    } catch {
      this.glBackend = null;
    }
    if (!this.glBackend) {
      const ctx = canvas.getContext('2d');
      if (!ctx) throw new Error('Canvas context unavailable');
      this.ctx = ctx;
    }
    this.skinTex = createDefaultSteveCanvas();
    this.skinShaded = buildShadedSet(this.skinTex);
    this.glBackend?.uploadSkin(this.skinTex);
    this.bindEvents();
    this.draw();
  }

  private bindEvents() {
    this.canvas.addEventListener('pointerdown', (e) => {
      this.dragging = true;
      this.targetOffsetYaw = null;
      this.lastX = e.clientX;
      this.lastDx = 0;
      this.canvas.setPointerCapture(e.pointerId);
    });
    this.canvas.addEventListener('pointermove', (e) => {
      if (!this.dragging) return;
      const dx = e.clientX - this.lastX;
      this.lastX = e.clientX;
      if (dx !== 0) this.lastDx = dx;
      // Strictly clamp drag rotation to a 180° arc [-90°, +90°] around active side
      this.offsetYaw = Math.max(-HALF_PI, Math.min(HALF_PI, this.offsetYaw + dx * 0.012));
      this.yaw = this.baseYaw + this.offsetYaw;
      if (!this.walking && !this.autoRotate) this.draw();
    });
    const endDrag = () => {
      if (!this.dragging) return;
      this.dragging = false;
      const norm = Math.max(-1, Math.min(1, this.offsetYaw / HALF_PI));
      const basePhase = Math.asin(norm);
      this.spinPhase = this.lastDx < 0 ? Math.PI - basePhase : basePhase;
    };
    this.canvas.addEventListener('pointerup', endDrag);
    this.canvas.addEventListener('pointercancel', endDrag);
  }

  setActive(on: boolean) {
    this.active = on;
    if (on) this.syncLoop();
    else this.stopLoop();
  }

  setWalk(on: boolean) {
    this.walking = on;
    this.syncLoop();
    if (!on) this.draw();
  }

  setAutoRotate(on: boolean) {
    this.autoRotate = on;
    if (on) {
      this.targetOffsetYaw = null;
      const norm = Math.max(-1, Math.min(1, this.offsetYaw / HALF_PI));
      this.spinPhase = Math.asin(norm);
    }
    this.syncLoop();
    if (!on) this.draw();
  }

  setModel(model: SkinModel) {
    this.model = model;
    this.draw();
  }

  flipBack(showBack: boolean) {
    this.targetBaseYaw = showBack ? Math.PI : 0;
    if (!this.autoRotate) {
      this.targetOffsetYaw = showBack ? DEFAULT_BACK_OFFSET_YAW : DEFAULT_OFFSET_YAW;
    }
    this.syncLoop();
  }

  resetView() {
    this.targetBaseYaw = 0;
    this.targetOffsetYaw = DEFAULT_OFFSET_YAW;
    this.spinPhase = Math.asin(DEFAULT_OFFSET_YAW / HALF_PI);
    this.syncLoop();
  }

  async setSkin(src: string | null) {
    if (!src) {
      this.skinTex = createDefaultSteveCanvas();
      this.textureIsSlim = false;
      this.skinShaded = buildShadedSet(this.skinTex);
      this.glBackend?.uploadSkin(this.skinTex);
      this.draw();
      return;
    }
    const img = await loadImage(src);
    this.skinTex = img ? normalizeSkinTo64x64(img) : createDefaultSteveCanvas();
    this.textureIsSlim = img ? detectSlimTexture(this.skinTex) : false;
    this.skinShaded = buildShadedSet(this.skinTex);
    this.glBackend?.uploadSkin(this.skinTex);
    this.draw();
  }

  async setCape(src: string | null) {
    if (!src) {
      this.capeTex = null;
      this.capeShaded = null;
      this.draw();
      return;
    }
    const img = await loadImage(src);
    this.capeTex = img ? normalizeCapeTo64x32(img) : null;
    this.capeShaded = this.capeTex ? buildShadedSet(this.capeTex) : null;
    if (this.capeTex) this.glBackend?.uploadCape(this.capeTex);
    this.draw();
  }

  private syncLoop() {
    const hasTransition = this.targetBaseYaw !== null || this.targetOffsetYaw !== null;
    const needAnim = this.active && (this.walking || this.autoRotate || hasTransition) && !document.hidden;
    if (needAnim && !this.rafId) {
      this.lastTs = performance.now();
      const tick = (now: number) => {
        if (!this.active || document.hidden) {
          this.rafId = 0;
          return;
        }
        const dt = Math.min(0.05, (now - this.lastTs) / 1000);
        this.lastTs = now;
        if (this.walking) {
          this.t += dt * 3.1;
        }
        if (this.targetBaseYaw !== null) {
          const diff = this.targetBaseYaw - this.baseYaw;
          if (Math.abs(diff) < 0.01) {
            this.baseYaw = this.targetBaseYaw;
            this.targetBaseYaw = null;
          } else {
            this.baseYaw += diff * Math.min(1, dt * 8);
          }
        }
        if (this.targetOffsetYaw !== null) {
          const diff = this.targetOffsetYaw - this.offsetYaw;
          if (Math.abs(diff) < 0.01) {
            this.offsetYaw = this.targetOffsetYaw;
            this.targetOffsetYaw = null;
          } else {
            this.offsetYaw += diff * Math.min(1, dt * 8);
          }
        } else if (this.autoRotate && !this.dragging) {
          // Smooth sinusoidal 180° oscillation [-90°, +90°] around baseYaw
          this.spinPhase = (this.spinPhase + dt * AUTO_ROTATE_SPEED) % (Math.PI * 2);
          this.offsetYaw = Math.sin(this.spinPhase) * HALF_PI;
        }
        this.yaw = this.baseYaw + this.offsetYaw;
        this.draw();
        if (this.walking || this.autoRotate || this.targetBaseYaw !== null || this.targetOffsetYaw !== null) {
          this.rafId = requestAnimationFrame(tick);
        } else {
          this.rafId = 0;
        }
      };
      this.rafId = requestAnimationFrame(tick);
    } else if (!needAnim) {
      this.stopLoop();
    }
  }

  private stopLoop() {
    if (this.rafId) {
      cancelAnimationFrame(this.rafId);
      this.rafId = 0;
    }
  }

  destroy() {
    this.stopLoop();
  }

  private buildParts(subdivideCape: boolean): PartMesh[] {
    const swing = this.walking ? Math.sin(this.t) * 0.42 : 0;
    const effectiveSlim = this.model === 'slim' || this.textureIsSlim;
    const armW = effectiveSlim ? 3 : 4;
    const armOffsetX = effectiveSlim ? 5.5 : 6;

    const parts: PartMesh[] = [
      // Head + Hat (neck joint at y = 0, flush with top of torso [0..12])
      {
        pivot: { x: 0, y: 0, z: 0 },
        rotX: 0,
        rotY: Math.sin(this.t * 0.5) * 0.08,
        rotZ: 0,
        faces: [
          ...makeBoxFaces(0, -4, 0, 8, 8, 8, { u: 0, v: 0, w: 8, h: 8, d: 8 }),
          ...makeBoxFaces(0, -4, 0, 8, 8, 8, { u: 32, v: 0, w: 8, h: 8, d: 8 }, 0.45),
        ],
      },
      // Body + Jacket ([0..12])
      {
        pivot: { x: 0, y: 6, z: 0 },
        rotX: 0,
        rotY: 0,
        rotZ: 0,
        faces: [
          ...makeBoxFaces(0, 0, 0, 8, 12, 4, { u: 16, v: 16, w: 8, h: 12, d: 4 }),
          ...makeBoxFaces(0, 0, 0, 8, 12, 4, { u: 16, v: 32, w: 8, h: 12, d: 4 }, 0.28),
        ],
      },
      // Right Arm (-X side) + Sleeve ([0..12]); positive rotZ gently tilts hand outward while shoulder stays flush
      {
        pivot: { x: -armOffsetX, y: 2, z: 0 },
        rotX: swing,
        rotY: 0,
        rotZ: 0.025,
        faces: [
          ...makeBoxFaces(0, 4, 0, armW, 12, 4, { u: 40, v: 16, w: armW, h: 12, d: 4 }),
          ...makeBoxFaces(0, 4, 0, armW, 12, 4, { u: 40, v: 32, w: armW, h: 12, d: 4 }, 0.26),
        ],
      },
      // Left Arm (+X side) + Sleeve ([0..12])
      {
        pivot: { x: armOffsetX, y: 2, z: 0 },
        rotX: -swing,
        rotY: 0,
        rotZ: -0.025,
        faces: [
          ...makeBoxFaces(0, 4, 0, armW, 12, 4, { u: 32, v: 48, w: armW, h: 12, d: 4 }),
          ...makeBoxFaces(0, 4, 0, armW, 12, 4, { u: 48, v: 48, w: armW, h: 12, d: 4 }, 0.26),
        ],
      },
      // Right Leg (-X side) + Pants ([12..24])
      {
        pivot: { x: -2, y: 12, z: 0 },
        rotX: -swing * 0.85,
        rotY: 0,
        rotZ: 0,
        faces: [
          ...makeBoxFaces(0, 6, 0, 4, 12, 4, { u: 0, v: 16, w: 4, h: 12, d: 4 }),
          ...makeBoxFaces(0, 6, 0, 4, 12, 4, { u: 0, v: 32, w: 4, h: 12, d: 4 }, 0.26),
        ],
      },
      // Left Leg (+X side) + Pants ([12..24])
      {
        pivot: { x: 2, y: 12, z: 0 },
        rotX: swing * 0.85,
        rotY: 0,
        rotZ: 0,
        faces: [
          ...makeBoxFaces(0, 6, 0, 4, 12, 4, { u: 16, v: 48, w: 4, h: 12, d: 4 }),
          ...makeBoxFaces(0, 6, 0, 4, 12, 4, { u: 0, v: 48, w: 4, h: 12, d: 4 }, 0.26),
        ],
      },
    ];

    if (this.capeTex) {
      // Cleared angle ensures cape stays cleanly behind swinging legs at every phase
      const capeAngle = 0.22 + Math.abs(swing) * 0.48 + (this.walking ? Math.sin(this.t * 2) * 0.03 : 0);
      parts.push({
        pivot: { x: 0, y: 0.2, z: -2.25 },
        rotX: -capeAngle,
        rotY: 0,
        rotZ: 0,
        isCape: true,
        faces: makeCapeFaces(subdivideCape),
      });
    }

    return parts;
  }

  draw() {
    const W = this.canvas.width;
    const H = this.canvas.height;
    const fov = 94;
    const camZ = 45;
    const scale = Math.min(W, H) * 0.255;

    if (this.glBackend) {
      const parts = this.buildParts(false);
      this.glBackend.render(W, H, parts, this.pitch, this.yaw, fov, camZ, scale);
      return;
    }

    const ctx = this.ctx;
    if (!ctx) return;
    ctx.clearRect(0, 0, W, H);
    ctx.imageSmoothingEnabled = false;

    const parts = this.buildParts(true);
    const cx = W / 2;
    const cy = H * 0.50;

    interface DrawItem {
      tex: HTMLCanvasElement;
      uv: [number, number, number, number];
      proj: [{ x: number; y: number }, { x: number; y: number }, { x: number; y: number }, { x: number; y: number }];
      depth: number;
    }

    const items: DrawItem[] = [];

    for (const part of parts) {
      const shadedMap = part.isCape && this.capeShaded ? this.capeShaded : this.skinShaded;
      const fallbackTex = part.isCape && this.capeTex ? this.capeTex : this.skinTex;
      for (const face of part.faces) {
        const worldPts = face.pts.map((pt) => {
          const lp = rotatePoint(pt, part.rotX, part.rotY, part.rotZ);
          const wp = {
            x: lp.x + part.pivot.x,
            y: lp.y + part.pivot.y - 8,
            z: lp.z + part.pivot.z,
          };
          return rotatePoint(wp, this.pitch, this.yaw, 0);
        });

        const projPts = worldPts.map((p) => {
          const z = camZ - p.z;
          const k = fov / Math.max(8, z);
          return { x: cx + (p.x * k * scale) / 28, y: cy + (p.y * k * scale) / 28 };
        });

        const s1x = projPts[1].x - projPts[0].x;
        const s1y = projPts[1].y - projPts[0].y;
        const s2x = projPts[2].x - projPts[0].x;
        const s2y = projPts[2].y - projPts[0].y;
        const cross2d = s1x * s2y - s1y * s2x;
        if (!face.overlay && cross2d <= 0) continue;

        const avgZ = (worldPts[0].z + worldPts[1].z + worldPts[2].z + worldPts[3].z) * 0.25;
        const depth = avgZ + (face.overlay ? 0.08 : 0);
        const tex = shadedMap[face.shade.toFixed(2)] || fallbackTex;
        items.push({
          tex,
          uv: face.uv,
          proj: [projPts[0], projPts[1], projPts[2], projPts[3]],
          depth,
        });
      }
    }

    items.sort((a, b) => a.depth - b.depth);

    for (const it of items) {
      drawTexturedQuad(
        ctx,
        it.tex,
        it.uv[0],
        it.uv[1],
        it.uv[2],
        it.uv[3],
        it.proj[0],
        it.proj[1],
        it.proj[2],
        it.proj[3],
      );
    }
  }
}

const imgCache = new Map<string, Promise<HTMLImageElement | null>>();
function loadImage(src: string): Promise<HTMLImageElement | null> {
  const hit = imgCache.get(src);
  if (hit) return hit;
  const p = new Promise<HTMLImageElement | null>((resolve) => {
    const img = new Image();
    if (/^https?:\/\//i.test(src)) img.crossOrigin = 'anonymous';
    img.onload = () => resolve(img);
    img.onerror = () => resolve(null);
    img.src = src;
  });
  imgCache.set(src, p);
  return p;
}

const portraitCache = new Map<string, string>();
export async function renderSkinPortrait(src: string, model: SkinModel = 'classic'): Promise<string> {
  const key = `${model}:${src}`;
  const hit = portraitCache.get(key);
  if (hit) return hit;
  const img = await loadImage(src);
  if (!img) return '';
  const tex = normalizeSkinTo64x64(img);
  const c = document.createElement('canvas');
  c.width = 64;
  c.height = 96;
  const g = c.getContext('2d')!;
  g.imageSmoothingEnabled = false;
  const armW = model === 'slim' || detectSlimTexture(tex) ? 3 : 4;
  const scale = 3;
  const ox = 8;
  const oy = 4;
  // Head + Hat
  g.drawImage(tex, 8, 8, 8, 8, ox + 4 * scale, oy, 8 * scale, 8 * scale);
  g.drawImage(tex, 40, 8, 8, 8, ox + 4 * scale, oy, 8 * scale, 8 * scale);
  // Torso + Jacket
  g.drawImage(tex, 20, 20, 8, 12, ox + 4 * scale, oy + 8 * scale, 8 * scale, 12 * scale);
  g.drawImage(tex, 20, 36, 8, 12, ox + 4 * scale, oy + 8 * scale, 8 * scale, 12 * scale);
  // Arms + Sleeves
  g.drawImage(tex, 44, 20, armW, 12, ox + (4 - armW) * scale, oy + 8 * scale, armW * scale, 12 * scale);
  g.drawImage(tex, 44, 36, armW, 12, ox + (4 - armW) * scale, oy + 8 * scale, armW * scale, 12 * scale);
  g.drawImage(tex, 36, 52, armW, 12, ox + 12 * scale, oy + 8 * scale, armW * scale, 12 * scale);
  g.drawImage(tex, 52, 52, armW, 12, ox + 12 * scale, oy + 8 * scale, armW * scale, 12 * scale);
  // Legs + Pants
  g.drawImage(tex, 4, 20, 4, 12, ox + 4 * scale, oy + 20 * scale, 4 * scale, 10 * scale);
  g.drawImage(tex, 4, 36, 4, 12, ox + 4 * scale, oy + 20 * scale, 4 * scale, 10 * scale);
  g.drawImage(tex, 20, 52, 4, 12, ox + 8 * scale, oy + 20 * scale, 4 * scale, 10 * scale);
  g.drawImage(tex, 4, 52, 4, 12, ox + 8 * scale, oy + 20 * scale, 4 * scale, 10 * scale);

  const out = c.toDataURL();
  portraitCache.set(key, out);
  return out;
}

const capeCache = new Map<string, string>();
export async function renderCapeBanner(src: string): Promise<string> {
  const hit = capeCache.get(src);
  if (hit) return hit;
  const img = await loadImage(src);
  if (!img) return '';
  const tex = normalizeCapeTo64x32(img);
  const c = document.createElement('canvas');
  c.width = 60;
  c.height = 96;
  const g = c.getContext('2d')!;
  g.imageSmoothingEnabled = false;
  g.drawImage(tex, 1, 1, 10, 16, 0, 0, 60, 96);
  const out = c.toDataURL();
  capeCache.set(src, out);
  return out;
}
