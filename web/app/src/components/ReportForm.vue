<template>
  <form-dialog v-model="open" title="Who reported the email?" :busy="busy" :button-text="fromFiles ? enterText : 'Save'" :disabled="fromFiles && !reports.length" @submit="fromFiles ? enter() : save()">
    <v-btn-toggle v-if="!person" v-model="way" mandatory density="compact" variant="outlined" divided role="group" aria-label="How to enter reports">
      <v-btn value="one">One person</v-btn>
      <v-btn value="files">From files</v-btn>
    </v-btn-toggle>
    <report-files v-if="fromFiles" v-model="reports" :campaign-id="campaignId" :error="errors.at" />
    <template v-else>
      <v-autocomplete
        v-if="!person" v-model="chosen" v-model:search="search" :items="found" :item-title="nameOf" item-value="id" label="Person" no-filter autofocus
        :loading="loading" :error-messages="errors.person" :no-data-text="search ? 'Nobody found.' : 'Type a name or an email address.'" :item-props="(p: Participant) => ({ subtitle: p.email })"
      />
      <p v-else>{{ nameOf(person) }}</p>
      <v-text-field v-model="at" label="When" type="datetime-local" :error-messages="errors.at" />
    </template>
  </form-dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { format } from 'date-fns';
import { debounce } from 'lodash-es';
import { api } from '@/api/client';
import type { Participant, Participation } from '@/api/types';
import { usePages } from '@/composables/pages';
import { useSubmit } from '@/composables/submit';
import { nameOf } from '@/util/review';
import { useToastStore } from '@/stores/toast';
import { count } from '@/util/format';
import FormDialog from '@/components/FormDialog.vue';
import ReportFiles, { type NewReport } from '@/components/ReportFiles.vue';

const props = defineProps<{ campaignId: string; /** Asked for without one. */ person?: Participant }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [now: Participation]; /** From files. */ entered: [] }>();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('at');

const way = ref<'one' | 'files'>('one');
const fromFiles = computed(() => !props.person && way.value === 'files');
const reports = ref<NewReport[]>([]);
const enterText = computed(() => (reports.value.length ? `Enter ${count(reports.value.length, 'report')}` : 'Enter reports'));

const chosen = ref<string | null>(null);
const search = ref('');
const { items: found, loading, reload } = usePages<Participant>(
  () => `/api/v1/campaigns/${props.campaignId}/people`,
  () => ({ search: search.value, page_size: '20' }),
);
/** The field shows the name of whoever was chosen, which is nothing to search for. */
const find = debounce(() => {
  const name = found.value.find((p) => p.id === chosen.value);
  if (open.value && !(name && nameOf(name) === search.value)) void reload();
}, 300);
watch(search, find);

const at = ref('');
watch(open, (now) => {
  if (!now) return;
  way.value = 'one';
  reports.value = [];
  chosen.value = null;
  search.value = '';
  errors.value = {};
  at.value = format(new Date(props.person?.reported ?? Date.now()), "yyyy-MM-dd'T'HH:mm");
  if (!props.person) void reload();
});
async function save() {
  const id = props.person?.id ?? chosen.value;
  if (!id) return void (errors.value = { person: ['Choose who it was.'] });
  const time = new Date(at.value);
  const now = await submit(() => api<Participation>('POST', `/api/v1/participations/${id}/reported`, { at: Number.isNaN(time.getTime()) ? '' : time.toISOString() }));
  if (!now) return;
  open.value = false;
  emit('saved', now);
}
async function enter() {
  const done = await submit(() => api<{ entered: number }>('POST', `/api/v1/campaigns/${props.campaignId}/reports`, { reports: reports.value }));
  if (!done) return;
  open.value = false;
  toast.success(`${count(done.entered, 'report')} entered`);
  emit('entered');
}
</script>
