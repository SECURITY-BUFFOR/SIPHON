import { useRoute, useRouter } from 'vue-router';
import { useAuthStore } from '@/stores/auth';
import { useToastStore } from '@/stores/toast';

/** Switches administrator mode on, after a sign-in if the last one was long ago. */
export function useAdminMode() {
  const auth = useAuthStore();
  const toast = useToastStore();
  const route = useRoute();
  const router = useRouter();
  return async () => {
    try {
      if (await auth.enableAdmin()) toast.success('Administrator mode is on');
      else await router.push({ name: 'reauth', query: { redirect: route.fullPath, then: 'admin' } });
    } catch (e) {
      toast.error(e);
    }
  };
}
