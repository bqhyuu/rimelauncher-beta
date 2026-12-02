/**
 * Lightweight, XSS-safe GitHub-Flavored Markdown renderer for release notes.
 * Escapes all HTML first, protects inline/fenced code spans, and restricts
 * external links to http(s) URLs opened via Tauri's `open_url` command.
 */

const HTML_ESC: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
};
const escHtml = (s: string): string => s.replace(/[&<>"']/g, (ch) => HTML_ESC[ch]);

function renderInline(raw: string): string {
  // 1. Pull inline `code` spans out into placeholders so formatting never runs inside code.
  const codeTokens: string[] = [];
  let text = raw.replace(/`([^`\n]+)`/g, (_m, code: string) => {
    const idx = codeTokens.length;
    codeTokens.push(`<code class="md-code">${escHtml(code)}</code>`);
    return `\u0000CODE${idx}\u0000`;
  });

  // 2. Escape remaining HTML.
  text = escHtml(text);

  // 3. Markdown links [label](https://...)
  const linkTokens: string[] = [];
  text = text.replace(/\[([^\]]+)\]\((https?:\/\/[^\s<)"'\u0000]+)\)/g, (_m, label: string, url: string) => {
    const idx = linkTokens.length;
    linkTokens.push(
      `<a class="md-link" href="#" data-ext-url="${url}" title="${url}">${label}</a>`
    );
    return `\u0000LINK${idx}\u0000`;
  });

  // 4. Bare https:// URLs (e.g. GitHub's "Full Changelog: https://...")
  text = text.replace(/(^|[\s(])(https?:\/\/[^\s<)"'\u0000]+)/g, (_m, lead: string, url: string) => {
    const clean = url.replace(/[.,;:!?]+$/, '');
    const trail = url.slice(clean.length);
    const idx = linkTokens.length;
    const shortLabel = clean.replace(/^https?:\/\//, '');
    linkTokens.push(
      `<a class="md-link" href="#" data-ext-url="${clean}" title="${clean}">${shortLabel}</a>`
    );
    return `${lead}\u0000LINK${idx}\u0000${trail}`;
  });

  // 5. Bold+Italic, Bold, Italic, Strikethrough
  text = text.replace(/\*\*\*([^*]+)\*\*\*/g, '<strong><em>$1</em></strong>');
  text = text.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
  text = text.replace(/__([^_]+)__/g, '<strong>$1</strong>');
  text = text.replace(/(^|[^\w*])\*([^*\n]+)\*(?=[^\w*]|$)/g, '$1<em>$2</em>');
  text = text.replace(/~~([^~]+)~~/g, '<del>$1</del>');

  // 6. Restore links & code spans
  text = text.replace(/\u0000LINK(\d+)\u0000/g, (_m, i: string) => linkTokens[Number(i)] || '');
  text = text.replace(/\u0000CODE(\d+)\u0000/g, (_m, i: string) => codeTokens[Number(i)] || '');
  return text;
}

export function renderMarkdown(raw: string, emptyText = ''): string {
  const normalized = raw.replace(/\u0000/g, '').replace(/\r\n?/g, '\n').trim();
  if (!normalized) {
    return emptyText ? `<p class="md-p">${escHtml(emptyText)}</p>` : '';
  }

  const lines = normalized.split('\n');
  const out: string[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    // Blank line
    if (!trimmed) {
      i++;
      continue;
    }

    // Fenced code block ```
    if (trimmed.startsWith('```')) {
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith('```')) {
        codeLines.push(lines[i]);
        i++;
      }
      if (i < lines.length) i++;
      out.push(`<pre class="md-pre"><code>${escHtml(codeLines.join('\n'))}</code></pre>`);
      continue;
    }

    // Horizontal rule
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      out.push('<hr class="md-hr">');
      i++;
      continue;
    }

    // Headings (# .. ####)
    const hMatch = trimmed.match(/^(#{1,4})\s+(.+)$/);
    if (hMatch) {
      const level = Math.min(3, hMatch[1].length);
      out.push(`<div class="md-h md-h${level}">${renderInline(hMatch[2].trim())}</div>`);
      i++;
      continue;
    }

    // Blockquote (> ...)
    if (trimmed.startsWith('>')) {
      const quoteLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        quoteLines.push(lines[i].trim().replace(/^>\s?/, ''));
        i++;
      }
      out.push(`<blockquote class="md-quote">${quoteLines.map(renderInline).join('<br>')}</blockquote>`);
      continue;
    }

    // Unordered list (-, *, +)
    if (/^[-*+]\s+/.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length) {
        const cur = lines[i];
        const m = cur.match(/^(\s*)[-*+]\s+(.+)$/);
        if (!m) break;
        const nested = m[1].length >= 2;
        items.push(`<li class="${nested ? 'md-li-sub' : ''}"><i aria-hidden="true"></i><span>${renderInline(m[2].trim())}</span></li>`);
        i++;
      }
      out.push(`<ul class="md-ul">${items.join('')}</ul>`);
      continue;
    }

    // Ordered list (1. 2. ...)
    if (/^\d+\.\s+/.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length) {
        const m = lines[i].trim().match(/^\d+\.\s+(.+)$/);
        if (!m) break;
        items.push(`<li>${renderInline(m[1].trim())}</li>`);
        i++;
      }
      out.push(`<ol class="md-ol">${items.join('')}</ol>`);
      continue;
    }

    // Paragraph (join consecutive plain lines until next block token)
    const para: string[] = [];
    while (i < lines.length) {
      const t = lines[i].trim();
      if (
        !t ||
        t.startsWith('```') ||
        t.startsWith('>') ||
        /^#{1,4}\s+/.test(t) ||
        /^[-*+]\s+/.test(t) ||
        /^\d+\.\s+/.test(t) ||
        /^(-{3,}|\*{3,}|_{3,})$/.test(t)
      ) {
        break;
      }
      para.push(t);
      i++;
    }
    out.push(`<p class="md-p">${para.map(renderInline).join('<br>')}</p>`);
  }

  return out.join('');
}
