<template>
  <form-dialog v-model="open" title="Import people" button-text="Import" :busy="busy" @submit="run(false)">
    <p class="ax-meta">Save the list as CSV, with the names of the columns in the first line. Only the email address is needed. People who are on the list already are updated.</p>
    <div><v-btn variant="outlined" size="small" prepend-icon="mdi-download" @click="download(example(), 'people-example.csv')">Download an example</v-btn></div>
    <v-file-input v-model="file" label="CSV file" accept=".csv,.txt,text/csv" :clearable="false" prepend-icon="" prepend-inner-icon="mdi-file-delimited-outline" :error-messages="problem" />
    <template v-if="found">
      <div v-for="(c, i) in found.columns" :key="i" class="column">
        <div class="wrap"><b>{{ c.name || `Column ${i + 1}` }}</b><div class="muted">{{ c.example || 'empty' }}</div></div>
        <v-select :model-value="parts[i]" :aria-label="c.name || `Column ${i + 1}`" :items="PARTS" density="compact" hide-details @update:model-value="(p: PersonPart) => choose(i, p)" />
      </div>
      <p role="status">{{ summary }}</p>
      <v-checkbox v-if="found.absent" v-model="removeAbsent" :label="`Take ${count(found.absent)} off the list who ${found.absent === 1 ? 'is' : 'are'} not in the file`" density="compact" hide-details />
      <section v-if="found.refused_count" class="ax-notice mb-0" aria-labelledby="refused">
        <h2 id="refused">{{ found.refused_count === 1 ? 'One line is' : `${found.refused_count} lines are` }} left out</h2>
        <ul class="refused"><li v-for="r in found.refused" :key="r.line"><span class="muted">Line {{ r.line }}</span><span class="wrap">{{ r.reason }}</span></li></ul>
      </section>
    </template>
  </form-dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { apiFile, ApiError, download, qs } from '@/api/client';
import type { PeopleImport, PersonPart } from '@/api/types';
import FormDialog from '@/components/FormDialog.vue';
import { count, example, PARTS } from '@/util/people';

/** That of the list. */
const props = defineProps<{ url: string }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ imported: [] }>();
const busy = ref(false);
const file = ref<File | File[] | null>(null);
const problem = ref<string[]>([]);
/** What would happen. */
const found = ref<PeopleImport | null>(null);
const parts = ref<PersonPart[]>([]);
const removeAbsent = ref(false);
/** Rises with every request, so a late answer does not replace a newer one. */
let turn = 0;

const summary = computed(() => {
  if (!found.value) return '';
  const { added, updated, unchanged } = found.value;
  const said = [
    added && `${count(added)} ${added === 1 ? 'comes' : 'come'} onto the list.`,
    updated && `${count(updated)} ${updated === 1 ? 'changes' : 'change'}.`,
    unchanged && `${count(unchanged)} ${unchanged === 1 ? 'stays' : 'stay'} as before.`,
  ];
  return said.filter(Boolean).join(' ') || 'Nobody in this file can be imported.';
});

watch(open, (now) => {
  if (now) file.value = null;
});
watch(file, (now) => {
  turn++;
  [found.value, parts.value, problem.value, removeAbsent.value] = [null, [], [], false];
  if ([now].flat()[0]) void run(true);
});
async function choose(column: number, part: PersonPart) {
  // Only one column can hold an address or a name; the other one becomes something else.
  const single = !['extra', 'ignore'].includes(part);
  parts.value = parts.value.map((p, i) => (i === column ? part : single && p === part ? 'extra' : p));
  await run(true);
}
async function run(check: boolean) {
  const chosen = [file.value].flat()[0];
  if (!chosen) return void (problem.value = ['Choose a file.']);
  const mine = ++turn;
  busy.value = true;
  problem.value = [];
  try {
    const columns = parts.value.join(',') || undefined;
    const query = qs({ columns, check: check || undefined, absent: removeAbsent.value ? 'remove' : undefined });
    const answer = await apiFile<PeopleImport>('POST', `${props.url}/import${query}`, chosen);
    if (mine !== turn) return;
    if (check) {
      found.value = answer;
      parts.value = answer.columns.map((c) => c.part);
    } else {
      open.value = false;
      emit('imported');
    }
  } catch (e) {
    if (mine === turn) problem.value = e instanceof ApiError ? e.messages : [String(e)];
  } finally {
    if (mine === turn) busy.value = false;
  }
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; min-width: 0; }
.column { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 12px; align-items: center; }
.refused { max-height: 200px; overflow-y: auto; }
</style>
