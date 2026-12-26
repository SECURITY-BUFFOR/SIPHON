<template>
  <div class="page">
    <div class="page-header">
      <h1 class="ax-h1">People</h1>
      <v-spacer />
      <v-btn v-if="canChange" color="primary" prepend-icon="mdi-plus" @click="start">New list</v-btn>
    </div>
    <p class="ax-meta mb-4" style="max-width: 72ch">Who can get emails of a campaign. A person is known by the email address, also on several lists.</p>
    <v-table v-if="items?.length" class="ax-table">
      <thead><tr><th>List</th><th>People</th><th class="d-none d-sm-table-cell">Changed</th></tr></thead>
      <tbody>
        <tr v-for="l in items" :key="l.id" class="list-row" @click="open(l.id)">
          <td class="wrap"><router-link :to="{ name: 'list', params: { listId: l.id } }" @click.stop>{{ l.name }}</router-link></td>
          <td>{{ l.people.toLocaleString('en') }}</td>
          <td class="muted d-none d-sm-table-cell">{{ dateTime(l.updated) }}</td>
        </tr>
      </tbody>
    </v-table>
    <div v-else-if="items" class="ax-empty">
      <div>No lists yet.</div>
      <div v-if="canChange">Make one, then import people from a CSV file.</div>
      <div v-else>Only an operator of this company can make one.</div>
    </div>
    <v-progress-linear v-else indeterminate />
    <form-dialog v-model="creating" title="New list" button-text="Create" :busy="busy" @submit="create">
      <v-text-field v-model="name" label="Name" autofocus :error-messages="errors.name" />
    </form-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import { api } from '@/api/client';
import type { Company, PeopleList, PeopleListShort } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { dateTime } from '@/util/format';
import FormDialog from '@/components/FormDialog.vue';

const props = defineProps<{ company: Company }>();
const router = useRouter();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('name');
const items = ref<PeopleListShort[] | null>(null);
const creating = ref(false);
const name = ref('');
const url = `/api/v1/companies/${props.company.id}/lists`;
const canChange = computed(() => props.company.roles.includes('operator'));
const open = (listId: string) => router.push({ name: 'list', params: { listId } });

onMounted(async () => {
  try {
    items.value = await api<PeopleListShort[]>('GET', url);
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
  const made = await submit(() => api<PeopleList>('POST', url, { name: name.value }));
  if (made) await open(made.id);
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
</style>
