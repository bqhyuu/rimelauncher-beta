/**
 * Viewport readout - reports logical window dimensions and aspect ratio for Settings.
 */
import { getCurrentWindow } from '@tauri-apps/api/window';

const hasTauri = typeof (window as any).__TAURI_INTERNALS__ !== 'undefined';

let logical: { w: number; h: number } | null = null;

export async function refreshViewport(): Promise<void> {
  if (!hasTauri) {
    logical = null;
    return;
  }
  try {
    const win = getCurrentWindow();
    const [size, sf] = await Promise.all([win.innerSize(), win.scaleFactor()]);
    if (size && size.width > 0 && size.height > 0 && sf > 0) {
      logical = { w: Math.round(size.width / sf), h: Math.round(size.height / sf) };
    }
  } catch {
    logical = null;
  }
}

/** Window size in CSS pixels. */
export function baseViewport(): { w: number; h: number } {
  if (logical) return { ...logical };
  return {
    w: Math.round(window.innerWidth),
    h: Math.round(window.innerHeight),
  };
}

export function scaleReadout(): { size: string; aspect: string } {
  const { w, h } = baseViewport();
  const a = w / Math.max(1, h);
  const kind =
    a >= 2.1 ? 'ultra-wide' : a >= 1.7 ? 'wide' : a >= 1.3 ? 'standard' : a >= 1.1 ? 'square' : 'tall';
  return { size: `${w}×${h}`, aspect: `${a.toFixed(2)}:1 ${kind}` };
}
