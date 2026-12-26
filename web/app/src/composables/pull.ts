import { onBeforeUnmount, reactive } from 'vue';

/** Something is pulled over the page with the mouse. Places are those of the screen. */
export type Pull = {
  over: (x: number, y: number) => void;
  drop: (x: number, y: number) => void;
  /** It was let go of without a place for it. */
  off: () => void;
};
/** What is pulled, beside the mouse. `held`: the button is down, so the page must not take the mouse for itself. */
export const pulled = reactive({ held: false, on: false, title: '', x: 0, y: 0 });

/** Whoever lets go of what was pulled did not click. */
function noClick() {
  const stop = (click: MouseEvent) => click.stopImmediatePropagation();
  window.addEventListener('click', stop, { capture: true, once: true });
  setTimeout(() => window.removeEventListener('click', stop, true));
}

export function usePull() {
  let end: (() => void) | null = null;
  /** For `pointerdown`: whoever only clicks pulls nothing. */
  function begin(e: PointerEvent, title: string, pull: Pull) {
    if (e.button || e.pointerType === 'touch') return;
    const target = e.currentTarget as HTMLElement;
    const { clientX: x, clientY: y, pointerId } = e;
    let given = false;
    const move = (now: PointerEvent) => {
      if (given) return;
      if (!pulled.on) {
        if (Math.hypot(now.clientX - x, now.clientY - y) <= 5) return;
        Object.assign(pulled, { on: true, title });
      }
      Object.assign(pulled, { x: now.clientX, y: now.clientY });
      pull.over(now.clientX, now.clientY);
    };
    const up = (now: PointerEvent) => {
      if (pulled.on || given) noClick();
      if (pulled.on) pull.drop(now.clientX, now.clientY);
      end?.();
    };
    /** Gives it up. The button is still down, so the mouse is kept until it is let go of. */
    const giveUp = () => {
      if (pulled.on) pull.off();
      pulled.on = false;
      given = true;
    };
    const cancel = () => {
      giveUp();
      end?.();
    };
    const key = (now: KeyboardEvent) => {
      if (!pulled.on) return;
      now.preventDefault();
      now.stopImmediatePropagation();
      if (now.key === 'Escape') giveUp();
    };
    end = () => {
      pulled.held = pulled.on = false;
      end = null;
      target.removeEventListener('pointermove', move);
      target.removeEventListener('pointerup', up);
      target.removeEventListener('pointercancel', cancel);
      window.removeEventListener('keydown', key, true);
    };
    // From here on, whatever the mouse is over.
    pulled.held = true;
    target.setPointerCapture(pointerId);
    target.addEventListener('pointermove', move);
    target.addEventListener('pointerup', up);
    target.addEventListener('pointercancel', cancel);
    window.addEventListener('keydown', key, true);
  }
  onBeforeUnmount(() => end?.());
  return begin;
}
