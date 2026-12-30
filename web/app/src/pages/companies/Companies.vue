<template>
  <list-page title="Companies" url="/api/v1/companies">
    <template v-if="auth.can.createCompanies" #actions>
      <v-btn color="primary" prepend-icon="mdi-plus" @click="start">New company</v-btn>
    </template>
    <template #default="{ items }">
      <v-table v-if="items.length" class="ax-table">
        <thead><tr><th>Name</th><th>Engagements</th><th class="d-none d-sm-table-cell">Your roles</th></tr></thead>
        <tbody>
          <tr v-for="c in items as Row[]" :key="c.id" class="list-row" @click="open(c.id)">
            <td>
              <span class="name">
                <company-logo :company="c" />
                <router-link :to="{ name: 'company-engagements', params: { companyId: c.id } }" @click.stop>{{ c.name }}</router-link>
              </span>
            </td>
            <td>
              <engagement-state v-if="c.running_engagements" state="running">{{ c.running_engagements }} running</engagement-state>
              <span v-else class="muted">None running</span>
            </td>
            <td class="muted d-none d-sm-table-cell">{{ c.roles.join(', ') || '—' }}</td>
          </tr>
        </tbody>
      </v-table>
    </template>
    <template #empty>{{ auth.can.createCompanies ? 'No companies yet. Create one for each client.' : 'No companies yet. An administrator or a manager gives you access to companies.' }}</template>
  </list-page>
  <form-dialog v-model="creating" title="New company" button-text="Create" :busy="busy" @submit="create">
    <v-text-field v-model="form.name" label="Name" autofocus :error-messages="errors.name" />
    <time-zone-field v-model="form.time_zone" :error-messages="errors.time_zone" />
  </form-dialog>
</template>

<script setup lang="ts">
import { ref } from 'vue';
import { useRouter } from 'vue-router';
import { api } from '@/api/client';
import type { Company } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useAuthStore } from '@/stores/auth';
import CompanyLogo from '@/components/CompanyLogo.vue';
import EngagementState from '@/components/EngagementState.vue';
import FormDialog from '@/components/FormDialog.vue';
import ListPage from '@/components/ListPage.vue';
import TimeZoneField from '@/components/TimeZoneField.vue';

type Row = Company & { running_engagements: number };
const router = useRouter();
const auth = useAuthStore();
const { busy, errors, submit } = useSubmit('name', 'time_zone');
const creating = ref(false);
const form = ref({ name: '', time_zone: '' });
const open = (companyId: string) => router.push({ name: 'company-engagements', params: { companyId } });

function start() {
  form.value = { name: '', time_zone: Intl.DateTimeFormat().resolvedOptions().timeZone };
  errors.value = {};
  creating.value = true;
}
async function create() {
  const company = await submit(() => api<Company>('POST', '/api/v1/companies', form.value));
  if (!company) return;
  await auth.refresh(); // whoever creates it may have a role in it now
  await router.push({ name: 'company-settings', params: { companyId: company.id } });
}
</script>

<style scoped>
.name { display: flex; align-items: center; gap: 10px; overflow-wrap: anywhere; }
</style>
