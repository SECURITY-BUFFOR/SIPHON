<template>
  <div class="page">
    <div class="page-header">
      <h1 class="ax-h1">Results</h1>
      <v-spacer />
      <template v-if="v?.available.length">
        <v-btn variant="outlined" @click="choose">Choose campaigns: {{ v.campaigns.length }}</v-btn>
        <save-results
          :url="`${url}/export`"
          :tables="OF_COMPARISON"
          everything="the campaigns side by side, and for each one its people, forms with their answers, passwords, and what happened when and from where"
          :draft-of="company.roles.includes('reviewer') ? company.id : undefined"
          :more="{ campaigns: v.campaigns.map((c) => c.id) }"
        />
      </template>
    </div>

    <div v-if="wrong" class="ax-empty">
      <div role="alert">{{ wrong }}</div>
      <v-btn variant="outlined" class="mt-3" :to="{ query: {} }">Show the last campaigns</v-btn>
    </div>
    <v-progress-linear v-else-if="!v" indeterminate />
    <div v-else-if="!v.available.length" class="ax-empty">
      <div>No campaign has started yet.</div>
      <div>The results of all campaigns of this company are here side by side.</div>
    </div>
    <template v-else>
      <p v-if="v.campaigns.length > 1" class="ax-meta mb-5 note">Campaigns with different emails are not equally hard to see through. A lower number alone does not prove that people learned something.</p>
      <p v-else class="ax-meta mb-5 note">{{ v.available.length > 1 ? 'Choose a second campaign to compare them.' : 'With a second campaign you can compare them here.' }}</p>

      <section class="mb-8" aria-labelledby="campaigns">
        <h2 id="campaigns" class="ax-h3 mb-3">Campaigns</h2>
        <v-table class="ax-table campaigns">
          <thead><tr><th class="name">Campaign</th><th v-for="m in MEASURES" :key="m.key">{{ m.title }}</th><th class="n first">First report</th></tr></thead>
          <tbody>
            <tr v-for="c in v.campaigns" :key="c.id">
              <td class="wrap name">
                <router-link :to="{ name: 'campaign', params: { campaignId: c.id } }">{{ c.name }}</router-link>
                <div class="muted small">{{ day(c.started_at) }} · {{ c.engagement.name }} · {{ c.sent.toLocaleString('en') }} sent</div>
              </td>
              <td v-for="m in MEASURES" :key="m.key" :data-name="m.title">
                <div class="part" :title="`${m.title}: ${c[m.key]} of ${c.sent}`"><div class="track" aria-hidden="true"><i v-if="c[m.key]" :class="m.colour" :style="width(c[m.key], c.sent, most)" /></div><span class="n">{{ percent(c[m.key], c.sent) }}</span></div>
                <router-link v-if="c[m.key]" class="muted small" :to="who(c.id, { step: m.key })">{{ people(c[m.key]) }}</router-link><span v-else class="muted small">Nobody</span>
                <div v-if="m.key === 'real' && c.to_decide" class="muted small">{{ c.to_decide.toLocaleString('en') }} not decided yet</div>
              </td>
              <td class="n" data-name="First report">{{ c.first_report === null ? 'None' : span(c.first_report) }}</td>
            </tr>
          </tbody>
        </v-table>
      </section>

      <section v-if="v.departments.some((d) => d.name)" class="mb-8" aria-labelledby="departments">
        <div class="d-flex flex-wrap align-center ga-4 mb-3">
          <h2 id="departments" class="ax-h3">Departments</h2>
          <v-select v-model="measure" class="measure" label="Share that" :items="MEASURES.map((m) => ({ title: m.share, value: m.key }))" density="compact" hide-details />
        </div>
        <v-table class="ax-table departments" :style="{ '--campaigns': v.campaigns.length }">
          <thead><tr><th>Department</th><th v-for="c in v.campaigns" :key="c.id" class="wrap">{{ c.label }}</th></tr></thead>
          <tbody>
            <tr v-for="d in departments.slice(0, all ? undefined : FEW)" :key="d.name ?? ''">
              <td class="wrap py-2">{{ d.name ?? 'No department' }}</td>
              <td v-for="(n, i) in d.campaigns" :key="v.campaigns[i].id">
                <div v-if="n" class="part" :title="`${d.name ?? 'No department'}, ${v.campaigns[i].label}: ${n[measure]} of ${n.sent}`">
                  <div class="track" aria-hidden="true"><i v-if="n[measure]" :class="chosen.colour" :style="width(n[measure], n.sent, mostHere)" /></div>
                  <router-link class="n" :to="who(v.campaigns[i].id, { step: measure, department: d.name ?? '' })">{{ percent(n[measure], n.sent) }}</router-link>
                </div>
                <span v-else class="sr-only">Not in this campaign</span>
              </td>
            </tr>
          </tbody>
        </v-table>
        <v-btn v-if="departments.length > FEW && !all" variant="outlined" class="mt-3" @click="all = true">Show all {{ departments.length }}</v-btn>
      </section>

      <section v-if="v.campaigns.length > 1" class="mb-8" aria-labelledby="again">
        <h2 id="again" class="ax-h3 mb-3">Gave a password more than once</h2>
        <v-table v-if="v.again.total" class="ax-table">
          <thead><tr><th>Person</th><th class="d-none d-md-table-cell">Department</th><th class="n d-none d-sm-table-cell">Campaigns</th><th>Which</th></tr></thead>
          <tbody>
            <tr v-for="p in v.again.people" :key="p.email">
              <td class="wrap py-2">{{ `${p.first_name} ${p.last_name}`.trim() || p.email }}<div v-if="p.first_name || p.last_name" class="muted small">{{ p.email }}</div></td>
              <td class="wrap d-none d-md-table-cell">{{ p.department }}</td>
              <td class="n d-none d-sm-table-cell">{{ p.campaigns.length }} of {{ p.of }}</td>
              <td class="wrap py-2"><template v-for="(c, i) in p.campaigns" :key="c.id">{{ i ? ', ' : '' }}<router-link :to="{ name: 'campaign-person', params: { campaignId: c.id, personId: c.participation } }">{{ c.label }}</router-link></template></td>
            </tr>
          </tbody>
        </v-table>
        <p v-else class="muted mb-0">Nobody did in these campaigns.</p>
        <p v-if="v.again.total > v.again.people.length" class="ax-meta mt-2">These are the first {{ v.again.people.length }} of {{ v.again.total.toLocaleString('en') }}. The Excel file has all.</p>
      </section>
    </template>

    <form-dialog v-model="choosing" title="Choose campaigns" button-text="Show" @submit="show">
      <p class="ax-meta">At most {{ MOST }} at once.</p>
      <div class="choices">
        <v-checkbox v-for="c in v?.available" :key="c.id" v-model="picked" :value="c.id" :label="c.name" density="compact" :disabled="picked.length >= MOST && !picked.includes(c.id)" persistent-hint :hint="`${day(c.started_at)} · ${c.engagement.name}`" />
      </div>
      <p v-if="!picked.length" class="ax-problem" role="alert">Choose at least one.</p>
    </form-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRoute, useRouter, type LocationQueryRaw } from 'vue-router';
