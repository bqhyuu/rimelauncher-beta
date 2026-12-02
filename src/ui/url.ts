const RASTER_DATA_URL_RE = /^data:image\/(png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=\s]+$/i;
const PNG_DATA_URL_RE = /^data:image\/png;base64,[A-Za-z0-9+/=\s]+$/i;

/**
 * Validate an image URL before placing it into `<img src="...">`.
 * When `allowHttp` is false (e.g. Minecraft server favicons), only base64 PNG data URIs are accepted.
 */
export function safeImgUrl(url: string | null | undefined, allowHttp = true): string {
  const s = (url ?? '').trim();
  if (!s) return '';
  if (!allowHttp) {
    return PNG_DATA_URL_RE.test(s) ? s : '';
  }
  if (RASTER_DATA_URL_RE.test(s)) return s;
  if (/^https?:\/\/[^\s"'<>`]+$/i.test(s)) return s;
  return '';
}

/**
 * Validate a custom wallpaper URL before embedding it inside CSS `url("...")`.
 * Allows only base64 raster data URIs with no quotes, parens, or whitespace.
 */
export function safeWallpaperUrl(url: string | null | undefined): string {
  const s = (url ?? '').trim();
  if (!s) return '';
  if (/^data:image\/(png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$/i.test(s)) {
    return s;
  }
  return '';
}
