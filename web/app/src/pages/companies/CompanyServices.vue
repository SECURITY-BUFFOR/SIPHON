<template>
  <div class="page">
    <div class="page-header">
      <h1 class="ax-h1">Services</h1>
      <v-spacer />
      <v-btn v-if="canChange" color="primary" prepend-icon="mdi-plus" @click="start(null)">New service</v-btn>
    </div>
    <p class="ax-meta mb-4" style="max-width: 72ch">What a campaign can imitate for this client. How usernames and passwords look there helps to tell real ones from made-up ones in the review.</p>
    <v-table v-if="items?.length" class="ax-table">
      <thead><tr><th>Name</th><th class="d-none d-sm-table-cell">Type</th><th>Usernames</th><th class="d-none d-sm-table-cell">Shortest password</th><th v-if="canChange"><span class="sr-only">Actions</span></th></tr></thead>
      <tbody>
        <tr v-for="s in items" :key="s.id">
          <td class="wrap">{{ s.name }}</td>
          <td class="d-none d-sm-table-cell">{{ kindName(s.kind) }}</td>
          <td class="mono wrap">{{ s.username_pattern || '—' }}</td>
          <td class="d-none d-sm-table-cell">{{ s.min_password_length ? `${s.min_password_length} characters` : '—' }}</td>
          <td v-if="canChange" class="text-right text-no-wrap">
            <v-btn icon="mdi-pencil-outline" variant="text" size="small" :aria-label="`Change ${s.name}`" @click="start(s)" />
            <confirm-dialog title="Delete service?" :text="`${s.name} is removed from this company.`" button-text="Delete" :action="() => remove(s)">
              <template #activator="{ props: p }"><v-btn v-bind="p" icon="mdi-delete-outline" variant="text" size="small" :aria-label="`Delete ${s.name}`" /></template>
            </confirm-dialog>
          </td>
        </tr>
      </tbody>
    </v-table>
    <div v-else-if="items" class="ax-empty">
      <div>No services yet.</div>
      <div v-if="!canChange">Only an operator of this company can add some.</div>
    </div>
    <v-progress-linear v-else indeterminate />
    <form-dialog v-model="editing" :title="current ? 'Change service' : 'New service'" :button-text="current ? 'Save' : 'Create'" :busy="busy" @submit="save">
      <v-text-field v-model="form.name" label="Name" autofocus :error-messages="errors.name" />
      <v-select v-model="form.kind" label="Type" :items="KINDS" :error-messages="errors.kind" />
      <v-text-field v-model="form.username_pattern" label="Username pattern" hint="Such as {f}.{last} for a.kowalska. Possible: {first}, {last}, {f}, {l}, {email}, {local}. Can stay empty." persistent-hint :error-messages="errors.username_pattern" />
      <v-text-field v-model="form.min_password_length" label="Shortest password" type="number" min="1" max="128" hint="Number of characters the service asks for. Can stay empty." persistent-hint :error-messages="errors.min_password_length" />
    </form-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { api } from '@/api/client';
import type { Company, Service } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { kindName, KINDS } from '@/util/services';
import ConfirmDialog from '@/components/ConfirmDialog.vue';
import FormDialog from '@/components/FormDialog.vue';

const props = defineProps<{ company: Company }>();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('name', 'kind', 'username_pattern', 'min_password_length');
const items = ref<Service[] | null>(null);
const editing = ref(false);
/** The service in the form; `null` for a new one. */
const current = ref<Service | null>(null);
const form = ref({ name: '', kind: 'vpn', username_pattern: '', min_password_length: '' });
const url = `/api/v1/companies/${props.company.id}/services`;
const canChange = computed(() => props.company.roles.includes('operator'));

async function load() {
  try {
    items.value = await api<Service[]>('GET', url);
  } catch (e) {
    toast.error(e);
  }
}
onMounted(load);
function start(s: Service | null) {
  current.value = s;
  form.value = { name: s?.name ?? '', kind: s?.kind ?? 'vpn', username_pattern: s?.username_pattern ?? '', min_password_length: String(s?.min_password_length ?? '') };
  errors.value = {};
  editing.value = true;
}
async function save() {
  const length = String(form.value.min_password_length ?? '').trim();
  const body = { ...form.value, min_password_length: length ? Number(length) : null };
  const saved = await submit(() => (current.value ? api<Service>('PATCH', `${url}/${current.value.id}`, body) : api<Service>('POST', url, body)));
  if (!saved) return;
  editing.value = false;
  await load();
}
async function remove(s: Service) {
  try {
    await api('DELETE', `${url}/${s.id}`);
  } catch (e) {
    toast.error(e);
  }
  await load();
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
</style>
