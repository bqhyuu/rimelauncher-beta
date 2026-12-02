// Markdown renderer tests (node tests/markdown.test.mjs)
import { readFileSync } from 'fs';
import { fileURLToPath } from 'url';
import { dirname, join } from 'path';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const { transformSync } = await import(join(root, 'node_modules', 'esbuild', 'lib', 'main.js'));
const src = readFileSync(join(root, 'src', 'ui', 'markdown.ts'), 'utf8');
const js = transformSync(src, { loader: 'ts', format: 'cjs' }).code;
const mod = { exports: {} };
new Function('exports', 'module', js)(mod.exports, mod);
const { renderMarkdown } = mod.exports;

let failed = 0;
const check = (name, cond, detail = '') => {
  if (!cond) { failed++; console.log(`FAIL ${name}${detail ? ': ' + detail : ''}`); }
  else console.log(`ok   ${name}`);
};

const sample = `## Added
- **macOS** support with \`-XstartOnFirstThread\`
  - Nested *Rosetta* fallback
- Fixed ~~old bug~~ in [docs](https://github.com/bqhyuu/rimelauncher)

> Note: \`*not italic*\` stays literal

1. Step one
2. Step two

\`\`\`bash
git tag v0.2.0
\`\`\`

---
Full Changelog: https://github.com/bqhyuu/rimelauncher/compare/v0.1.0...v0.2.0`;

const html = renderMarkdown(sample);
check('heading h2', html.includes('<div class="md-h md-h2">Added</div>'), html);
check('bold', html.includes('<strong>macOS</strong>'));
check('inline code', html.includes('<code class="md-code">-XstartOnFirstThread</code>'));
check('nested list + italic', html.includes('class="md-li-sub"') && html.includes('<em>Rosetta</em>'));
check('strikethrough', html.includes('<del>old bug</del>'));
check('markdown link', html.includes('data-ext-url="https://github.com/bqhyuu/rimelauncher"'));
check('code protected from italic', html.includes('<code class="md-code">*not italic*</code>'));
check('blockquote', html.includes('<blockquote class="md-quote">'));
check('ordered list', html.includes('<ol class="md-ol"><li>Step one</li><li>Step two</li></ol>'));
check('fenced code block', html.includes('<pre class="md-pre"><code>git tag v0.2.0</code></pre>'));
check('horizontal rule', html.includes('<hr class="md-hr">'));
check('bare url autolink', html.includes('data-ext-url="https://github.com/bqhyuu/rimelauncher/compare/v0.1.0...v0.2.0"'));

const xss = renderMarkdown('<img src=x onerror=alert(1)> [bad](javascript:alert(1))');
check('escapes raw html', !xss.includes('<img') && xss.includes('&lt;img'));
check('blocks javascript: url', !xss.includes('javascript:alert(1)"') && !xss.includes('data-ext-url'));

const nulInj = renderMarkdown('`\x3cscript\x3e` and forged \u0000CODE0\u0000');
check('strips NUL sentinel injection', !nulInj.includes('\u0000') && nulInj.includes('forged CODE0'));

process.exit(failed ? 1 : 0);
