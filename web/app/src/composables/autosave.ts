import { onBeforeUnmount, ref, watch, type Ref } from 'vue';
import { isEqual, cloneDeep } from 'lodash-es';
import { useToastStore } from '@/stores/toast';

export type SaveState = 'idle' | 'dirty' | 'saving' | 'saved' | 'error';

/** The fields that differ. Sending only these leaves alone what somebody else changed meanwhile. */
export function changedOnly<T extends object>(now: T, before: T): Partial<T> {
  return Object.fromEntries(Object.entries(now).filter(([key, value]) => !isEqual(value, before[key as keyof T]))) as Partial<T>;
}

/**
 * Debounced autosave. `data` is the editable object; `save` persists it and returns the server copy.
 * Changes made while a save is in flight trigger another save afterwards. `save` also gets the last
 * saved state, see `changedOnly`. `flush` saves at once and resolves when nothing is on its way.
 */
export function useAutoSave<T extends object>(data: Ref<T | null>, save: (value: T, before: T) => Promise<T | void>, opts: { delay?: number; readonly?: Ref<boolean> } = {}) {
  const toast = useToastStore();
  const state = ref<SaveState>('idle');
  const delay = opts.delay ?? 1000;
  let last: T | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let running: Promise<void> | null = null;
  /** The server gets something else than `last` at the moment. */
  let sending = false;
  let again = false;

  function markClean() {
    last = data.value ? cloneDeep(data.value) : null;
  }

  const isOpen = () => !!data.value && !!last && !isEqual(data.value, last);

  function flush(): Promise<void> {
    if (timer) clearTimeout(timer);
    timer = null;
    if (running) {
      again = true;
      return running;
    }
    if (isOpen()) return (running = run());
    // Taken back before it was sent.
    if (state.value === 'dirty') state.value = 'saved';
    return Promise.resolve();
  }
  async function run() {
    do {
      again = false;
      await send(data.value!, last!);
    } while (again && isOpen());
    running = null;
  }
  async function send(now: T, before: T) {
    state.value = 'saving';
    const snapshot = cloneDeep(now);
    sending = true;
    try {
      const result = await save(snapshot, before);
      last = cloneDeep(snapshot);
      if (result && data.value && isEqual(data.value, snapshot)) {
        // Adopt server-side values (timestamps etc.) without triggering another save.
        Object.assign(data.value as object, result as object);
        last = cloneDeep(data.value);
      }
      state.value = isOpen() ? 'dirty' : 'saved';
    } catch (e) {
      state.value = 'error';
      toast.error(e, 'Saving failed');
    } finally {
      sending = false;
    }
  }

  // Data that is there already is the saved state; otherwise the first change would be taken for it.
  markClean();
  watch(
    data,
    (v) => {
      if (!v) return;
      if (!last) {
        markClean();
        return;
      }
      if (opts.readonly?.value) return;
      if (!sending && isEqual(v, last)) return;
      state.value = 'dirty';
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => void flush(), delay);
    },
    { deep: true },
  );

  onBeforeUnmount(() => {
    void flush();
  });

  return { state, flush, markClean };
}
