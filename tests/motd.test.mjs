// MOTD colour parser tests (node tests/motd.test.mjs)
import { readFileSync } from 'fs';
import { fileURLToPath } from 'url';
import { dirname, join } from 'path';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const { transformSync } = await import(join(root, 'node_modules', 'esbuild', 'lib', 'main.js'));
const src = readFileSync(join(root, 'src', 'main.ts'), 'utf8');

// Extract the real MC_COLORS/MC_FORMATS/esc/clampLightColor/motdHtml from main.ts
const grab = (re, name) => {
  const m = src.match(re);
  if (!m) throw new Error(`could not extract ${name} from main.ts`);
  return m[0];
};
const parts = [
  grab(/const MC_COLORS:Record<string,string>=\{[\s\S]*?\n\};/, 'MC_COLORS'),
  grab(/const MC_FORMATS:Record<string,string>=\{[\s\S]*?\n\};/, 'MC_FORMATS'),
  grab(/const esc=\(v:string\)=>[^\n]+;/, 'esc'),
  grab(/function clampLightColor\(hex:string,mode:string\):string\{[\s\S]*?\n\}/, 'clampLightColor'),
  grab(/function motdHtml\(raw:string,mode\?:string\):string\{[\s\S]*?\n\}/, 'motdHtml'),
].join('\n');
const js = transformSync(parts, { loader: 'ts' }).code;
const { motdHtml } = new Function(`${js}\nreturn { motdHtml };`)();

let failed = 0;
const check = (name, actual, expected) => {
  const ok = actual === expected;
  if (!ok) { failed++; console.log(`FAIL ${name}\n  got:      ${actual}\n  expected: ${expected}`); }
  else console.log(`ok   ${name}`);
};

// Legacy named colour codes (Hypixel-style MOTD strings), default (dark) mode
check('legacy colour',
  motdHtml('§aHi §cThere'),
  '<span style="color:#55ff55">Hi </span><span style="color:#ff5555">There</span>');

// Hex colour extension `§#rrggbb` (CubeCraft-style JSON MOTDs, e.g. "#3AA9FF")
check('hex colour',
  motdHtml('§#3AA9FFCubeCraft'),
  '<span style="color:#3aa9ff">CubeCraft</span>');
check('hex after bold',
  motdHtml('§lBold§r§#3AA9FFBlue'),
  '<span style="font-weight:800">Bold</span><span style="color:#3aa9ff">Blue</span>');

// Formats combined with colours
check('bold+colour',
  motdHtml('§3§lSB §b§lMAGIC'),
  '<span style="color:#00aaaa;font-weight:800">SB </span><span style="color:#55ffff;font-weight:800">MAGIC</span>');

// HTML inside coloured spans must be escaped
check('escapes html',
  motdHtml('§a<b>&x'),
  '<span style="color:#55ff55">&lt;b&gt;&amp;x</span>');

// §k (obfuscated) -> mc-obf class; colour resets it; §r resets it
check('obfuscated class',
  motdHtml('§kHi'),
  '<span class="mc-obf">Hi</span>');
check('obfuscated with colour',
  motdHtml('§c§kHi'),
  '<span class="mc-obf" style="color:#ff5555">Hi</span>');
check('reset clears obfuscated',
  motdHtml('§kHi§rBye'),
  '<span class="mc-obf">Hi</span>Bye');
check('colour clears obfuscated',
  motdHtml('§kHi§aBye'),
  '<span class="mc-obf">Hi</span><span style="color:#55ff55">Bye</span>');

// Light mode: clamps colours that are too bright to read on a light background
check('light clamps white',
  motdHtml('§fHi', 'light'),
  '<span style="color:#8c8c8c">Hi</span>');
check('light clamps green',
  motdHtml('§aHi', 'light'),
  '<span style="color:#3aad3a">Hi</span>');
check('light keeps dark colours',
  motdHtml('§4Hi', 'light'),
  '<span style="color:#aa0000">Hi</span>');
check('dark mode passthrough',
  motdHtml('§fHi'),
  '<span style="color:#ffffff">Hi</span>');

process.exit(failed ? 1 : 0);
