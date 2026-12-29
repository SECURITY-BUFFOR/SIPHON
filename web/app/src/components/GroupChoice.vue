<template>
  <div class="names">
    <v-chip v-for="name in modelValue.slice(0, SHOWN)" :key="name" size="small" closable :close-label="`Remove ${name}`" @click:close="emit('update:modelValue', modelValue.filter((n) => n !== name))"><span class="name">{{ name }}</span></v-chip>
    <span v-if="modelValue.length > SHOWN" class="muted">and {{ number(modelValue.length - SHOWN) }} more</span>
    <v-btn variant="outlined" size="small" prepend-icon="mdi-format-list-checks" @click="begin">Choose {{ person }}s</v-btn>
  </div>
  <form-dialog v-model="open" :title="`${KNOWN[person]}s`" :button-text="chosen.size ? `Use ${count(chosen.size, person)}` : 'Use'" :disabled="!chosen.size || tooMany" @submit="use">
    <v-text-field v-model="filter" prepend-inner-icon="mdi-magnify" label="Filter" clearable autofocus density="compact" hide-details @keydown.enter.prevent="take" />
    <div class="line">
      <span aria-live="polite" class="found">{{ words.length ? `${number(hits.length)} of ` : '' }}{{ count(rows.length, person) }}</span>
      <v-btn v-if="words.length && hits.length > 1" variant="text" size="small" @click="hits.forEach((row) => choose(row, true))">Select all {{ number(hits.length) }}</v-btn>
      <v-btn v-if="chosen.size" variant="text" size="small" @click="chosen.clear()">Select none</v-btn>
    </div>
    <p v-if="tooMany" class="ax-problem" role="alert">A rule is for up to {{ MOST }} {{ person }}s. Choose fewer, or use the test “contains”.</p>
    <v-progress-linear v-if="!groups && !failed" indeterminate />
    <v-virtual-scroll v-if="hits.length" :items="hits" :item-height="40" class="rows" role="list">
      <template #default="{ item }">
        <div role="listitem" class="row" :title="item.name">
          <v-checkbox-btn :model-value="chosen.has(item.key)" :label="item.name" density="compact" @update:model-value="(on: unknown) => choose(item, !!on)" />
          <span class="muted">{{ item.people ? people(item.people) : 'nobody' }}</span>
        </div>
      </template>
    </v-virtual-scroll>
    <p v-else-if="failed" class="ax-problem">SIPHON could not load the {{ person }}s of this company. You can still type one.</p>
    <p v-else-if="groups && !typed" class="muted">The lists of this company say no {{ person }} of anybody. You can still type one.</p>
    <div class="line">
      <template v-if="typed && !known">
        <span class="muted">Not in the list?</span>
        <v-btn variant="text" size="small" class="add" @click="add">Add “{{ typed }}”</v-btn>
      </template>
    </div>
  </form-dialog>
</template>

<script setup lang="ts">
// Chooses departments or positions, of which a company can have thousands.
import { computed, reactive, ref, shallowRef, watch } from 'vue';
import type { Known } from '@/api/types';
import { people, plain, type Groups } from '@/composables/groups';
import { count } from '@/util/format';
import { KNOWN } from '@/util/scenario';
import FormDialog from '@/components/FormDialog.vue';

/** As many as a rule can have. */
const MOST = 100;
/** As many stand beside the button. */
const SHOWN = 8;
type Row = { key: string; name: string; people: number; /** What the filter looks at. */ look: string };

const props = defineProps<{ person: Known; groups: Groups | null; failed: boolean; modelValue: string[] }>();
const emit = defineEmits<{ 'update:modelValue': [names: string[]] }>();
const open = ref(false);
const filter = ref<string | null>('');
/** By the way they are compared. */
const chosen = reactive(new Map<string, string>());
const rows = shallowRef<Row[]>([]);

const number = (n: number) => n.toLocaleString('en');
const simple = (text: string) => plain(text).normalize('NFD').replace(/\p{M}/gu, '').replace(/ł/g, 'l');
const row = (name: string, people = 0): Row => ({ key: plain(name), name, people, look: simple(name) });
const words = computed(() => simple(filter.value ?? '').split(' ').filter(Boolean));
const hits = computed(() => rows.value.filter((r) => words.value.every((w) => r.look.includes(w))));
const typed = computed(() => (filter.value ?? '').trim().replace(/\s+/g, ' '));
const known = computed(() => rows.value.some((r) => r.key === plain(typed.value)));
const tooMany = computed(() => chosen.size > MOST);

function begin() {
  filter.value = '';
  chosen.clear();
  for (const name of props.modelValue) chosen.set(plain(name), name);
  list();
  open.value = true;
}
/** The chosen ones first, and they stay in their place while somebody chooses. */
function list() {
  const all = (props.groups?.[props.person] ?? []).map((g) => row(g.name, g.people));
  const there = new Set(all.map((r) => r.key));
  const others = [...chosen].filter(([key]) => !there.has(key)).map(([, name]) => row(name));
  rows.value = [...others, ...all.filter((r) => chosen.has(r.key)), ...all.filter((r) => !chosen.has(r.key))];
}
// Somebody was faster than the list.
watch(() => props.groups, list);
function choose({ key, name }: Row, on: boolean) {
  if (!on) chosen.delete(key);
  else if (!chosen.has(key)) chosen.set(key, name);
}
function add() {
  const one = row(typed.value);
  rows.value = [one, ...rows.value];
  choose(one, true);
  filter.value = '';
}
/** Enter takes the one that is meant. */
function take() {
  const one = hits.value.length === 1 ? hits.value[0] : hits.value.find((r) => r.key === plain(typed.value));
  if (one) choose(one, true);
  else if (typed.value && !hits.value.length) add();
}
function use() {
  emit('update:modelValue', [...chosen.values()]);
  open.value = false;
}
</script>

<style scoped>
.names { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; min-width: 0; }
.names :deep(.v-chip) { max-width: 100%; }
.name { overflow: hidden; text-overflow: ellipsis; }
/* As high without a button, so that nothing jumps. */
.line { display: flex; flex-wrap: wrap; align-items: center; gap: 4px; min-height: 28px; }
.found { margin-right: auto; }
.line .v-btn { padding: 0 8px; }
.add { max-width: 100%; }
.add :deep(.v-btn__content) { white-space: normal; overflow-wrap: anywhere; }
.rows { height: min(360px, 45vh); border: 1px solid var(--ax-line); }
.row { display: flex; align-items: center; gap: 12px; height: 40px; padding: 0 12px 0 4px; }
.row :deep(.v-selection-control) { flex: 1 1 0; min-width: 0; }
.row :deep(.v-label) { display: block; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.row .muted { flex: none; }
</style>
