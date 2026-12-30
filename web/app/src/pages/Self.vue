<template>
  <div class="page page-narrow">
    <div class="d-flex align-center flex-wrap mb-4" style="gap: 8px">
      <h1 class="ax-h1">Profile</h1>
      <v-spacer />
      <save-state :state="save.state.value" />
      <v-btn variant="outlined" size="small" prepend-icon="mdi-shield-lock" :to="{ name: 'security' }">Security</v-btn>
    </div>
    <sign-in-details v-if="form" />
    <user-form v-if="form" :form="form" can-edit :can-edit-roles="false" :show-roles="false" hide-sign-in />
    <v-card v-if="auth.user" class="pa-4">
      <div class="text-subtitle-1 mb-2">Roles</div>
      <v-table v-if="roles.length" density="compact">
        <tbody>
          <tr v-for="r in roles" :key="r.where"><td>{{ r.where }}</td><td class="muted">{{ r.what }}</td></tr>
        </tbody>
      </v-table>
      <div v-else class="muted text-body-2">None yet. Administrators and managers give you access to companies.</div>
    </v-card>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { api } from '@/api/client';
import type { User } from '@/api/types';
import { useAuthStore } from '@/stores/auth';
import { changedOnly, useAutoSave } from '@/composables/autosave';
import SaveState from '@/components/SaveState.vue';
import SignInDetails from '@/components/SignInDetails.vue';
import UserForm from '@/components/UserForm.vue';

type Form = Partial<User> & Record<string, unknown>;
const auth = useAuthStore();
const form = ref<Form | null>(null);
const KEYS: (keyof User)[] = ['phone', 'mobile', 'title_before', 'first_name', 'middle_name', 'last_name', 'title_after'];
const pick = (u: User): Form => Object.fromEntries(KEYS.map((k) => [k, u[k]])) as Form;
watch(() => auth.user?.id, () => { if (auth.user) form.value = pick(auth.user); }, { immediate: true });
const roles = computed(() => {
  const all = [auth.can.superuser && 'administrator', auth.can.manager && 'manager', auth.can.libraryEditor && 'library editor'].filter(Boolean);
  return [...(all.length ? [{ where: 'SIPHON', what: all.join(', ') }] : []), ...(auth.user?.companies ?? []).map((c) => ({ where: c.name, what: c.roles.join(', ') }))];
});
const save = useAutoSave(form, async (f, before) => {
  const u = await api<User>('PATCH', '/api/v1/users/self', changedOnly(f, before));
  auth.user = { ...auth.user, ...u };
  return pick(u);
});
</script>
