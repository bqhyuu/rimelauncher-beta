import { readFileSync, existsSync } from 'fs';
import { fileURLToPath } from 'url';
import { dirname, join } from 'path';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const { transformSync } = await import(join(root, 'node_modules', 'esbuild', 'lib', 'main.js'));

function loadTs(relPath) {
  const full = join(root, relPath);
  if (!existsSync(full)) return null;
  const src = readFileSync(full, 'utf8');
  const js = transformSync(src, { loader: 'ts', format: 'cjs' }).code;
  const mod = { exports: {} };
  new Function('exports', 'module', js)(mod.exports, mod);
  return mod.exports;
}

let failed = 0;
const check = (name, cond, detail = '') => {
  if (!cond) { failed++; console.log(`FAIL ${name}${detail ? ': ' + detail : ''}`); }
  else console.log(`ok   ${name}`);
};

const { renderMarkdown } = loadTs('src/ui/markdown.ts');
check(
  'renderMarkdown empty returns empty string by default',
  renderMarkdown('') === '' && renderMarkdown('   \n  ') === '',
  `got ${JSON.stringify(renderMarkdown(''))}`,
);
check(
  'renderMarkdown empty uses explicit emptyText when provided',
  renderMarkdown('', 'No description') === '<p class="md-p">No description</p>',
  `got ${JSON.stringify(renderMarkdown('', 'No description'))}`,
);

const css = readFileSync(join(root, 'src', 'styles', 'main.css'), 'utf8');
const overlayMatch = css.match(/\.overlay\s*\{[^}]*z-index:\s*(\d+)/);
const confirmMatch = css.match(/#confirmOverlay\s*\{[^}]*z-index:\s*(\d+)/);
check(
  '#confirmOverlay z-index sits strictly above .overlay modals',
  Boolean(overlayMatch && confirmMatch && Number(confirmMatch[1]) > Number(overlayMatch[1])),
  `overlay=${overlayMatch?.[1]} confirm=${confirmMatch?.[1]}`,
);

const urlMod = loadTs('src/ui/url.ts');
check('src/ui/url.ts exists and exports safeImgUrl/safeWallpaperUrl', Boolean(urlMod?.safeImgUrl && urlMod?.safeWallpaperUrl));
if (urlMod?.safeImgUrl && urlMod?.safeWallpaperUrl) {
  const { safeImgUrl, safeWallpaperUrl } = urlMod;
  check('safeImgUrl allows png data uri for favicon', safeImgUrl('data:image/png;base64,iVBORw0KGgo=', false) === 'data:image/png;base64,iVBORw0KGgo=');
  check('safeImgUrl blocks http loopback for favicon', safeImgUrl('http://127.0.0.1:8080/leak', false) === '');
  check('safeImgUrl blocks https remote for favicon', safeImgUrl('https://attacker.example/pixel.png', false) === '');
  check('safeImgUrl blocks svg data uri', safeImgUrl('data:image/svg+xml,<svg onload=alert(1)>', true) === '');
  check('safeImgUrl blocks javascript: url', safeImgUrl('javascript:alert(1)', true) === '');
  check('safeImgUrl allows https mod icon', safeImgUrl('https://cdn.modrinth.com/icon.png', true) === 'https://cdn.modrinth.com/icon.png');
  check('safeWallpaperUrl allows jpeg data uri', safeWallpaperUrl('data:image/jpeg;base64,/9j/4AAQ') === 'data:image/jpeg;base64,/9j/4AAQ');
  check('safeWallpaperUrl blocks CSS url() breakout', safeWallpaperUrl('data:image/png;base64,abc");background:url(http://evil)') === '');
  check('safeWallpaperUrl blocks remote https wallpaper', safeWallpaperUrl('https://evil.example/bg.png') === '');
  check('safeWallpaperUrl blocks svg wallpaper', safeWallpaperUrl('data:image/svg+xml;base64,PHN2Zz4=') === '');
}

if (failed > 0) process.exit(1);
