import { ref } from 'vue';
import { ApiError } from '@/api/client';
import { useToastStore } from '@/stores/toast';

/**
 * Sends a form. What is wrong with one of `fields` lands in `errors`, to be shown there; everything
 * else is shown as a message. Resolves to `undefined` when it did not succeed.
 */
export function useSubmit(...fields: string[]) {
  const toast = useToastStore();
  const busy = ref(false);
  const errors = ref<Record<string, string[]>>({});
  async function submit<T>(send: () => Promise<T>): Promise<T | undefined> {
    busy.value = true;
    errors.value = {};
    try {
      return await send();
    } catch (e) {
      const data = e instanceof ApiError && e.status === 400 ? (e.data as Record<string, string[]>) : {};
      errors.value = Object.fromEntries(Object.entries(data ?? {}).filter(([k, v]) => fields.includes(k) && Array.isArray(v)));
      if (Object.keys(errors.value).length < Math.max(1, Object.keys(data ?? {}).length)) toast.error(e);
      return undefined;
    } finally {
      busy.value = false;
    }
  }
  return { busy, errors, submit };
}
