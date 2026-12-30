<template>
  <div class="page">
    <div class="page-header">
      <h1 class="ax-h1">Library</h1>
      <v-spacer />
      <action-menu v-if="auth.can.changeLibrary" label="New scenario" :actions="ADD">
        <template #default="{ props: p }"><v-btn v-bind="p" color="primary" prepend-icon="mdi-plus">New scenario</v-btn></template>
      </action-menu>
    </div>
    <p class="muted mb-4">{{ company ? `Choose a scenario. ${company.name} gets a copy of it.` : 'Scenarios for all companies. Whoever uses one works on a copy.' }}</p>
    <template v-if="items?.length">
      <div class="filters">
        <v-text-field v-model="search" label="Search" prepend-inner-icon="mdi-magnify" clearable hide-details />
        <v-select v-model="language" label="Language" :items="spoken" hide-details />
        <v-select v-model="kind" label="Asks for the password of" :items="kinds" hide-details />
        <tag-filter v-if="tags.length || items.some((e) => e.tags.length)" v-model="tags" :scenarios="items" class="wide" />
      </div>
      <v-table v-if="shown.length" class="ax-table">
        <thead><tr><th>Scenario</th><th class="d-none d-sm-table-cell">Language</th><th class="d-none d-md-table-cell">Pages</th><th class="d-none d-sm-table-cell">Password of</th><th v-if="auth.operatorOf.length"><span class="sr-only">Use</span></th></tr></thead>
        <tbody>
          <tr v-for="e in shown" :key="e.id" class="list-row" @click="router.push(to(e))">
            <td class="wrap py-2">
              <router-link :to="to(e)" @click.stop>{{ e.name }}</router-link>
              <div v-if="e.description" class="ax-meta">{{ e.description }}</div>
              <tag-list :tags="e.tags" :chosen="tags" class="my-1" @toggle="(tag) => (tags = toggled(tags, tag))" />
              <div v-if="e.missing" class="ax-meta">{{ e.missing === 1 ? '1 thing missing' : `${e.missing} things missing` }}</div>
            </td>
            <td class="d-none d-sm-table-cell">{{ e.language ? languageName(e.language) : '—' }}</td>
            <td class="muted wrap d-none d-md-table-cell">{{ e.pages.join(', ') || '—' }}</td>
            <td class="d-none d-sm-table-cell">{{ e.asks.map(kindName).join(', ') || '—' }}</td>
            <td v-if="auth.operatorOf.length" class="text-right"><v-btn variant="outlined" size="small" @click.stop="use(e)">Use</v-btn></td>
          </tr>
        </tbody>
      </v-table>
      <div v-else class="ax-empty"><div>Nothing fits.</div><div>Search for something else, choose “All”, or remove a tag.</div></div>
    </template>
    <div v-else-if="items" class="ax-empty">
      <div>The library is empty.</div>
      <div>{{ auth.can.changeLibrary ? 'Make a scenario here, or save a good one from a campaign.' : 'Library editors put scenarios here.' }}</div>
    </div>
    <v-progress-linear v-else indeterminate />
    <about-form v-model="creating" url="/api/v1/library" @saved="(s) => router.push(to(s))" />
    <import-scenario v-model="importing" url="/api/v1/library/import" />
    <use-scenario v-model="using" :entry="chosen" :for-company="company?.id" />
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { api } from '@/api/client';
import type { ScenarioShort } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useAuthStore } from '@/stores/auth';
import { languageName } from '@/util/languages';
import { kindName, KINDS } from '@/util/services';
import { fits, toggled } from '@/util/tags';
import AboutForm from '@/components/AboutForm.vue';
import ActionMenu, { type Action } from '@/components/ActionMenu.vue';
import ImportScenario from '@/components/ImportScenario.vue';
import TagFilter from '@/components/TagFilter.vue';
import TagList from '@/components/TagList.vue';
import UseScenario from '@/components/UseScenario.vue';

const route = useRoute();
const router = useRouter();
const auth = useAuthStore();
const loadError = useLoadError();
const items = ref<ScenarioShort[] | null>(null);
const [creating, importing, using] = [ref(false), ref(false), ref(false)];
const chosen = ref<ScenarioShort | null>(null);
/** The one whose scenarios somebody came from. */
const company = computed(() => auth.operatorOf.find((c) => c.id === route.query.company));

const search = ref<string | null>('');
const language = ref('');
const kind = ref('');
const tags = ref<string[]>([]);
const ALL = { value: '', title: 'All' };
const spoken = computed(() => {
  const codes = new Set(items.value?.map((e) => e.language).filter(Boolean));
  return [ALL, ...[...codes].map((value) => ({ value, title: languageName(value) })).sort((a, b) => a.title.localeCompare(b.title))];
});
const kinds = computed(() => [ALL, ...KINDS.filter((k) => items.value?.some((e) => e.asks.includes(k.value))).map((k) => ({ value: k.value, title: k.one }))]);
const shown = computed(() => {
  const words = (search.value ?? '').toLowerCase().split(/\s+/).filter(Boolean);
  return (items.value ?? []).filter((e) => {
    const text = [e.name, e.description, ...e.pages].join(' ').toLowerCase();
    return words.every((w) => text.includes(w)) && (!language.value || e.language === language.value) && (!kind.value || e.asks.includes(kind.value)) && fits(e, tags.value);
  });
});

const to = (e: { id: string }) => ({ name: 'scenario', params: { scenarioId: e.id } });
const ADD: Action[] = [
  { title: 'Empty scenario', icon: 'mdi-file-outline', run: () => (creating.value = true) },
  { title: 'From a file', icon: 'mdi-upload', run: () => (importing.value = true) },
];
function use(e: ScenarioShort) {
  chosen.value = e;
  using.value = true;
}
onMounted(async () => {
  try {
    items.value = await api<ScenarioShort[]>('GET', '/api/v1/library');
  } catch (e) {
    loadError(e);
  }
});
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
.filters { display: grid; grid-template-columns: minmax(0, 2fr) minmax(0, 1fr) minmax(0, 1fr); gap: 12px; margin-bottom: 16px; }
.wide { grid-column: 1 / -1; }
@media (max-width: 700px) { .filters { grid-template-columns: minmax(0, 1fr); } }
</style>
