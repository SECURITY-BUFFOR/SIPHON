import { useRoute, useRouter } from 'vue-router';
import { ApiError } from '@/api/client';
import { useToastStore } from '@/stores/toast';

/** Shows a failed load: "Page not found" at the same address for a 404, otherwise a message. */
export function useLoadError() {
  const route = useRoute();
  const router = useRouter();
  const toast = useToastStore();
  return (e: unknown) => {
    if (e instanceof ApiError && e.status === 404) void router.replace({ name: 'notfound', params: { pathMatch: route.path.slice(1).split('/') }, query: route.query });
    else toast.error(e);
  };
}
