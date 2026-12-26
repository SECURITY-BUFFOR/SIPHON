<template>
  <!-- What is dropped beside it must not take the place of this page. -->
  <div class="drop" :class="{ over }" @dragover.prevent="over = true" @dragleave="over = false" @drop.prevent="dropped">
    <p>Drop files here or <button type="button" class="choose" @click="input?.click()">choose them</button></p>
    <p class="ax-meta">Reported emails as .eml or .msg, a ZIP of them, or a CSV list with addresses and times</p>
    <input ref="input" type="file" hidden multiple aria-label="Files with reports" accept=".eml,.msg,.zip,.csv,.tsv,.txt" @change="chosen" />
  </div>
  <v-progress-linear v-if="looking" indeterminate aria-label="Reading the files" />
  <p v-if="problem" class="ax-problem" role="alert">{{ problem }}</p>
  <div v-if="result" class="result" role="status">
    <p><b>{{ people(result.found.length) }}</b> reported the email<template v-if="!result.found.length"> according to these files</template></p>
    <p v-if="known" class="muted">{{ known.toLocaleString('en') }} of them {{ known === 1 ? 'was' : 'were' }} known already</p>
    <p v-if="takenBack" class="muted">{{ takenBack.toLocaleString('en') }} of them {{ takenBack === 1 ? 'was' : 'were' }} taken back before. Enter {{ takenBack === 1 ? 'it' : 'them' }} by hand if that was wrong.</p>
    <details v-if="fresh.length">
      <summary>Show who</summary>
      <ul>
        <li v-for="f in fresh.slice(0, SHOWN)" :key="f.id">{{ nameOf(f) }}<span class="muted">, {{ f.at ? moment(f.at) : 'no time' }}<template v-if="f.sent_by">, sent in by {{ f.sent_by }}</template></span></li>
        <li v-if="fresh.length > SHOWN" class="muted">and {{ (fresh.length - SHOWN).toLocaleString('en') }} more</li>
      </ul>
    </details>
    <template v-if="result.unknown_total">
      <p class="muted">{{ result.unknown_total === 1 ? '1 file or line' : `${result.unknown_total.toLocaleString('en')} files or lines` }} cannot be used</p>
      <details>
        <summary>Show why</summary>
        <ul>
          <li v-for="(u, i) in result.unknown" :key="i"><b>{{ u.file }}</b><span class="muted">: {{ u.why }}</span></li>
          <li v-if="result.unknown_total > result.unknown.length" class="muted">and {{ (result.unknown_total - result.unknown.length).toLocaleString('en') }} more</li>
        </ul>
      </details>
    </template>
    <v-text-field v-if="without" v-model="at" class="mt-3" :label="`When, for ${people(without)} without a time`" type="datetime-local" hint="An email that was saved from the inbox does not say when it was reported." persistent-hint :error-messages="error" />
  </div>
</template>

<script lang="ts">
export type NewReport = { id: string; at: string; sent_by: string | null };
</script>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { format } from 'date-fns';
import { api, ApiError } from '@/api/client';
import type { ReportsFound } from '@/api/types';
import { useToastStore } from '@/stores/toast';
import { moment } from '@/util/format';
import { nameOf } from '@/util/review';

/** The server takes no more at once. */
const LARGEST = 50 * 1024 * 1024;
/** So many names are listed. */
const SHOWN = 200;

const props = defineProps<{ campaignId: string; /** What is wrong with the time for those without one. */ error?: string[] }>();
/** What can be entered. Empty until all of it is known. */
const reports = defineModel<NewReport[]>({ required: true });
const toast = useToastStore();
const input = ref<HTMLInputElement | null>(null);
const over = ref(false);
const looking = ref(false);
const problem = ref('');
const result = ref<ReportsFound | null>(null);
const at = ref(format(new Date(), "yyyy-MM-dd'T'HH:mm"));

const people = (n: number) => (n === 1 ? '1 person' : `${n ? n.toLocaleString('en') : 'No'} people`);
const countOf = (state: 'reported' | 'taken_back') => result.value?.found.filter((f) => f.known === state).length ?? 0;
const known = computed(() => countOf('reported'));
const takenBack = computed(() => countOf('taken_back'));
const fresh = computed(() => result.value?.found.filter((f) => !f.known) ?? []);
const without = computed(() => fresh.value.filter((f) => !f.at).length);
watch([fresh, at], () => {
  const time = new Date(at.value);
  const other = Number.isNaN(time.getTime()) ? null : time.toISOString();
  const all = fresh.value.map((f) => ({ id: f.id, at: f.at ?? other, sent_by: f.sent_by }));
  reports.value = all.filter((r): r is NewReport => !!r.at);
});

let turn = 0;
async function look(files: File[]) {
  if (!files.length) return;
  const mine = ++turn;
  [result.value, problem.value] = [null, ''];
  if (files.reduce((sum, f) => sum + f.size, 0) > LARGEST) {
    looking.value = false;
    problem.value = 'These files have more than 50 MB together. Choose fewer at once.';
    return;
  }
  const form = new FormData();
  for (const f of files) form.append('file', f);
  looking.value = true;
  try {
    const found = await api<ReportsFound>('POST', `/api/v1/campaigns/${props.campaignId}/reports/look`, form);
    if (mine === turn) result.value = found;
  } catch (e) {
    if (mine !== turn) return;
    if (e instanceof ApiError && e.status === 400) problem.value = e.messages.join(' ');
    else toast.error(e);
  } finally {
    if (mine === turn) looking.value = false;
  }
}
function dropped(e: DragEvent) {
  over.value = false;
  void look([...(e.dataTransfer?.files ?? [])]);
}
function chosen() {
  void look([...(input.value?.files ?? [])]);
  // Choosing the same files again must count as a choice.
  if (input.value) input.value.value = '';
}
</script>

<style scoped>
.drop { padding: 20px 16px; border: 1px dashed currentColor; text-align: center; }
.drop.over { border-style: solid; background: var(--ax-hover); }
.drop p { margin: 0; }
.choose { text-decoration: underline; text-underline-offset: 3px; }
.result p { margin: 0; }
details { margin: 4px 0 8px; }
summary { cursor: pointer; }
ul { max-height: 220px; margin: 6px 0 0; padding-left: 20px; overflow-y: auto; }
li { overflow-wrap: anywhere; }
</style>
