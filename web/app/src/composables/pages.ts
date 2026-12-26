import { ref, type Ref } from 'vue';
import { api, qs, type Page } from '@/api/client';
import { useToastStore } from '@/stores/toast';

type Params = Record<string, string | string[] | boolean | undefined>;

/** A list that comes in pages, and more of it on demand. */
export function usePages<T>(url: () => string, params: () => Params) {
  const toast = useToastStore();
  const items = ref([]) as Ref<T[]>;
  const next = ref<string | null>(null);
  const loading = ref(false);
  const loadingMore = ref(false);
  let turn = 0;
  let pages = 1;

  /** An answer to what was asked before must not replace the newest one. */
  async function read() {
    const mine = ++turn;
    const page = await api<Page<T>>('GET', url() + qs(params()));
    if (mine !== turn) return;
    items.value = page.results;
    next.value = page.next;
    pages = 1;
  }
  async function reload() {
    loading.value = true;
    try {
      await read();
    } catch (e) {
      toast.error(e);
    } finally {
      loading.value = false;
    }
  }
  /** Without a word, and only while nobody reads further down. */
  const refresh = async () => (pages === 1 ? read() : undefined);
  async function loadMore() {
    if (!next.value) return;
    const mine = turn;
    loadingMore.value = true;
    try {
      const page = await api<Page<T>>('GET', next.value.replace(/^https?:\/\/[^/]+/, ''));
      if (mine !== turn) return;
      items.value.push(...page.results);
      next.value = page.next;
      pages++;
    } catch (e) {
      toast.error(e);
    } finally {
      loadingMore.value = false;
    }
  }
  return { items, next, loading, loadingMore, reload, refresh, loadMore };
}
