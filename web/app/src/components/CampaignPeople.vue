<template>
  <div class="d-flex align-center flex-wrap mb-4 filters">
    <v-text-field v-model="search" prepend-inner-icon="mdi-magnify" placeholder="Search" aria-label="Search" clearable density="compact" hide-details @update:model-value="later" />
    <v-select :model-value="step" :items="steps" label="Who" density="compact" hide-details @update:model-value="filter({ step: $event })" />
    <v-select v-if="departments.length > 1" :model-value="department" :items="departments" label="Department" density="compact" hide-details @update:model-value="filter({ department: $event })" />
  </div>
  <v-table v-if="items.length" class="ax-table">
    <caption class="sr-only">People</caption>
    <thead><tr><th>Person</th><th class="d-none d-md-table-cell">Department</th><th>How far</th><th class="d-none d-sm-table-cell">Password</th><th class="d-none d-lg-table-cell">Reported</th></tr></thead>
    <tbody>
      <tr v-for="p in items" :key="p.id">
        <td class="wrap py-2"><router-link :to="{ name: 'campaign-person', params: { campaignId: campaign.id, personId: p.id } }">{{ nameOf(p) }}</router-link><div v-if="nameOf(p) !== p.email" class="muted">{{ p.email }}</div></td>
        <td class="wrap d-none d-md-table-cell">{{ p.department || '—' }}</td>
        <td class="wrap">{{ p.reached }}<div v-if="p.verdict" class="muted d-sm-none">{{ FOUND[p.verdict] }}</div></td>
        <td class="d-none d-sm-table-cell">{{ p.verdict ? FOUND[p.verdict] : '—' }}</td>
        <td class="d-none d-lg-table-cell">{{ p.reported ? moment(p.reported) : '—' }}</td>
      </tr>
    </tbody>
  </v-table>
  <p v-else-if="!loading" class="ax-empty">{{ search || step || department !== ALL ? 'Nobody found.' : 'Nobody takes part.' }}</p>
  <div v-if="next" class="text-center mt-4"><v-btn variant="outlined" :loading="loadingMore" @click="loadMore">Load more</v-btn></div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { debounce } from 'lodash-es';
import { useRoute, useRouter } from 'vue-router';
import { api } from '@/api/client';
import type { Campaign, Participant, Results } from '@/api/types';
import { usePages } from '@/composables/pages';
import { useRepeat } from '@/composables/repeat';
import { useToastStore } from '@/stores/toast';
import { moment } from '@/util/format';
import { FOUND, nameOf } from '@/util/review';

/** Not the name of a department. */
const ALL = '\0';

const props = defineProps<{ campaign: Campaign }>();
const route = useRoute();
const router = useRouter();
const toast = useToastStore();

/** What a number led here for stands in the address; what somebody searches for does not. */
const step = computed(() => String(route.query.step ?? ''));
const department = computed(() => (typeof route.query.department === 'string' ? route.query.department : ALL));
const search = ref<string | null>('');
const { items, next, loading, loadingMore, reload, refresh, loadMore } = usePages<Participant>(
  () => `/api/v1/campaigns/${props.campaign.id}/people`,
  () => ({ search: search.value || undefined, step: step.value || undefined, department: department.value === ALL ? undefined : [department.value] }),
);
const later = debounce(reload, 300);
watch([step, department], reload);
onMounted(reload);
useRepeat(refresh, () => (props.campaign.state === 'ended' ? 30_000 : 10_000));
function filter(to: { step?: string; department?: string }) {
  const now = { step: step.value, department: department.value, ...to };
  void router.replace({ query: { step: now.step || undefined, department: now.department === ALL ? undefined : now.department } });
}

const r = ref<Results | null>(null);
onMounted(() => api<Results>('GET', `/api/v1/campaigns/${props.campaign.id}/results`).then((now) => (r.value = now), toast.error));
const steps = computed(() => [
  { value: '', title: 'Everybody' },
  ...(r.value?.steps ?? []).map((s) => ({ value: s.key, title: s.title })),
  { value: 'to_decide', title: 'Password not decided yet' },
  { value: 'finished', title: 'Reached the end' },
  ...(r.value?.scanned != null ? [{ value: 'scanned', title: 'Scanned a QR code' }] : []),
  ...(r.value?.attachments.length ? [{ value: 'opened_a_file', title: 'Opened an attachment' }] : []),
  { value: 'reported', title: 'Reported the email' },
  { value: 'not_clicked', title: 'Did not click' },
  { value: 'not_sent', title: 'Not sent' },
  { value: 'unclear', title: 'Maybe not sent' },
  { value: 'passed_on', title: 'Maybe passed on' },
  { value: 'not_let_in', title: 'Not let in' },
]);
const departments = computed(() => [{ value: ALL, title: 'All departments' }, ...(r.value?.departments ?? []).map((d) => ({ value: d.name ?? '', title: d.name ?? 'No department' }))]);
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; min-width: 0; }
.filters { gap: 12px; }
.filters > * { flex: 1 1 220px; max-width: 320px; }
</style>
