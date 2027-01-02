// Gear hover tooltip: the shared popup state and the
// `gearTip` action (Bruno, Jan 1, 2027). Every gear surface —
// Build slot grid, Build weapon progression, Finder item
// tiles (collapsed and expanded), Finder drop cells —
// attaches the same action with a getter for its tip model
// (geartip.ts); the single GearTipHost mounted at the app
// root renders whatever was last published, so there is one
// popup, one delay, and one behaviour everywhere.
//
// Behaviour contract: the tip appears only after the cursor
// (or keyboard focus) settles for GEAR_TIP_DELAY_MS, and it
// disappears on leave, on any scroll, on mousedown, on
// window blur/resize, and on Escape. The host renders it
// with pointer-events: none, so it can never steal a hover
// or block a click — the click behaviours underneath
// (selection, Item -> Monster, drop -> item) are untouched.

import type { Action } from 'svelte/action';
import { GEAR_TIP_DELAY_MS, type GearTipModel, type TipAnchor } from './geartip';

export const gearTipState = $state<{ model: GearTipModel | null; anchor: TipAnchor | null }>({
  model: null,
  anchor: null,
});

let owner: object | null = null;

export function hideGearTip(): void {
  gearTipState.model = null;
  gearTipState.anchor = null;
  owner = null;
}

let globalsArmed = false;
function armGlobals(): void {
  if (globalsArmed || typeof window === 'undefined') return;
  globalsArmed = true;
  // Capture phase: scroll events do not bubble, but a
  // capture listener on window still sees every nested
  // scroller — a tip anchored to a scrolled-away element
  // must never linger.
  window.addEventListener('scroll', hideGearTip, true);
  window.addEventListener('resize', hideGearTip);
  window.addEventListener('blur', hideGearTip);
  document.addEventListener('mousedown', hideGearTip, true);
  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') hideGearTip();
  });
}

/** Attach the shared gear hover tip to an element. The
 *  parameter is a GETTER for the element's current tip model
 *  (null = no tip), read at show time so a re-rendered grid
 *  cell never shows a stale model. */
export const gearTip: Action<HTMLElement, () => GearTipModel | null> = (node, getModel) => {
  armGlobals();
  const token = {};
  let getter = getModel;
  let timer: ReturnType<typeof setTimeout> | null = null;

  const cancel = () => {
    if (timer) { clearTimeout(timer); timer = null; }
  };
  const hide = () => {
    cancel();
    if (owner === token) hideGearTip();
  };
  const schedule = () => {
    cancel();
    timer = setTimeout(() => {
      timer = null;
      const model = getter();
      if (!model) return;
      const r = node.getBoundingClientRect();
      owner = token;
      gearTipState.anchor = { top: r.top, left: r.left, width: r.width, height: r.height };
      gearTipState.model = model;
    }, GEAR_TIP_DELAY_MS);
  };

  node.addEventListener('mouseenter', schedule);
  node.addEventListener('mouseleave', hide);
  node.addEventListener('focus', schedule);
  node.addEventListener('blur', hide);
  return {
    update(next) {
      getter = next;
      // A visible tip owned by this element follows its new
      // model; if the element no longer carries one, close.
      if (owner === token) {
        const model = getter();
        if (model) gearTipState.model = model;
        else hideGearTip();
      }
    },
    destroy() {
      node.removeEventListener('mouseenter', schedule);
      node.removeEventListener('mouseleave', hide);
      node.removeEventListener('focus', schedule);
      node.removeEventListener('blur', hide);
      hide();
    },
  };
};
