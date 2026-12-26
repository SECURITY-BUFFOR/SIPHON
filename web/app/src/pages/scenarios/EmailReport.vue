<template>
  <template v-if="s && email && seen">
    <company-tabs v-if="s.company" :company-id="s.company.id" :active="tabOfScenario(s)" />
    <div class="page report">
      <h1 class="ax-h1 mb-2">The email is imported</h1>
      <p class="wrap mb-5"><span class="muted">Subject</span> {{ email.subject || 'none' }}</p>

      <section v-if="seen.problems.length" class="ax-notice ax-notice--stop" aria-labelledby="problems">
        <h2 id="problems">To correct before a campaign can use it</h2>
        <ul><li v-for="(x, i) in seen.problems" :key="i"><span v-if="x.line" class="muted">Line {{ x.line }}</span><span class="wrap">{{ x.text }}</span></li></ul>
      </section>

      <section v-if="email.report?.changed.length" class="ax-notice" aria-labelledby="changed">
        <h2 id="changed">Changed so that the email works here</h2>
        <ul><li v-for="text in email.report.changed" :key="text" class="wrap">{{ text }}</li></ul>
      </section>

      <section v-if="seen.missing.length" class="ax-notice" aria-labelledby="absent">
        <h2 id="absent">Missing pictures</h2>
        <ul>
          <li v-for="path in seen.missing" :key="path">
            <span class="wrap">{{ path }}</span><v-spacer />
            <file-button v-if="canChange" size="small" :label="`File for ${path}`" button-text="Upload" :aria-label="`Upload ${path}`" :disabled="busy" @file="(file: File) => add(path, file)" />
          </li>
        </ul>
      </section>

      <section v-if="seen.elsewhere.length" class="ax-notice" aria-labelledby="elsewhere">
        <h2 id="elsewhere">From other servers</h2>
        <ul>
          <li class="muted">{{ LEFT_OUT }}</li>
          <li v-for="from in seen.elsewhere" :key="from" class="wrap">{{ from }}</li>
        </ul>
      </section>

      <div class="d-flex flex-wrap ga-3">
        <v-btn color="primary" :to="{ name: 'email', params: { scenarioId: s.id } }">Open in the editor</v-btn>
        <v-btn variant="outlined" :to="{ name: 'scenario', params: { scenarioId: s.id } }">Go to the scenario</v-btn>
      </div>
    </div>
  </template>
  <v-progress-linear v-else indeterminate />
</template>

<script setup lang="ts">
import { computed, onMounted, ref, shallowRef } from 'vue';
import { useRoute } from 'vue-router';
import { api, apiFile } from '@/api/client';
import type { Email, EmailSeen, Scenario } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useSubmit } from '@/composables/submit';
import { useBreadcrumbs } from '@/stores/appbar';
import { canChangeScenario, nameOfScenario, pathToScenario, tabOfScenario } from '@/util/campaign';
import { LEFT_OUT } from '@/util/scenario';
import CompanyTabs from '@/components/CompanyTabs.vue';
import FileButton from '@/components/FileButton.vue';

const route = useRoute();
const loadError = useLoadError();
const { busy, submit } = useSubmit();
const s = ref<Scenario | null>(null);
const email = shallowRef<Email | null>(null);
const seen = shallowRef<EmailSeen | null>(null);
const scenario = `/api/v1/scenarios/${encodeURIComponent(String(route.params.scenarioId))}`;
const url = `${scenario}/email`;
const canChange = computed(() => canChangeScenario(s.value));
useBreadcrumbs(() =>
  s.value
    ? [
        ...pathToScenario(s.value),
        { title: nameOfScenario(s.value), to: { name: 'scenario', params: { scenarioId: s.value.id } } },
        { title: 'Email' },
      ]
    : null,
);
const look = () => api<EmailSeen>('POST', `${url}/view`, { view: 'none' });
onMounted(async () => {
  try {
    [s.value, email.value, seen.value] = await Promise.all([api<Scenario>('GET', scenario), api<Email>('GET', url), look()]);
  } catch (e) {
    loadError(e);
  }
});
async function add(path: string, file: File) {
  const done = await submit(() => apiFile('POST', `${url}/files?path=${encodeURIComponent(path)}`, file));
  if (done) seen.value = (await submit(look)) ?? seen.value;
}
</script>

<style scoped>
.report { max-width: 860px; }
.wrap { overflow-wrap: anywhere; min-width: 0; }
</style>
