// Guide open/close window sizing (change note 8, Dec 30,
// 2026): like the Python app, the window follows the guide —
// opening the guide widens the window by the guide's width,
// closing it shrinks the window back by the same amount, so a
// closed guide leaves the window at tracker-column width with
// no empty space on the right.
//
// The maths is a contribution delta, never an absolute size:
// whatever width Bruno has given the window by hand is kept —
// open adds the guide's contribution, close removes exactly
// that contribution, and manual resizes in between survive
// (only the guide's slice is added/removed). Height is never
// touched. This is deliberately separate from Finder Expand,
// which must NEVER resize the window (change note 4).
//
// The pure functions are unit tested; the Tauri adapter at the
// bottom applies them through the window API and is a no-op in
// the web preview.

/** Width the guide section contributes, logical px. The
 *  with-guide design width is 1180 and the tracker-only width
 *  ~460, so the guide's slice is ~720. */
export const GUIDE_WIDTH = 720;

/** Never shrink below the tracker column (420) plus frame. */
export const MIN_TRACKER_WIDTH = 440;

export function guideOpenWidth(currentWidth: number, guideWidth: number, screenWidth?: number): number {
  const target = currentWidth + guideWidth;
  return screenWidth ? Math.min(target, Math.max(currentWidth, screenWidth - 8)) : target;
}

export function guideCloseWidth(currentWidth: number, guideWidth: number): number {
  return Math.max(MIN_TRACKER_WIDTH, currentWidth - guideWidth);
}

// ---------------------------------------------------------------------------
// Tauri adapter (window.__TAURI__.window). Sizes cross the
// bridge in logical pixels: physical values are divided by the
// scale factor. A maximized window is left alone — resizing it
// would fight the user's own window management.
// ---------------------------------------------------------------------------

interface TauriWindowHandle {
  outerSize(): Promise<{ width: number; height: number }>;
  scaleFactor(): Promise<number>;
  setSize(size: unknown): Promise<void>;
  isMaximized(): Promise<boolean>;
}
interface TauriWindowApi {
  getCurrentWindow(): TauriWindowHandle;
  LogicalSize: new (width: number, height: number) => unknown;
  currentMonitor(): Promise<{ size: { width: number; height: number } } | null>;
}

function windowApi(): TauriWindowApi | null {
  const t = (window as unknown as { __TAURI__?: { window?: TauriWindowApi } }).__TAURI__;
  return t?.window ?? null;
}

let applying = false;

/** Apply one guide open/close transition to the window width.
 *  `open` is the NEW guide state. No-op outside Tauri, while a
 *  previous apply is in flight, or when maximized. */
export async function applyGuideWindow(open: boolean): Promise<void> {
  const api = windowApi();
  if (!api || applying) return;
  applying = true;
  try {
    const win = api.getCurrentWindow();
    if (await win.isMaximized()) return;
    const [size, scale, monitor] = await Promise.all([
      win.outerSize(), win.scaleFactor(), api.currentMonitor(),
    ]);
    const s = scale || 1;
    const width = Math.round(size.width / s);
    const height = Math.round(size.height / s);
    const screenWidth = monitor ? Math.round(monitor.size.width / s) : undefined;
    const target = open
      ? guideOpenWidth(width, GUIDE_WIDTH, screenWidth)
      : guideCloseWidth(width, GUIDE_WIDTH);
    if (target !== width) {
      await win.setSize(new api.LogicalSize(target, height));
    }
  } catch { /* window gone or API unavailable: leave geometry alone */ } finally {
    applying = false;
  }
}