import { api, ApiError, qs } from '@/api/client';
import type { Company, Compared, Comparison } from '@/api/types';
import { useToastStore } from '@/stores/toast';
import { span } from '@/util/chart';
import { day, percent } from '@/util/format';
import { OF_COMPARISON } from '@/util/tables';
import FormDialog from '@/components/FormDialog.vue';
import SaveResults from '@/components/SaveResults.vue';

type Measure = 'clicked' | 'password' | 'real' | 'reported';
const MEASURES: { key: Measure; title: string; share: string; colour: string }[] = [
  { key: 'clicked', title: 'Clicked', share: 'clicked', colour: 'clicked' },
  { key: 'password', title: 'Gave a password', share: 'gave a password', colour: 'password' },
  { key: 'real', title: 'Real', share: 'gave a real password', colour: 'password' },
  { key: 'reported', title: 'Reported', share: 'reported', colour: 'reported' },
];
/** The server takes no more. */
const MOST = 12;
/** So many departments are on the page at first. */
const FEW = 12;

const props = defineProps<{ company: Company }>();
const route = useRoute();
const router = useRouter();
const toast = useToastStore();
const url = `/api/v1/companies/${props.company.id}/results`;
const v = ref<Comparison | null>(null);
/** What is wrong with the campaigns in the address. */
const wrong = ref('');

