<template>
  <v-btn variant="outlined" prepend-icon="mdi-download" @click="begin()">Save results</v-btn>
  <form-dialog v-model="open" title="Save results" :busy="busy" @submit="save">
    <v-radio-group v-model="wishes.format" label="Format" density="compact" hide-details>
      <v-radio label="Excel" value="xlsx" aria-describedby="save-excel" />
      <p id="save-excel" class="ax-meta below">One file with everything: {{ everything }}.</p>
      <v-radio label="CSV" value="csv" aria-describedby="save-csv" />
      <p id="save-csv" class="ax-meta below">One table for other programs.</p>
    </v-radio-group>
    <v-select v-if="wishes.format === 'csv'" v-model="wishes.table" class="below" label="Table" :items="tables" :error-messages="errors.table" />
    <div>
      <v-checkbox v-model="without" label="Without names" density="compact" hide-details aria-describedby="save-names" />
      <p id="save-names" class="ax-meta below">Only numbers. Departments with fewer than 5 people are put together.</p>
    </div>
    <div v-if="draftOf && wishes.format === 'xlsx'">
      <v-checkbox v-model="whole" label="Full data, with whole passwords" density="compact" hide-details :disabled="without" aria-describedby="save-whole" />
      <p id="save-whole" class="ax-meta below">Only reviewers see this choice. Otherwise the file shows the first and last character of each password, and how long it is.</p>
    </div>
    <p v-if="whole" class="ax-problem" role="alert">Whoever opens the file reads every password. Nothing protects it once it is saved. The audit log notes that you saved it, with how many passwords.</p>
    <p v-else-if="!without">The file has names and what people typed. Nothing protects it once it is saved. The audit log notes that you saved it.</p>
    <p v-else>The audit log notes that you saved it.</p>
  </form-dialog>
</template>

<script setup lang="ts">
// Whole passwords are chosen each time, and need a second factor from a short time ago.
import { computed, onMounted, ref, watch } from 'vue';
import { apiBlob, ApiError, download } from '@/api/client';
import { useReauth } from '@/composables/reauth';
import { useSubmit } from '@/composables/submit';
import { useAuthStore } from '@/stores/auth';
import type { FileTable } from '@/util/tables';
import FormDialog from '@/components/FormDialog.vue';

/** What somebody chose before they had to sign in once more. */
const DRAFT = 'siphon-save-results';

const props = defineProps<{
  /** Where the file is made. */
  url: string;
  tables: FileTable[];
  /** What is in an Excel file. */
  everything: string;
  /** What the file is about. With this id whole passwords can be chosen. */
  draftOf?: string;
  /** What else the server has to know. */
  more?: Record<string, unknown>;
}>();
const auth = useAuthStore();
const guarded = useReauth();
const { busy, errors, submit } = useSubmit('table');
const open = ref(false);
const [without, whole] = [ref(false), ref(false)];
const wishes = ref({ format: 'xlsx', table: 'summary' });
const tables = computed(() => props.tables.filter((t) => !t.names || !without.value));

function begin(draft?: { format: string; table: string }) {
  [without.value, whole.value, errors.value] = [false, !!draft, {}];
  wishes.value = { format: draft?.format ?? 'xlsx', table: draft?.table ?? 'summary' };
  open.value = true;
}
watch([without, () => wishes.value.format], () => {
  if (without.value || wishes.value.format !== 'xlsx') whole.value = false;
  if (!tables.value.some((t) => t.value === wishes.value.table)) wishes.value.table = 'summary';
});
onMounted(() => {
  const draft = sessionStorage.getItem(DRAFT);
  sessionStorage.removeItem(DRAFT);
  if (!draft) return;
  const d = JSON.parse(draft) as { user: string; of: string; format: string; table: string };
  if (d.user === auth.user?.id && d.of === props.draftOf) begin(d);
});

async function save() {
  const { format, table } = wishes.value;
  const body = { ...props.more, format, ...(format === 'csv' && { table }), names: !without.value, passwords: whole.value ? 'whole' : 'masked' };
  const keep = () => sessionStorage.setItem(DRAFT, JSON.stringify({ user: auth.user?.id, of: props.draftOf, format, table }));
  const got = await submit(async () => {
    try {
      return await apiBlob('POST', props.url, body);
    } catch (e) {
      if (!(e instanceof ApiError) || e.code !== 'reauth-required') throw e;
      return guarded(() => Promise.reject(e), keep);
    }
  });
  if (!got) return;
  open.value = false;
  download(got.blob, got.filename ?? `results.${format}`);
}
</script>

<style scoped>
.below { padding-left: 28px; }
</style>
