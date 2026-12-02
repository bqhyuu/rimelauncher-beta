/**
 * Crisp vector SVG flag emblems (24x17, rounded) - zero flag emojis so every
 * platform (especially Windows, which does not render emoji flags) displays
 * identical, sharp regional emblems.
 */

let clipSeq = 0;
const wrap = (inner: string, w = 22, h = 16): string => {
  const id = `fc${++clipSeq}`;
  return `<svg class="flag-ico" width="${w}" height="${h}" viewBox="0 0 24 17" aria-hidden="true" focusable="false"><clipPath id="${id}"><rect width="24" height="17" rx="3"/></clipPath><g clip-path="url(#${id})">${inner}</g><rect x="0.5" y="0.5" width="23" height="16" rx="2.6" fill="none" stroke="rgba(255,255,255,0.22)" stroke-width="0.9"/></svg>`;
};

const FLAG_BODY: Record<string, string> = {
  'en-US':
    '<rect width="24" height="17" fill="#fff"/>' +
    '<path fill="#c82838" d="M0 0h24v1.4H0zm0 2.6h24V4H0zm0 2.6h24v1.4H0zm0 2.6h24v1.4H0zm0 2.6h24v1.4H0zm0 2.6h24v1.4H0zm0 2.6h24V17H0z"/>' +
    '<rect width="10.5" height="9.2" fill="#1e3a7a"/>' +
    '<g fill="#fff"><circle cx="2.2" cy="2.1" r=".6"/><circle cx="5.2" cy="2.1" r=".6"/><circle cx="8.2" cy="2.1" r=".6"/><circle cx="3.7" cy="4.5" r=".6"/><circle cx="6.7" cy="4.5" r=".6"/><circle cx="2.2" cy="7" r=".6"/><circle cx="5.2" cy="7" r=".6"/><circle cx="8.2" cy="7" r=".6"/></g>',

  'en-GB':
    '<rect width="24" height="17" fill="#182f73"/>' +
    '<path stroke="#fff" stroke-width="3.2" d="M0 0l24 17M24 0L0 17"/>' +
    '<path stroke="#cf1f34" stroke-width="1.35" d="M0 0l24 17M24 0L0 17"/>' +
    '<path stroke="#fff" stroke-width="4.8" d="M12 0v17M0 8.5h24"/>' +
    '<path stroke="#cf1f34" stroke-width="2.7" d="M12 0v17M0 8.5h24"/>',

  vi:
    '<rect width="24" height="17" fill="#d9252c"/>' +
    '<polygon fill="#ffd633" points="12,3.4 13.35,7.4 17.6,7.4 14.15,9.9 15.45,13.9 12,11.4 8.55,13.9 9.85,9.9 6.4,7.4 10.65,7.4"/>',

  ja:
    '<rect width="24" height="17" fill="#f7f9fc"/>' +
    '<circle cx="12" cy="8.5" r="4.6" fill="#ce1e36"/>',

  ko:
    '<rect width="24" height="17" fill="#f7f9fc"/>' +
    '<circle cx="12" cy="8.5" r="4.2" fill="#194ca8"/>' +
    '<path d="M12 4.3a4.2 4.2 0 0 1 0 8.4a2.1 2.1 0 0 1 0-4.2a2.1 2.1 0 0 0 0-4.2z" fill="#d4263b"/>' +
    '<g stroke="#1b2230" stroke-width="1" stroke-linecap="round">' +
    '<path d="M4.2 5.4l2.4-2.2M5.4 6.6l2.4-2.2"/>' +
    '<path d="M16.2 4.4l2.4 2.2M17.4 3.2l2.4 2.2"/>' +
    '<path d="M4.2 11.6l2.4 2.2M5.4 10.4l2.4 2.2"/>' +
    '<path d="M16.2 12.6l2.4-2.2M17.4 13.8l2.4-2.2"/></g>',

  'zh-CN':
    '<rect width="24" height="17" fill="#d62323"/>' +
    '<polygon fill="#ffd633" points="5.6,2.8 6.4,5.2 8.9,5.2 6.9,6.6 7.6,9 5.6,7.5 3.6,9 4.3,6.6 2.3,5.2 4.8,5.2"/>' +
    '<g fill="#ffd633"><circle cx="10.8" cy="3.2" r=".75"/><circle cx="12.2" cy="5.1" r=".75"/><circle cx="12.2" cy="7.5" r=".75"/><circle cx="10.8" cy="9.4" r=".75"/></g>',

  es:
    '<rect width="24" height="17" fill="#c91f2f"/>' +
    '<rect y="4.2" width="24" height="8.6" fill="#f7c52a"/>' +
    '<rect x="5.4" y="6.2" width="3" height="4.4" rx=".8" fill="#c91f2f" opacity=".88"/>',

  fr:
    '<rect width="8" height="17" fill="#1b439b"/>' +
    '<rect x="8" width="8" height="17" fill="#f7f9fc"/>' +
    '<rect x="16" width="8" height="17" fill="#d72638"/>',

  de:
    '<rect width="24" height="5.7" fill="#181b20"/>' +
    '<rect y="5.7" width="24" height="5.7" fill="#d6262c"/>' +
    '<rect y="11.4" width="24" height="5.6" fill="#f5c627"/>',

  ru:
    '<rect width="24" height="5.7" fill="#f7f9fc"/>' +
    '<rect y="5.7" width="24" height="5.7" fill="#1d4db0"/>' +
    '<rect y="11.4" width="24" height="5.6" fill="#d42929"/>',

  'pt-BR':
    '<rect width="24" height="17" fill="#179447"/>' +
    '<polygon fill="#f7d12e" points="12,2.2 21.4,8.5 12,14.8 2.6,8.5"/>' +
    '<circle cx="12" cy="8.5" r="3.4" fill="#183b8c"/>' +
    '<path d="M9.1 7.9c1.9-.6 3.9-.3 5.8.8" fill="none" stroke="#fff" stroke-width="1" stroke-linecap="round"/>',

  'zh-TW':
    '<rect width="24" height="17" fill="#de2910"/>' +
    '<rect width="12" height="8.6" fill="#00297a"/>' +
    '<polygon fill="#fff" points="6,1.5 6.7,3.1 8.4,2.4 7.5,4 9.1,4.8 7.4,5.4 8.2,7 6.6,6.2 6,7.9 5.4,6.2 3.8,7 4.6,5.4 2.9,4.8 4.5,4 3.6,2.4 5.3,3.1"/>' +
    '<circle cx="6" cy="4.7" r="1.55" fill="#00297a"/>' +
    '<circle cx="6" cy="4.7" r="1.15" fill="#fff"/>',

  id:
    '<rect width="24" height="8.5" fill="#dc1f26"/>' +
    '<rect y="8.5" width="24" height="8.5" fill="#f7f9fc"/>',

  th:
    '<rect width="24" height="17" fill="#f7f9fc"/>' +
    '<rect width="24" height="2.8" fill="#cf1f2e"/>' +
    '<rect y="14.2" width="24" height="2.8" fill="#cf1f2e"/>' +
    '<rect y="5.6" width="24" height="5.8" fill="#1e2d67"/>',

  tr:
    '<rect width="24" height="17" fill="#e30a17"/>' +
    '<circle cx="9.6" cy="8.5" r="4.2" fill="#fff"/>' +
    '<circle cx="10.7" cy="8.5" r="3.35" fill="#e30a17"/>' +
    '<polygon fill="#fff" points="14.2,8.5 16.9,7.6 15.2,9.9 15.2,7.1 16.9,9.4"/>',

  pl:
    '<rect width="24" height="8.5" fill="#f7f9fc"/>' +
    '<rect y="8.5" width="24" height="8.5" fill="#dc143c"/>',

  it:
    '<rect width="8" height="17" fill="#009246"/>' +
    '<rect x="8" width="8" height="17" fill="#f7f9fc"/>' +
    '<rect x="16" width="8" height="17" fill="#ce2b37"/>',

  nl:
    '<rect width="24" height="5.7" fill="#ae1c28"/>' +
    '<rect y="5.7" width="24" height="5.7" fill="#f7f9fc"/>' +
    '<rect y="11.4" width="24" height="5.6" fill="#21468b"/>',

  uk:
    '<rect width="24" height="8.5" fill="#0057b7"/>' +
    '<rect y="8.5" width="24" height="8.5" fill="#ffd700"/>',

  sv:
    '<rect width="24" height="17" fill="#006aa7"/>' +
    '<rect x="6.8" width="3.2" height="17" fill="#fecc02"/>' +
    '<rect y="6.9" width="24" height="3.2" fill="#fecc02"/>',
};

export function flagSvg(lang: string, w = 22, h = 16): string {
  const body = FLAG_BODY[lang] || FLAG_BODY['en-US'];
  return wrap(body, w, h);
}