let turn = 0;
watch(
  () => String(route.query.campaigns ?? ''),
  async (campaigns) => {
    if (route.name !== 'company-results') return;
    const mine = ++turn;
    [v.value, wrong.value] = [null, ''];
    try {
      const found = await api<Comparison>('GET', `${url}${qs({ campaigns })}`);
      if (mine === turn) v.value = found;
    } catch (e) {
      if (mine !== turn) return;
      if (e instanceof ApiError && e.status === 400) wrong.value = e.messages.join(' ');
      else toast.error(e);
    }
  },
  { immediate: true },
);

const people = (n: number) => (n === 1 ? '1 person' : `${n.toLocaleString('en')} people`);
const who = (campaignId: string, query: LocationQueryRaw) => ({ name: 'campaign', params: { campaignId, tab: 'people' }, query });
const share = (n: number, of: number) => (of ? n / of : 0);
const width = (n: number, of: number, longest: number) => ({ width: `${(100 * share(n, of)) / (longest || 1)}%` });
/** The largest share of a table, which has the longest bar. */
const most = computed(() => Math.max(0, ...(v.value?.campaigns ?? []).flatMap((c) => MEASURES.map((m) => share(c[m.key], c.sent)))));

const measure = ref<Measure>('password');
const all = ref(false);
const chosen = computed(() => MEASURES.find((m) => m.key === measure.value)!);
const of = (n: Compared | null | undefined) => (n ? share(n[measure.value], n.sent) : -1);
const mostHere = computed(() => Math.max(0, ...(v.value?.departments ?? []).flatMap((d) => d.campaigns.map(of))));
/** Where it was worst in the last campaign comes first. */
const departments = computed(() => [...(v.value?.departments ?? [])].sort((a, b) => of(b.campaigns.at(-1)) - of(a.campaigns.at(-1))));

const choosing = ref(false);
const picked = ref<string[]>([]);
function choose() {
  picked.value = v.value?.campaigns.map((c) => c.id) ?? [];
  choosing.value = true;
}
async function show() {
  if (!picked.value.length) return;
  choosing.value = false;
  await router.push({ query: { campaigns: picked.value.join(',') } });
}
</script>

<style scoped lang="scss">
.note { max-width: 72ch; }
.wrap { overflow-wrap: anywhere; min-width: 0; }
.small { font-size: 13px; }
.n { text-align: right !important; font-variant-numeric: tabular-nums; white-space: nowrap; }
.part { display: grid; grid-template-columns: minmax(40px, 1fr) 44px; gap: 10px; align-items: center; }
.track { height: 10px; border-left: 1px solid rgba(var(--v-theme-on-surface), 0.6); }
.track i { display: block; height: 100%; min-width: 2px; }
.clicked { background: var(--ax-clicked); }
.password { background: var(--ax-password); }
.reported { background: var(--ax-reported); }
.measure { flex: 0 1 260px; }
.choices { max-height: 50vh; overflow-y: auto; }
// A bar can only be compared with those of other columns when all columns are equally wide.
.campaigns :deep(table), .departments :deep(table) { table-layout: fixed; }
.campaigns td { padding-block: 10px !important; vertical-align: top; }
.name { width: 26%; }
.first { width: 146px; }
.departments { --name: 200px; }
.departments :deep(table) { min-width: calc(var(--name) + var(--campaigns) * 150px); }
.campaigns th, .departments th { padding-block: 8px !important; white-space: normal !important; overflow-wrap: anywhere; }
.departments :is(th, td):first-child { position: sticky; left: 0; z-index: 1; width: var(--name); }
.departments th:first-child, .departments td.wrap:first-child { background: rgb(var(--v-theme-surface)) !important; }
@media (max-width: 959px) {
  .departments { --name: 124px; }
  .campaigns :deep(thead) { display: none; }
  .campaigns :deep(tr) { display: block; padding: 8px 0; }
  .campaigns :deep(tr + tr) { border-top: 1px solid var(--ax-line); }
  .campaigns td { display: block; width: auto; height: auto !important; border: 0 !important; padding-block: 5px !important; text-align: left !important; }
  .campaigns td[data-name]::before { content: attr(data-name); display: block; font-size: 13px; }
}
</style>
