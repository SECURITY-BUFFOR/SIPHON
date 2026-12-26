<template>
  <section v-if="p" class="mb-8" aria-labelledby="pace">
    <h2 id="pace" class="ax-h3 mb-3">How fast</h2>
    <p v-if="!p.days" class="muted mb-0">Nobody has clicked or reported the email yet.</p>
    <template v-else>
      <div class="stats">
        <div v-for="s in stats" :key="s.what"><b>{{ s.value }}</b><span>{{ s.what }}</span><span v-if="s.more" class="muted">{{ s.more }}</span></div>
      </div>
      <div class="legend"><span v-for="key in KEYS" :key="key"><i class="ax-key" :class="key" />{{ KINDS[key].name }}</span></div>
      <div class="ax-two-col">
        <v-card v-for="chart in charts" :key="chart.title" class="pa-4">
          <div class="d-flex justify-space-between ga-3 mb-2">
            <h3 class="ax-h3">{{ chart.title }}</h3>
            <picture-button :title="chart.title" :campaign="campaign.name" :make="() => picture(chart.title, chart.below, chart.axis, chart.lines)" />
          </div>
          <line-chart :x="chart.axis" :lines="chart.lines" :label="chart.title" />
        </v-card>
      </div>
      <p v-if="p.without_time" class="ax-meta mt-3 mb-0">{{ people(p.without_time) }} {{ p.without_time === 1 ? 'is' : 'are' }} missing in “After the email”: it is not known when their email left.</p>
      <button type="button" class="link mt-3 table-link" :aria-expanded="open" @click="open = !open">{{ open ? 'Hide the table' : 'Show the numbers as a table' }}</button>
      <div v-if="open" class="ax-two-col mt-3">
        <v-table v-for="chart in charts" :key="chart.title" class="ax-table numbers" height="420" fixed-header>
          <caption class="sr-only">{{ chart.title }}</caption>
          <thead><tr><th>{{ chart.title }}</th><th v-for="key in KEYS" :key="key" class="n">{{ KINDS[key].end }}</th></tr></thead>
          <tbody>
            <tr v-for="(_, i) in chart.axis.points" :key="i"><td>{{ chart.row(i) }}</td><td v-for="key in KEYS" :key="key" class="n">{{ number(chart.lines[key][i]) }}</td></tr>
          </tbody>
        </v-table>
      </div>
    </template>
  </section>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { api } from '@/api/client';
import type { Campaign, Pace } from '@/api/types';
import { useRepeat } from '@/composables/repeat';
import { useToastStore } from '@/stores/toast';
import { afterEmail, type Axis, byDays, KEYS, KINDS, type Lines, number, span } from '@/util/chart';
import { count as people } from '@/util/people';
import { picture } from '@/util/picture';
import LineChart from '@/components/LineChart.vue';
import PictureButton from '@/components/PictureButton.vue';

const props = defineProps<{ campaign: Campaign }>();
const toast = useToastStore();
const p = ref<Pace | null>(null);
const open = ref(false);
async function read() {
  p.value = await api<Pace>('GET', `/api/v1/campaigns/${props.campaign.id}/pace`);
}
onMounted(() => read().catch(toast.error));
useRepeat(read, () => (props.campaign.state === 'ended' ? 60_000 : 10_000));

const last = (line: number[] | undefined) => line?.[line.length - 1] ?? 0;
const stats = computed(() => {
  const { first_click, half_of_clicks, first_password, first_report, before_first_report: before, days } = p.value!;
  /** `until` when it is known how long it took, and `did` when nobody did it. */
  const stat = (seconds: number | null, until: string, more: string, did: string, some: number) => {
    if (seconds !== null) return { value: span(seconds), what: `until ${until}`, more };
    return some ? { value: 'Unknown', what: `until ${until}`, more: 'it is not known when their email left' } : { value: 'Nobody', what: did, more: '' };
  };
  const first = 'after the first email';
  const by = before && `${first}. By then ${people(before.clicked)} had clicked and ${before.password.toLocaleString('en')} had given a password.`;
  return [
    stat(first_click, 'the first click', first, 'has clicked', last(days?.clicked)),
    stat(half_of_clicks, 'half of the clicks', 'each after their own email', 'has clicked', last(days?.clicked)),
    stat(first_password, 'the first password', first, 'has given a password', last(days?.password)),
    stat(first_report, 'the first report', by ?? first, 'has reported the email', last(days?.reported)),
  ];
});

type Chart = { title: string; below: string; axis: Axis; lines: Lines; row: (i: number) => string };
const charts = computed<Chart[]>(() => {
  const { after_email: after, days } = p.value!;
  const found: Chart[] = [];
  if (after) found.push({ title: 'After the email', below: 'People by the time after their own email', axis: afterEmail(after.seconds), lines: after, row: (i) => span(after.seconds[i]) });
  if (days) {
    const axis = byDays(days, props.campaign.schedule.time_zone);
    found.push({ title: 'Day by day', below: 'People by day', axis, lines: days, row: axis.say });
  }
  return found;
});
</script>

<style scoped>
.stats { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)) minmax(0, 2fr); border: 1px solid var(--ax-line); margin-bottom: 20px; }
.stats > div { padding: 12px 16px; display: grid; align-content: start; }
.stats > div + div { border-left: 1px solid var(--ax-line); }
.stats b { font-size: 24px; line-height: 32px; font-weight: 600; }
.legend { display: flex; flex-wrap: wrap; gap: 4px 20px; margin-bottom: 12px; }
.table-link { display: block; font-weight: 400; }
.n { text-align: right !important; font-variant-numeric: tabular-nums; }
.numbers :deep(table) { white-space: nowrap; }
@media (max-width: 1100px) {
  .stats { grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); }
  .stats > div:nth-child(3) { border-left: 0; }
  .stats > div:nth-child(n + 3) { border-top: 1px solid var(--ax-line); }
}
@media (max-width: 600px) { .stats b { font-size: 19px; line-height: 28px; } }
</style>
