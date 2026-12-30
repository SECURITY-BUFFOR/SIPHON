<template>
  <div class="page">
    <div class="page-header">
      <h1 class="ax-h1">Engagements</h1>
      <v-spacer />
      <v-btn v-if="canChange" color="primary" prepend-icon="mdi-plus" @click="start">New engagement</v-btn>
    </div>
    <v-table v-if="items?.length" class="ax-table">
      <thead><tr><th>Name</th><th>State</th><th class="d-none d-sm-table-cell">Days</th><th class="d-none d-md-table-cell">Domains</th></tr></thead>
      <tbody>
        <tr v-for="e in items" :key="e.id" class="list-row" @click="open(e.id)">
          <td class="wrap"><router-link :to="{ name: 'engagement', params: { engagementId: e.id } }" @click.stop>{{ e.name }}</router-link></td>
          <td><engagement-state :state="e.state" :missing="e.missing" :unconfirmed="e.unconfirmed_agents" /></td>
          <td class="d-none d-sm-table-cell">{{ e.starts_on && e.ends_on ? `${day(e.starts_on)} to ${day(e.ends_on)}` : '—' }}</td>
          <td class="muted wrap d-none d-md-table-cell">{{ e.domains.join(', ') || '—' }}</td>
        </tr>
      </tbody>
    </v-table>
    <div v-else-if="items" class="ax-empty">
      <div>No engagements yet.</div>
      <div v-if="!canChange">Only an operator of this company can create one. <router-link v-if="auth.manages(company.id)" :to="{ name: 'company-members' }">Give someone this role</router-link></div>
    </div>
    <v-progress-linear v-else indeterminate />
    <form-dialog v-model="creating" title="New engagement" button-text="Create" :busy="busy" @submit="create">
      <p class="ax-meta">One authorized test for this client. Scope, people and the signed file come next.</p>
      <v-text-field v-model="name" label="Name" autofocus :error-messages="errors.name" />
    </form-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import { api } from '@/api/client';
import type { Company, Engagement } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useAuthStore } from '@/stores/auth';
import { useToastStore } from '@/stores/toast';
import { day } from '@/util/format';
import EngagementState from '@/components/EngagementState.vue';
import FormDialog from '@/components/FormDialog.vue';

const props = defineProps<{ company: Company }>();
const router = useRouter();
const auth = useAuthStore();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('name');
const items = ref<Engagement[] | null>(null);
const creating = ref(false);
const name = ref('');
const url = `/api/v1/companies/${props.company.id}/engagements`;
const canChange = computed(() => props.company.roles.includes('operator'));
const open = (engagementId: string) => router.push({ name: 'engagement', params: { engagementId } });

onMounted(async () => {
  try {
    items.value = await api<Engagement[]>('GET', url);
  } catch (e) {
    toast.error(e);
  }
});
function start() {
  name.value = '';
  errors.value = {};
  creating.value = true;
}
async function create() {
  const made = await submit(() => api<Engagement>('POST', url, { name: name.value }));
  if (made) await open(made.id);
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
</style>
