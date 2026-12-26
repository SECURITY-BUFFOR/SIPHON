<template>
  <template v-if="p">
    <company-tabs :company-id="p.company.id" active="company-engagements" />
    <div class="page">
      <div class="page-header">
        <div class="wrap">
          <h1 class="ax-h1">{{ nameOf(p.person) }}</h1>
          <div class="muted">{{ [p.person.email, p.person.position, p.person.department].filter(Boolean).join(' · ') }}</div>
        </div>
        <v-spacer />
        <template v-if="canEnter">
          <v-btn variant="outlined" @click="entering = true">{{ p.reported ? 'Change the report' : 'Enter a report' }}</v-btn>
          <confirm-dialog v-if="p.reported" title="Take back the report?" :text="`${nameOf(p.person)} no longer counts as somebody who reported the email.`" button-text="Take back" :action="takeBack">
            <template #activator="{ props: a }"><v-btn v-bind="a" variant="outlined">They did not report it</v-btn></template>
          </confirm-dialog>
        </template>
      </div>
      <div class="ax-two-col">
        <v-card tag="section" class="pa-4" aria-labelledby="happened">
          <h2 id="happened" class="ax-h3 mb-2">What happened</h2>
          <p v-if="!p.timeline.length" class="muted">Nothing yet.</p>
          <ol class="lines">
            <li v-for="(l, i) in p.timeline" :key="i">
              <time :datetime="l.at">{{ dateTime(l.at) }}</time>
              <div class="wrap">
                {{ l.text }} <span v-if="l.mark" class="mark">{{ l.mark }}</span>
                <div v-if="l.detail" class="muted">{{ l.detail }}</div>
                <div v-if="i === 0 || from(l) !== from(p.timeline[i - 1])" class="muted">{{ from(l) }}</div>
              </div>
            </li>
          </ol>
          <p v-if="p.timeline_is_cut" class="ax-meta">There were more visits by programs than fit here.</p>
          <data-credit :type="source" />
        </v-card>
        <v-card tag="section" class="pa-4" aria-labelledby="gave">
          <h2 id="gave" class="ax-h3 mb-2">What they gave</h2>
          <p v-if="!p.given.length" class="muted">Nothing.</p>
          <dl v-if="p.passwords.length" class="ax-facts mb-4">
            <template v-for="w in p.passwords" :key="w.service?.id ?? ''"><dt>{{ w.service?.name ?? 'Password' }}</dt><dd>{{ count(w.attempts, 'attempt') }} · <b>{{ FOUND[w.verdict] }}</b></dd></template>
          </dl>
          <div v-for="(f, i) in p.given" :key="i" class="form">
            <h3 class="ax-label">{{ f.stage.name }}, {{ dateTime(f.at) }}</h3>
            <dl class="ax-facts">
              <template v-for="(a, n) in f.answers" :key="n"><dt class="wrap">{{ a.label }}</dt><dd :class="{ muted: !a.given || a.value === null }">{{ answered(a) }}</dd></template>
            </dl>
          </div>
        </v-card>
      </div>
      <report-form v-model="entering" :campaign-id="p.campaign.id" :person="p.person" @saved="p = $event" />
    </div>
  </template>
  <v-progress-linear v-else indeterminate />
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRoute } from 'vue-router';
import { api } from '@/api/client';
import type { Participation, TimelineLine } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useRepeat } from '@/composables/repeat';
import { useBreadcrumbs } from '@/stores/appbar';
import { pathToCampaign } from '@/util/campaign';
import { countryName, loadCountries } from '@/util/countries';
import { count, dateTime } from '@/util/format';
import { FOUND, nameOf } from '@/util/review';
import CompanyTabs from '@/components/CompanyTabs.vue';
import ConfirmDialog from '@/components/ConfirmDialog.vue';
import DataCredit from '@/components/DataCredit.vue';
import ReportForm from '@/components/ReportForm.vue';

const route = useRoute();
const loadError = useLoadError();
const p = ref<Participation | null>(null);
const url = computed(() => `/api/v1/participations/${encodeURIComponent(String(route.params.personId))}`);
const canEnter = computed(() => !!p.value?.company.roles.includes('operator'));
const campaign = computed(() => ({ name: 'campaign', params: { campaignId: p.value?.campaign.id } }));
useBreadcrumbs(() =>
  p.value ? [{ title: 'Companies', to: { name: 'companies' } }, ...pathToCampaign(p.value.company, p.value.engagement), { title: p.value.campaign.name, to: campaign.value }, { title: nameOf(p.value.person) }] : null,
);

let turn = 0;
async function read() {
  const mine = ++turn;
  const now = await api<Participation>('GET', url.value);
  if (mine === turn) p.value = now;
}
watch(() => route.params.personId, (id) => id && void read().catch(loadError), { immediate: true });
/** From where; said again only when it changes. */
const from = (l: TimelineLine) => [l.country ? countryName(l.country) : '', l.program, l.ip].filter(Boolean).join(' · ');
/** Where the names of the countries come from. */
const source = ref<string | null>(null);
watch(
  () => p.value?.timeline.some((l) => l.country),
  (shown) => shown && void loadCountries().then((data) => (source.value = data.type), () => {}),
);
const entering = ref(false);
useRepeat(read, () => (entering.value ? Infinity : 10_000));
async function takeBack() {
  turn++;
  p.value = await api<Participation>('DELETE', `${url.value}/reported`);
}

const SAID: Record<string, string> = { password: 'A password, only for reviewers', masked_password: 'A password, which was not collected', one_time_code: 'That a code was given', record_only: 'That it was filled in' };
const answered = (a: Participation['given'][number]['answers'][number]) => (a.given ? (a.value ?? SAID[a.handling]) : 'Left empty');
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; min-width: 0; }
.lines { list-style: none; margin: 0; padding: 0; }
.lines > li { display: grid; grid-template-columns: 124px minmax(0, 1fr); gap: 2px 12px; padding: 8px 0; }
.lines > li + li, .form + .form { border-top: 1px solid var(--ax-line); }
time { color: rgba(var(--v-theme-on-surface), var(--v-medium-emphasis-opacity)); font-variant-numeric: tabular-nums; }
.mark { border: 1px dashed rgba(var(--v-theme-on-surface), 0.6); padding: 0 6px; font-size: 13px; }
.form { padding: 10px 0; }
.form > h3 { margin: 0 0 6px; }
.form > .ax-facts { grid-template-columns: minmax(0, 2fr) minmax(0, 3fr); }
@media (max-width: 600px) { .lines > li { grid-template-columns: minmax(0, 1fr); } }
</style>
