// Multi-language i18n, 100% 20-locale parity, typo & coverage verification (node tests/i18n.test.mjs)
import { readFileSync } from 'fs';
import { fileURLToPath } from 'url';
import { dirname, join } from 'path';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const { buildSync } = await import(join(root, 'node_modules', 'esbuild', 'lib', 'main.js'));

function loadBundledTs(relPath) {
  const res = buildSync({
    entryPoints: [join(root, relPath)],
    bundle: true,
    write: false,
    format: 'cjs',
    platform: 'node',
  });
  const mod = { exports: {} };
  new Function('exports', 'module', res.outputFiles[0].text)(mod.exports, mod);
  return mod.exports;
}

const { LOCALES, DICT, normalizeLang, detectSystemLang, tf } = loadBundledTs('src/ui/i18n.ts');
const { flagSvg } = loadBundledTs('src/ui/flags.ts');

let failed = 0;
const check = (name, cond, detail = '') => {
  if (!cond) {
    failed++;
    console.log(`FAIL ${name}${detail ? ': ' + detail : ''}`);
  } else {
    console.log(`ok   ${name}`);
  }
};

check('20 launcher locales registered', LOCALES.length === 20, `got ${LOCALES.length}`);

const enKeys = Object.keys(DICT['en-US']);
check('EN_US has >= 400 keys', enKeys.length >= 400, `got ${enKeys.length}`);

const typoRe = /\b(detele|delte|cancle|paltform|uninstal|settigs|langauge|dowload)\b/i;

for (const loc of LOCALES) {
  const svg = flagSvg(loc.code);
  check(`flag svg exists for ${loc.code}`, svg.includes('<svg') && svg.length > 180);
  check(`normalizeLang(${loc.code})`, normalizeLang(loc.code.toLowerCase()) === loc.code);

  const d = DICT[loc.code];
  const missing = enKeys.filter((k) => !Object.prototype.hasOwnProperty.call(d, k));
  const empty = enKeys.filter((k) => k !== 'splash_auto_open' && !String(d[k] || '').trim());
  const typos = enKeys.filter((k) => typoRe.test(String(d[k] || '')));
  const phMismatch = enKeys.filter((k) => {
    const enPh = [...String(DICT['en-US'][k]).matchAll(/\{[a-z_]+\}/g)].map((m) => m[0]).sort().join(',');
    const locPh = [...String(d[k] || '').matchAll(/\{[a-z_]+\}/g)].map((m) => m[0]).sort().join(',');
    return enPh !== locPh;
  });
  check(
    `100% key parity & clean text for ${loc.code} (${enKeys.length} keys)`,
    missing.length === 0 && empty.length === 0 && typos.length === 0 && phMismatch.length === 0,
    `missing=${missing.slice(0, 5)} empty=${empty.slice(0, 5)} typos=${typos} ph=${phMismatch}`,
  );
}

// Check Vietnamese has zero accidental English UI leaks
const viForbidden = /\b(delete|remove|cancel|confirm|upload|download|search|settings|loading|failed|error|warning|install|uninstall|folder|account|offline|browse|library|servers|versions|refresh|reset|apply|choose|select|empty|nothing|available|copied|saved|added|deleted|back|next|close|open|save|edit|rename|copy|paste|clear|default|drag to rotate)\b/i;
const viLeaks = enKeys.filter((k) => viForbidden.test(String(DICT.vi[k] || '').replace(/\{[a-z_]+\}/g, '')));
check('Vietnamese dictionary has zero English UI leaks', viLeaks.length === 0, viLeaks.map((k) => `${k}="${DICT.vi[k]}"`).join('; '));

// Check every data-i18n / data-i18n-title / data-i18n-aria in index.html & every t()/tf() key in src/main.ts exists in EN_US
const html = readFileSync(join(root, 'index.html'), 'utf8');
const htmlKeys = [...html.matchAll(/data-i18n(?:-(?:title|aria))?="([a-zA-Z0-9_]+)"/g)].map((m) => m[1]);
const missingHtmlKeys = [...new Set(htmlKeys.filter((k) => !Object.prototype.hasOwnProperty.call(DICT['en-US'], k)))];
check('All index.html data-i18n* keys exist in EN_US', missingHtmlKeys.length === 0, missingHtmlKeys.join(', '));

const mainTs = readFileSync(join(root, 'src/main.ts'), 'utf8');
const tsKeys = [...mainTs.matchAll(/\b(?:t|tf)\(\s*'([a-zA-Z0-9_]+)'/g)].map((m) => m[1]);
const missingTsKeys = [...new Set(tsKeys.filter((k) => !Object.prototype.hasOwnProperty.call(DICT['en-US'], k)))];
check('All src/main.ts t()/tf() keys exist in EN_US', missingTsKeys.length === 0, missingTsKeys.join(', '));

check('tf() interpolates placeholders', tf('plat_install_title', { mc: '1.21.4' }) === 'Install 1.21.4');
check('normalizeLang unknown fails closed to en-US', normalizeLang('xx-YY') === 'en-US' && normalizeLang('') === 'en-US');

const withNav = (languages, language) => {
  const orig = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', {
    value: { languages, language },
    configurable: true,
  });
  try {
    return detectSystemLang();
  } finally {
    if (orig) Object.defineProperty(globalThis, 'navigator', orig);
  }
};

check('detectSystemLang zh-TW', withNav(['zh-TW', 'en-US'], 'zh-TW') === 'zh-TW');
check('detectSystemLang zh-HK -> zh-TW', withNav(['zh-HK'], 'zh-HK') === 'zh-TW');
check('detectSystemLang zh-CN', withNav(['zh-CN'], 'zh-CN') === 'zh-CN');
check('detectSystemLang vi-VN', withNav(['vi-VN', 'en-US'], 'vi-VN') === 'vi');
check('detectSystemLang th-TH', withNav(['th-TH'], 'th-TH') === 'th');
check('detectSystemLang uk-UA', withNav(['uk-UA'], 'uk-UA') === 'uk');
check('detectSystemLang primary en-US with secondary th ignores secondary', withNav(['en-US', 'th'], 'en-US') === 'en-US');
check('detectSystemLang unsupported fails closed to en-US', withNav(['ar-SA'], 'ar-SA') === 'en-US');
check('detectSystemLang empty fails closed to en-US', withNav([], '') === 'en-US');

process.exit(failed ? 1 : 0);
