<template>
  <div class="page">
    <div class="page-header">
      <h1 class="ax-h1">Scenarios</h1>
      <v-spacer />
      <action-menu v-if="canChange" label="New scenario" :actions="ADD">
        <template #default="{ props: p }"><v-btn v-bind="p" color="primary" prepend-icon="mdi-plus">New scenario</v-btn></template>
      </action-menu>
    </div>
    <div v-if="items?.length" class="filters">
      <v-text-field v-model="search" label="Search" prepend-inner-icon="mdi-magnify" clearable hide-details />
      <tag-filter v-if="tags.length || items.some((s) => s.tags.length)" v-model="tags" :scenarios="items" />
    </div>
    <v-table v-if="shown.length" class="ax-table">
      <thead><tr><th>Name</th><th class="d-none d-sm-table-cell">Pages</th><th>State</th><th class="d-none d-md-table-cell">Changed</th></tr></thead>
      <tbody>
        <tr v-for="s in shown" :key="s.id" class="list-row" @click="open(s.id)">
          <td class="wrap py-2">
            <router-link :to="{ name: 'scenario', params: { scenarioId: s.id } }" @click.stop>{{ s.name }}</router-link>
            <tag-list :tags="s.tags" :chosen="tags" class="mt-1" @toggle="(tag) => (tags = toggled(tags, tag))" />
          </td>
          <td class="muted wrap d-none d-sm-table-cell">{{ s.pages.join(', ') || '—' }}</td>
          <td>{{ s.missing === 0 ? 'Ready' : s.missing === 1 ? '1 thing missing' : `${s.missing} things missing` }}</td>
          <td class="muted d-none d-md-table-cell">{{ dateTime(s.updated) }}</td>
        </tr>
      </tbody>
    </v-table>
    <div v-else-if="items?.length" class="ax-empty"><div>Nothing fits.</div><div>Search for something else, or remove a tag.</div></div>
    <div v-else-if="items" class="ax-empty">
      <div>No scenarios yet.</div>
      <div v-if="canChange">A scenario is what people walk through, such as a questionnaire and then a sign-in page. The library has some to begin with.</div>
      <div v-else>Only an operator of this company can create one.</div>
    </div>
    <v-progress-linear v-else indeterminate />
    <about-form v-model="creating" :url="url" @saved="(s) => open(s.id)" />
    <import-scenario v-model="importing" :url="`${url}/import`" />
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import { api } from '@/api/client';
import type { Company, ScenarioShort } from '@/api/types';
import { useToastStore } from '@/stores/toast';
import { dateTime } from '@/util/format';
import { fits, toggled } from '@/util/tags';
import AboutForm from '@/components/AboutForm.vue';
import ActionMenu, { type Action } from '@/components/ActionMenu.vue';
import ImportScenario from '@/components/ImportScenario.vue';
import TagFilter from '@/components/TagFilter.vue';
import TagList from '@/components/TagList.vue';

const props = defineProps<{ company: Company }>();
const router = useRouter();
const toast = useToastStore();
const items = ref<ScenarioShort[] | null>(null);
const search = ref<string | null>('');
const tags = ref<string[]>([]);
const shown = computed(() => {
  const words = (search.value ?? '').toLowerCase().split(/\s+/).filter(Boolean);
  return (items.value ?? []).filter((s) => {
    const text = [s.name, s.description, ...s.pages].join(' ').toLowerCase();
    return words.every((w) => text.includes(w)) && fits(s, tags.value);
  });
});
const [creating, importing] = [ref(false), ref(false)];
const url = `/api/v1/companies/${props.company.id}/scenarios`;
const canChange = computed(() => props.company.roles.includes('operator'));
const open = (scenarioId: string) => router.push({ name: 'scenario', params: { scenarioId } });
const ADD: Action[] = [
  { title: 'From the library', icon: 'mdi-bookshelf', run: () => router.push({ name: 'library', query: { company: props.company.id } }) },
  { title: 'Empty scenario', icon: 'mdi-file-outline', run: () => (creating.value = true) },
  { title: 'From a file', icon: 'mdi-upload', run: () => (importing.value = true) },
];

onMounted(async () => {
  try {
    items.value = await api<ScenarioShort[]>('GET', url);
  } catch (e) {
    toast.error(e);
  }
});
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
.filters { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 280px), 1fr)); gap: 12px; margin-bottom: 16px; }
</style>
