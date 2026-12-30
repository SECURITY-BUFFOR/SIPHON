<template>
  <div class="page page-narrow">
    <div class="page-header"><h1 class="ax-h1">Members</h1></div>
    <ul class="ax-meta roles mb-4">
      <li><b>Managers</b> change the settings of the company, say who has which role, and see what viewers see.</li>
      <li><b>Operators</b> prepare and run engagements.</li>
      <li><b>Reviewers</b> see captured data, passwords too, and judge it.</li>
      <li><b>Viewers</b> see results with usernames and kept answers, never passwords.</li>
      <li>Everybody here can stop an engagement.</li>
    </ul>
    <v-autocomplete
      :model-value="null"
      :items="found"
      :loading="searching"
      label="Add a person"
      prepend-inner-icon="mdi-account-plus-outline"
      hint="Two letters of the name are enough."
      persistent-hint
      no-filter
      hide-no-data
      class="mb-4"
      @update:search="search"
      @update:model-value="add"
    />
    <v-table v-if="members?.length" class="ax-table">
      <thead><tr><th>Person</th><th>Roles</th></tr></thead>
      <tbody>
        <tr v-for="m in members" :key="m.user.id">
          <td class="wrap py-2">
            <div>{{ m.user.username }}</div>
            <div v-if="m.user.name && m.user.name !== m.user.username" class="ax-meta">{{ m.user.name }}</div>
            <div v-if="!m.roles.length" class="ax-meta">No access yet: choose a role.</div>
            <div v-if="m.roles.includes('reviewer') && m.user.is_mfa_enabled === false" class="note"><v-icon icon="mdi-alert-outline" size="16" /> needs a second factor</div>
          </td>
          <td class="py-1">
            <div class="boxes">
              <v-checkbox v-for="r in ROLES" :key="r.value" :model-value="m.roles.includes(r.value)" :label="r.title" density="compact" hide-details :disabled="saving === m.user.id || (r.value === 'manager' && cannotLeave(m))" @update:model-value="(on) => set(m, r.value, !!on)" />
            </div>
          </td>
        </tr>
      </tbody>
    </v-table>
    <div v-else-if="members" class="ax-empty">Nobody has a role in this company yet.</div>
    <v-progress-linear v-else indeterminate />
  </div>
</template>

<script setup lang="ts">
import { onMounted, ref } from 'vue';
import { debounce } from 'lodash-es';
import { api, qs } from '@/api/client';
import type { Company, CompanyMember, CompanyRole, UserShort } from '@/api/types';
import { useAuthStore } from '@/stores/auth';
import { useToastStore } from '@/stores/toast';

const ROLES: { value: CompanyRole; title: string }[] = [
  { value: 'manager', title: 'Manager' },
  { value: 'operator', title: 'Operator' },
  { value: 'reviewer', title: 'Reviewer' },
  { value: 'viewer', title: 'Viewer' },
];
const props = defineProps<{ company: Company }>();
const emit = defineEmits<{ changed: [company: Company] }>();
const auth = useAuthStore();
const toast = useToastStore();
const url = `/api/v1/companies/${props.company.id}/members`;
const members = ref<CompanyMember[] | null>(null);
const saving = ref<string | null>(null);
const searching = ref(false);
const found = ref<{ title: string; value: UserShort }[]>([]);

onMounted(async () => {
  try {
    members.value = await api<CompanyMember[]>('GET', url);
  } catch (e) {
    toast.error(e);
  }
});

const search = debounce(async (text: string) => {
  searching.value = true;
  try {
    const others = await api<UserShort[]>('GET', `${url}/find${qs({ search: text })}`);
    const here = new Set(members.value?.map((m) => m.user.id));
    found.value = others.filter((u) => !here.has(u.id)).map((u) => ({ title: u.name && u.name !== u.username ? `${u.username} (${u.name})` : u.username, value: u }));
  } catch (e) {
    toast.error(e);
  } finally {
    searching.value = false;
  }
}, 250);

/** Puts a person on the list; access starts with the first role. */
function add(user: UserShort | null) {
  if (user) members.value = [{ user, roles: [] }, ...(members.value ?? []).filter((m) => m.user.id !== user.id)];
}

const isMe = (m: CompanyMember) => m.user.id === auth.user?.id;
/** Somebody has to stay who looks after the company. */
const cannotLeave = (m: CompanyMember) => isMe(m) && !auth.can.admin && m.roles.includes('manager');

async function set(m: CompanyMember, role: CompanyRole, on: boolean) {
  saving.value = m.user.id;
  try {
    const roles = ROLES.map((r) => r.value).filter((r) => (r === role ? on : m.roles.includes(r)));
    Object.assign(m, await api<CompanyMember>('PUT', `${url}/${m.user.id}`, { roles }));
    if (isMe(m)) {
      await auth.refresh();
      emit('changed', { ...props.company, roles: m.roles });
    }
  } catch (e) {
    toast.error(e);
    m.roles = [...m.roles]; // shows the box as it was
  } finally {
    saving.value = null;
  }
}
</script>

<style scoped>
.roles { list-style: none; padding: 0; margin: 0; }
.wrap { overflow-wrap: anywhere; }
.note { font-size: 13px; color: rgb(var(--v-theme-warning)); }
.boxes { display: flex; flex-wrap: wrap; gap: 0 20px; }
.boxes > * { flex: none; }
</style>
