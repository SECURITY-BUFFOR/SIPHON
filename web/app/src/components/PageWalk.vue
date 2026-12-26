<template>
  <div class="walk">
    <b>As Anna Kowalska sees it.</b>
    <span class="muted">Fill it in and send it to walk on. Nothing is kept.</span>
    <span v-if="shown">Page {{ number + 1 }} of {{ scenario.stages.length }}: {{ shown.name }}</span>
    <router-link v-if="shown && shown.id !== start" :to="{ name: 'page', params: { scenarioId: scenario.id, stageId: shown.id } }" class="link">{{ canChange ? 'Change this page' : 'Open this page' }}</router-link>
    <v-btn variant="outlined" size="small" :disabled="busy" @click="begin">Start again</v-btn>
  </div>
  <div class="work">
    <div class="canvas">
      <!-- A new frame for each page: nothing goes on in it that a script of the last one began. -->
      <page-frame v-if="step?.html" :key="count" :html="step.html" scripts :width="width" @sent="send" />
      <p v-else-if="step?.redirect" class="wrap">Here people go on to {{ step.redirect }}</p>
      <v-progress-linear v-else-if="busy" indeterminate />
    </div>
    <div class="side">
      <section class="part" aria-labelledby="stored">
        <h2 id="stored" class="ax-h3">What SIPHON would store</h2>
        <p v-if="!sent.length" class="muted">Nothing yet. Send the form to see it here.</p>
        <template v-for="(x, i) in sent" :key="i">
          <h3 class="ax-label">{{ x.page }}</h3>
          <ul v-if="x.stored.length" class="plain">
            <li v-for="(f, n) in x.stored" :key="n" class="pair">
              <b>{{ f.label }}</b>
              <span v-if="f.value === null" class="muted">that it was filled in</span>
              <span v-else-if="!f.value" class="muted">left empty</span>
              <span v-else>{{ f.value }}</span>
              <span v-if="f.whole" class="whole">It left the browser whole. The script of the page does not work, so the agent would shorten it.</span>
            </li>
          </ul>
          <p v-else class="muted">Nothing was filled in.</p>
        </template>
      </section>
      <p v-if="number === scenario.stages.length - 1 && !scenario.redirect_url" class="part">This is the last page. People stay here.</p>
    </div>
  </div>
</template>

<script setup lang="ts">
// A walk through the saved pages of a scenario, as somebody would see them.
import { computed, ref, shallowRef } from 'vue';
import { api } from '@/api/client';
import type { Scenario } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import PageFrame from '@/components/PageFrame.vue';

type Step = {
  stage: string | null;
  html: string | null;
  /** `value` is `null` when only the fact is stored that something was filled in. */
  stored: { label: string; value: string | null; /** A password that the browser should have shortened. */ whole: boolean }[];
  redirect: string | null;
};
const props = defineProps<{
  scenario: Scenario;
  /** The page it begins with. */
  start: string;
  /** How wide the page is shown. */
  width?: number;
  canChange: boolean;
}>();

const { busy, submit } = useSubmit();
const step = shallowRef<Step | null>(null);
const sent = ref<{ page: string; stored: Step['stored'] }[]>([]);
const count = ref(0);
const number = computed(() => props.scenario.stages.findIndex((p) => p.id === step.value?.stage));
const shown = computed(() => props.scenario.stages[number.value]);

async function go(body: { at: string; answers?: [string, string][] }): Promise<Step | undefined> {
  if (busy.value) return undefined;
  const next = await submit(() => api<Step>('POST', `/api/v1/scenarios/${props.scenario.id}/preview`, body));
  if (next) {
    step.value = next;
    count.value++;
  }
  return next;
}
async function begin() {
  if (await go({ at: props.start })) sent.value = [];
}
async function send(answers: [string, string][]) {
  const from = shown.value;
  if (!from) return;
  const next = await go({ at: from.id, answers });
  if (next) sent.value.push({ page: from.name, stored: next.stored });
}
void begin();
</script>

<style scoped>
.walk { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 14px; padding: 8px 16px; border-bottom: 1px solid var(--ax-line); }
.pair { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 12px; }
.pair b { font-weight: 600; }
.whole { grid-column: 1 / -1; }
.wrap { overflow-wrap: anywhere; }
</style>
