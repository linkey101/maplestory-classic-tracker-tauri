// Thin wrappers over the Tauri global bridge (window.__TAURI__),
// so components never touch the global directly and the web preview
// can feature-detect cleanly. No @tauri-apps/api dependency: the
// shell enables the global bridge, exactly as the vanilla prototype
// did.

interface TauriGlobal {
  core?: { invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> };
  event?: { listen: (event: string, handler: (e: { payload: unknown }) => void) => Promise<() => void> };
}

function bridge(): TauriGlobal | undefined {
  return (window as unknown as { __TAURI__?: TauriGlobal }).__TAURI__;
}

export function inTauri(): boolean {
  return Boolean(bridge()?.core?.invoke);
}

export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const b = bridge();
  if (!b?.core?.invoke) throw new Error('Tauri bridge unavailable');
  return b.core.invoke(cmd, args) as Promise<T>;
}

export async function listen<T>(event: string, handler: (payload: T) => void): Promise<() => void> {
  const b = bridge();
  if (!b?.event?.listen) throw new Error('Tauri event bridge unavailable');
  return b.event.listen(event, e => handler(e.payload as T));
}
