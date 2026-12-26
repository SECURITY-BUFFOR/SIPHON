<template>
  <template v-if="s && p">
    <company-tabs v-if="s.company" :company-id="s.company.id" :active="tabOfScenario(s)" />
    <div class="page report">
      <h1 class="ax-h1 wrap mb-5">{{ p.name }} is imported</h1>

      <section v-if="p.inspection.problems.length" class="ax-notice ax-notice--stop" aria-labelledby="problems">
        <h2 id="problems">To correct before a campaign can use it</h2>
        <ul><li v-for="(x, i) in p.inspection.problems" :key="i"><span v-if="x.line" class="muted">Line {{ x.line }}</span><span class="wrap">{{ x.text }}</span></li></ul>
      </section>

      <section v-if="p.fields.length" class="ax-notice" aria-labelledby="fields">
        <h2 id="fields">Fields: is this right?</h2>
        <ul>
          <li v-for="f in p.fields" :key="f.name" class="field">
            <b class="wrap">{{ f.label }}</b>
            <v-select v-if="canChange" :model-value="f.handling" :aria-label="f.label" :items="handlings(p.fields)" density="compact" hide-details :disabled="busy" @update:model-value="(h: Handling) => handle(f.name, h)" />
            <span v-else class="muted">{{ HANDLING[f.handling] }}</span>
          </li>
        </ul>
        <p v-if="canChange" class="note" role="status">{{ stored ? 'Saved' : 'Values of fields that are only recorded never reach SIPHON.' }}</p>
      </section>
      <p v-else class="mb-6">This page has no fields.</p>

      <section v-if="p.report?.changed.length" class="ax-notice" aria-labelledby="changed">
        <h2 id="changed">Changed so that the page works here</h2>
        <ul><li v-for="text in p.report.changed" :key="text" class="wrap">{{ text }}</li></ul>
      </section>

      <section v-if="missing.length" class="ax-notice" aria-labelledby="absent">
        <h2 id="absent">Missing files</h2>
        <ul>
          <li v-for="path in missing" :key="path">
            <span class="wrap">{{ path }}</span><v-spacer />
            <file-button v-if="canChange" size="small" :label="`File for ${path}`" button-text="Upload" :aria-label="`Upload ${path}`" :disabled="busy" @file="(file: File) => add(path, file)" />
          </li>
        </ul>
      </section>

      <section v-if="elsewhere.length" class="ax-notice" aria-labelledby="elsewhere">
        <h2 id="elsewhere">Loaded from other servers</h2>
        <ul>
          <li class="muted">Their owners see who opens the page. Better save these files and use them from here.</li>
          <li v-for="from in elsewhere" :key="from" class="wrap">{{ from }}</li>
        </ul>
      </section>

      <section v-if="scripts.length" class="ax-notice" aria-labelledby="scripts">
        <h2 id="scripts">Scripts that were taken out</h2>
        <ul>
          <li v-for="(x, i) in scripts" :key="i">
            <code class="wrap">{{ x.shown }}</code><v-spacer />
            <span v-if="!x.tag" class="muted">{{ x.reason }}</span>
            <span v-else-if="p.html.includes(x.tag)" class="muted">It is back</span>
            <v-btn v-else-if="canChange" variant="outlined" size="small" :disabled="busy" @click="putBack(x.tag)">Put back</v-btn>
          </li>
        </ul>
      </section>

      <div class="d-flex flex-wrap ga-3">
        <v-btn color="primary" :to="{ name: 'page', params: { scenarioId: s.id, stageId: p.id } }">Open in the editor</v-btn>
        <v-btn variant="outlined" :to="{ name: 'scenario', params: { scenarioId: s.id } }">Go to the scenario</v-btn>
      </div>
    </div>
  </template>
  <v-progress-linear v-else indeterminate />
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useRoute } from 'vue-router';
import { api, apiFile } from '@/api/client';
import type { Handling, Scenario, Stage } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useSubmit } from '@/composables/submit';
import { useBreadcrumbs } from '@/stores/appbar';
import { canChangeScenario, nameOfScenario, pathToScenario, tabOfScenario } from '@/util/campaign';
import { filePath, HANDLING, handlings } from '@/util/scenario';
import CompanyTabs from '@/components/CompanyTabs.vue';
import FileButton from '@/components/FileButton.vue';

const SHOWN = 200;
const route = useRoute();
const loadError = useLoadError();
const { busy, submit } = useSubmit();
const s = ref<Scenario | null>(null);
const p = ref<Stage | null>(null);
/** Files that the page or its styles need, and that are not there. */
const missing = ref<string[]>([]);
const elsewhere = ref<string[]>([]);
const stored = ref(false);
const url = `/api/v1/scenarios/${encodeURIComponent(String(route.params.scenarioId))}`;
const page = `${url}/stages/${encodeURIComponent(String(route.params.stageId))}`;
const canChange = computed(() => canChangeScenario(s.value));
useBreadcrumbs(() =>
  s.value && p.value
    ? [
        ...pathToScenario(s.value),
        { title: nameOfScenario(s.value), to: { name: 'scenario', params: { scenarioId: s.value.id } } },
        { title: p.value.name },
      ]
    : null,
);

const scripts = computed(() =>
  (p.value?.report?.scripts ?? []).map((x) => {
    if ('code' in x) return { shown: x.code.trim().slice(0, SHOWN), tag: `<script>${x.code}<\/script>`, reason: '' };
    const path = filePath(x.address);
    const there = p.value?.files.some((f) => f.path === path);
    const reason = path === null ? 'From another server: it cannot come back' : 'Its file was not in the import';
    return { shown: x.address, tag: there ? `<script src="${x.address.replace(/&/g, '&amp;').replace(/"/g, '&quot;')}"><\/script>` : '', reason };
  }),
);

async function look() {
  const view = await api<{ missing: string[]; elsewhere: string[] }>('POST', `${page}/view`, { view: 'none' });
  [missing.value, elsewhere.value] = [view.missing, view.elsewhere];
}
onMounted(async () => {
  try {
    const [scenario, stage] = await Promise.all([api<Scenario>('GET', url), api<Stage>('GET', page), look()]);
    [s.value, p.value] = [scenario, stage];
  } catch (e) {
    loadError(e);
  }
});
async function save(change: Partial<Stage>): Promise<boolean> {
  const now = await submit(() => api<Stage>('PATCH', page, { version: p.value?.version, ...change }));
  if (now) p.value = now;
  return !!now;
}
async function handle(name: string, handling: Handling) {
  stored.value = false;
  const fields = p.value?.fields.map((f) => (f.name === name ? { ...f, handling } : f));
  stored.value = await save({ fields });
}
async function putBack(tag: string) {
  const html = p.value?.html ?? '';
  const end = html.toLowerCase().lastIndexOf('</body');
  const at = end < 0 ? html.length : end;
  await save({ html: html.slice(0, at) + tag + html.slice(at) });
}
async function add(path: string, file: File) {
  const done = await submit(() => apiFile('POST', `${page}/files?path=${encodeURIComponent(path)}`, file));
  if (done) await submit(look);
}
</script>

<style scoped>
.report { max-width: 860px; }
.wrap { overflow-wrap: anywhere; min-width: 0; }
.field { display: grid !important; grid-template-columns: minmax(0, 1fr) minmax(0, 320px); }
.note { margin: 0; padding: 0 16px 10px; font-size: 13px; }
@media (max-width: 600px) { .field { grid-template-columns: minmax(0, 1fr); } }
</style>
