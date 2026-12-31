<template>
  <div class="table" role="group" aria-label="Table">
    <span class="ax-label">Table</span>
    <div class="row">
      <v-btn v-for="x in actions" :key="x.title" variant="outlined" size="small" :disabled="x.disabled" @click="run(x.act)">{{ x.title }}</v-btn>
    </div>
    <v-checkbox label="The first row names the columns" :model-value="hasHead(table)" density="compact" hide-details @update:model-value="(on: unknown) => run((s, t) => setHead(s, t, !!on))" />
  </div>
</template>

<script setup lang="ts">
// Rows and columns of the table in which the selected element stands.
import { computed } from 'vue';
import type { Act } from '@/editor/several';
import type { Change, Source } from '@/editor/source';
import { addColumn, addRow, hasHead, removeColumn, removeRow, setHead, tableAt, type InTable } from '@/editor/table';

const props = defineProps<{ table: InTable }>();
const emit = defineEmits<{ act: [act: Act] }>();
type OnTable = (source: Source, table: InTable) => Change | null;
const actions = computed<{ title: string; act: OnTable; disabled?: boolean }[]>(() => [
  { title: 'Add a row', act: addRow },
  { title: 'Add a column', act: addColumn },
  { title: 'Remove the row', act: removeRow, disabled: props.table.row === null },
  { title: 'Remove the column', act: removeColumn, disabled: props.table.cell === null },
]);
const run = (act: OnTable) =>
  emit('act', (source, at) => {
    const table = tableAt(source, at);
    return table && act(source, table);
  });
</script>

<style scoped>
.table { display: grid; gap: 8px; }
.row { display: flex; flex-wrap: wrap; gap: 6px; }
</style>
