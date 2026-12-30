import { useRoute, useRouter } from 'vue-router';
import { useAuthStore } from '@/stores/auth';
import { useToastStore } from '@/stores/toast';

/** Pages that show nothing to anybody else. */
const FOR_ADMINISTRATORS = /^\/(admin|settings|users(?!\/self))(\/|$)/;

export function useAdminMode() {
  const auth = useAuthStore();
  const toast = useToastStore();
  const route = useRoute();
  const router = useRouter();
  return {
    /** After a sign-in if the last one was long ago. */
    async switchOn() {
      try {
        if (await auth.enableAdmin()) toast.success('Administrator mode is on');
        else await router.push({ name: 'reauth', query: { redirect: route.fullPath, then: 'admin' } });
      } catch (e) {
        toast.error(e);
      }
    },
    async switchOff() {
      try {
        await auth.disableAdmin();
        const company = String(route.params.companyId ?? '');
        const gone = company && !auth.user?.companies?.some((c) => c.id === company);
        if (gone || FOR_ADMINISTRATORS.test(route.path)) await router.push({ name: 'companies' });
      } catch (e) {
        toast.error(e);
      }
    },
  };
}
