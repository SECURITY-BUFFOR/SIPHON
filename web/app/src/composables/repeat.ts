import { onBeforeUnmount } from 'vue';

/**
 * Does `work` again and again while the page is visible: `wait()` milliseconds after it ended last.
 * `wait` is asked every second, so it can get shorter as soon as something is expected.
 *
 * The answer makes it rest, for example while what the page shows is being deleted, and gives the
 * way to go on.
 */
export function useRepeat(work: () => Promise<unknown>, wait: () => number): () => () => void {
  let last = Date.now();
  let busy = false;
  let resting = false;
  const timer = window.setInterval(async () => {
    if (busy || resting || document.visibilityState !== 'visible' || Date.now() - last < wait()) return;
    busy = true;
    // What fails now is tried again soon: the server may be restarting.
    await work().catch(() => undefined);
    busy = false;
    last = Date.now();
  }, 1000);
  onBeforeUnmount(() => window.clearInterval(timer));
  return () => {
    resting = true;
    return () => (resting = false);
  };
}
