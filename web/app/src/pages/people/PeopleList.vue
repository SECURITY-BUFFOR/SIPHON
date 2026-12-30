<template>
  <template v-if="list">
    <company-tabs :company-id="list.company.id" active="company-lists" />
    <list-page ref="shown" :title="list.name" :url="`${url}/people`">
      <template #actions>
        <v-btn variant="outlined" prepend-icon="mdi-download" :loading="saving" @click="save">Export</v-btn>
        <template v-if="canChange">
          <v-btn variant="outlined" prepend-icon="mdi-plus" @click="edit(null)">Add person</v-btn>
          <v-btn color="primary" prepend-icon="mdi-upload" @click="importing = true">Import</v-btn>
          <action-menu label="More about this list" :actions="WHOLE" />
        </template>
      </template>
      <template #default="{ items }">
        <v-table v-if="items.length" class="ax-table">
          <caption class="sr-only">People</caption>
          <thead><tr><th>Name</th><th class="d-none d-sm-table-cell">Email address</th><th class="d-none d-md-table-cell">Department</th><th class="d-none d-lg-table-cell">Position</th><th v-if="canChange"><span class="sr-only">Actions</span></th></tr></thead>
          <tbody>
            <tr v-for="p in items as Person[]" :key="p.id">
              <td class="wrap">{{ `${p.first_name} ${p.last_name}`.trim() || '—' }}<div class="muted d-sm-none">{{ p.email }}</div></td>
              <td class="wrap d-none d-sm-table-cell">{{ p.email }}</td>
              <td class="wrap d-none d-md-table-cell">{{ p.department || '—' }}</td>
              <td class="wrap d-none d-lg-table-cell">{{ p.position || '—' }}</td>
              <td v-if="canChange" class="text-right text-no-wrap">
                <v-btn icon="mdi-pencil-outline" variant="text" size="small" :aria-label="`Change ${p.email}`" @click="edit(p)" />
                <confirm-dialog title="Take off the list?" :text="`${p.email} is taken off this list.`" button-text="Take off" :action="() => takeOff(p)">
                  <template #activator="{ props: a }"><v-btn v-bind="a" icon="mdi-close" variant="text" size="small" :aria-label="`Take ${p.email} off the list`" /></template>
                </confirm-dialog>
              </td>
            </tr>
          </tbody>
        </v-table>
      </template>
      <template #empty>Nobody is on this list yet.</template>
    </list-page>
    <import-people v-model="importing" :url="url" @imported="refresh" />
    <person-form v-model="editing" :url="url" :person="current" @saved="refresh" />
    <form-dialog v-model="naming" title="Rename list" :busy="busy" @submit="rename">
      <v-text-field v-model="name" label="Name" autofocus :error-messages="errors.name" />
    </form-dialog>
    <form-dialog v-model="deleting" title="Delete list?" button-text="Delete" color="error" :busy="busy" @submit="remove">
      <p>“{{ list.name }}” is removed, and so is everybody who is on no other list.</p>
    </form-dialog>
  </template>
  <v-progress-linear v-else indeterminate />
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { api, apiBlob, download } from '@/api/client';
import type { PeopleList, Person } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useSubmit } from '@/composables/submit';
import { useBreadcrumbs } from '@/stores/appbar';
import { useToastStore } from '@/stores/toast';
import { separator } from '@/util/people';
import ActionMenu, { type Action } from '@/components/ActionMenu.vue';
import CompanyTabs from '@/components/CompanyTabs.vue';
import ConfirmDialog from '@/components/ConfirmDialog.vue';
import FormDialog from '@/components/FormDialog.vue';
import ImportPeople from '@/components/ImportPeople.vue';
import ListPage from '@/components/ListPage.vue';
import PersonForm from '@/components/PersonForm.vue';

const route = useRoute();
const router = useRouter();
const toast = useToastStore();
const loadError = useLoadError();
const { busy, errors, submit } = useSubmit('name');
const list = ref<PeopleList | null>(null);
const shown = ref<{ reload: () => Promise<void> } | null>(null);
/** The person in the form; `null` for a new one. */
const current = ref<Person | null>(null);
const [importing, editing, naming, deleting] = [ref(false), ref(false), ref(false), ref(false)];
const name = ref('');
const saving = ref(false);
const url = `/api/v1/lists/${encodeURIComponent(String(route.params.listId))}`;
const canChange = computed(() => !!list.value?.company.roles.includes('operator'));
const overview = () => ({ name: 'company-lists', params: { companyId: list.value?.company.id } });
useBreadcrumbs(() => (list.value ? [{ title: 'Companies', to: { name: 'companies' } }, { title: list.value.company.name, to: overview() }, { title: list.value.name }] : null));

onMounted(async () => {
  try {
    list.value = await api<PeopleList>('GET', url);
  } catch (e) {
    loadError(e);
  }
});
/** A file that can be imported again. */
async function save() {
  saving.value = true;
  try {
    const { blob, filename } = await apiBlob('POST', `${url}/export`, { separator: separator() });
    download(blob, filename ?? 'people.csv');
  } catch (e) {
    toast.error(e);
  } finally {
    saving.value = false;
  }
}
const refresh = () => shown.value?.reload();
function edit(person: Person | null) {
  current.value = person;
  editing.value = true;
}
async function takeOff(person: Person) {
  try {
    await api('DELETE', `${url}/people/${person.id}`);
  } catch (e) {
    toast.error(e);
  }
  await refresh();
}
function startNaming() {
  name.value = list.value?.name ?? '';
  errors.value = {};
  naming.value = true;
}
const WHOLE: Action[] = [
  { title: 'Rename', icon: 'mdi-pencil-outline', run: startNaming },
  { title: 'Delete', icon: 'mdi-delete-outline', run: () => (deleting.value = true) },
];
async function rename() {
  const now = await submit(() => api<PeopleList>('PATCH', url, { name: name.value }));
  if (!now) return;
  list.value = now;
  naming.value = false;
}
async function remove() {
  const gone = await submit(() => api('DELETE', url).then(() => true));
  if (gone) await router.push(overview());
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
</style>
