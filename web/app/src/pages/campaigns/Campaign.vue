<template>
  <template v-if="c">
    <company-tabs :company-id="c.company.id" active="company-engagements" />
    <div class="page">
      <div class="page-header">
        <h1 class="ax-h1 wrap">{{ c.name }}</h1>
        <campaign-state :campaign="c" />
        <v-spacer />
        <save-results
          v-if="c.started_at"
          :key="c.id"
          :url="`${url}/export`"
          :tables="OF_CAMPAIGN"
          everything="summary, departments, services, pages, choices, automatic visits, people, each form with its answers, passwords, and what happened when and from where"
          :draft-of="c.company.roles.includes('reviewer') ? c.id : undefined"
        />
        <template v-if="canChange">
          <v-btn v-if="c.state !== 'ended'" variant="outlined" :disabled="!c.sender || !c.address" @click="testing = true">Send me a test</v-btn>
          <v-btn v-if="c.state === 'draft'" color="primary" :disabled="stops || checking" @click="ask('start')">Start</v-btn>
          <v-btn v-if="c.state === 'waiting' || c.state === 'running'" variant="outlined" prepend-icon="mdi-pause" :loading="busy" @click="step('pause')">Pause sending</v-btn>
          <v-btn v-if="c.state === 'paused' && c.engagement.state !== 'stopped'" color="primary" prepend-icon="mdi-play" :loading="busy" @click="step('continue')">Continue</v-btn>
          <v-btn v-if="going" variant="outlined" color="error" @click="ask('end')">Finish campaign</v-btn>
          <action-menu label="More about this campaign" :actions="more" />
        </template>
      </div>

      <nav v-if="tabs.length > 1" class="ax-tabs" aria-label="Campaign">
        <router-link v-for="t in tabs" :key="t.tab" :to="{ name: 'campaign', params: { campaignId: c.id, tab: t.tab } }" :class="{ on: t.tab === tab }" :aria-current="t.tab === tab ? 'page' : undefined">{{ t.title }}</router-link>
      </nav>

      <campaign-review v-if="tab === 'review'" :key="c.id" :campaign="c" />
      <campaign-people v-else-if="tab === 'people'" :key="c.id" :campaign="c" />
      <template v-else>
      <section v-if="c.problem" class="ax-notice ax-notice--stop" aria-labelledby="broken">
        <h2 id="broken">Nobody can open the pages</h2>
        <ul><li class="wrap">{{ c.problem }}</li></ul>
      </section>

      <section v-if="c.paused" class="ax-notice" :class="{ 'ax-notice--stop': c.paused.why !== 'operator' }" aria-labelledby="paused">
        <h2 id="paused">No emails go out</h2>
        <ul>
          <li v-if="c.engagement.state === 'stopped'" class="d-block">The engagement <router-link :to="engagement" class="link">{{ c.engagement.name }}</router-link> was stopped, so its pages are closed, too. Resume it, or finish this campaign.</li>
          <template v-else>
            <li v-if="c.paused.reason" class="wrap">{{ c.paused.reason }}</li>
            <li>{{ PAUSED[c.paused.why] }}</li>
          </template>
          <li class="muted">Paused since {{ moment(c.paused.since) }}</li>
        </ul>
      </section>

      <section v-if="going && (c.backup === 'failed' || c.backup === 'off')" class="ax-notice" aria-labelledby="backup">
        <h2 id="backup">Backup</h2>
        <ul><li>{{ c.backup === 'failed' ? 'The backup at the start failed.' : 'There was no backup at the start: this server makes none.' }} If the server is lost before the next one, nobody can tell whose links these are.</li></ul>
      </section>

      <section v-if="c.checks?.length" class="ax-notice" aria-labelledby="checks">
        <h2 id="checks">{{ stops ? 'Before it can start' : 'Ready to start' }}</h2>
        <ul>
          <li v-for="(x, i) in c.checks" :key="i" class="check">
            <span class="mark" :class="{ 'mark--no': !x.ready && x.required && !asking(x) }">{{ asking(x) ? 'Checking' : x.ready ? 'Ready' : x.required ? 'Missing' : 'Advice' }}</span>
            <span class="wrap">{{ x.text }}</span>
            <template v-if="canChange && !x.ready">
              <v-btn v-if="fix(x)" variant="outlined" size="small" :to="fix(x)?.to" :disabled="busy || asking(x)" @click="fix(x)?.run?.()">{{ fix(x)?.title }}</v-btn>
            </template>
          </li>
        </ul>
      </section>

      <campaign-results v-if="s" :key="c.id" :campaign="c">
        <dt>Sent</dt>
        <dd>{{ s.sent }} of {{ c.people }}<span v-if="s.on_its_way" class="muted">, {{ s.on_its_way }} on the way</span></dd>
        <template v-if="s.refused"><dt>Refused</dt><dd>{{ s.refused }}</dd></template>
        <template v-if="s.unclear"><dt>Unclear</dt><dd>{{ s.unclear }}</dd></template>
        <template v-if="c.state === 'waiting'"><dt>Begins</dt><dd>{{ moment(c.begins!) }}</dd></template>
        <template v-if="s.waits"><dt>Waits</dt><dd class="ax-problem waits">{{ s.waits }}</dd></template>
        <template v-if="s.next && c.state !== 'paused' && c.state !== 'ended'">
          <template v-if="!s.waits && c.state === 'running'"><dt>Next</dt><dd>{{ moment(s.next) }}</dd></template>
          <dt>Last one</dt><dd>{{ moment(s.last!) }}</dd>
        </template>
        <template v-if="c.ended_at"><dt>Ended</dt><dd>{{ moment(c.ended_at) }}</dd></template>
      </campaign-results>

      <div class="parts mb-8">
        <div v-for="p in parts" :key="p.name" role="group" :aria-label="p.name" class="part">
          <span class="muted">{{ p.name }}</span>
          <div class="wrap"><b>{{ p.title }}</b><div class="muted">{{ p.text }}</div></div>
          <v-btn v-if="p.to" variant="outlined" size="small" :to="p.to">{{ canEdit ? 'Edit' : 'Open' }}</v-btn>
          <v-btn v-else-if="p.part" variant="outlined" size="small" :aria-label="`Change ${p.name}`" @click="change(p.part)">Change</v-btn>
        </div>
      </div>

      <section v-if="problems.length" class="mb-8" aria-labelledby="problems">
        <h2 id="problems" class="ax-h3 mb-3">Not delivered</h2>
        <v-table class="ax-table problems">
          <thead><tr><th>Person</th><th>What happened</th><th class="d-none d-md-table-cell">When</th><th v-if="canEdit"><span class="sr-only">Actions</span></th></tr></thead>
          <tbody>
            <tr v-for="p in problems" :key="p.id">
              <td class="wrap py-2">{{ p.first_name }} {{ p.last_name }}<div class="muted">{{ p.email }}</div></td>
              <td class="wrap py-2">{{ SENDING[p.sending] }}<div class="muted">{{ p.reason }}</div></td>
              <td class="d-none d-md-table-cell">{{ p.at ? moment(p.at) : '—' }}</td>
              <td v-if="canEdit" class="again py-2"><v-btn v-if="p.sending !== 'planned'" variant="outlined" size="small" :disabled="busy" @click="again(p)">Send again</v-btn></td>
            </tr>
          </tbody>
        </v-table>
        <p v-if="problems.length >= 500" class="ax-meta mt-2">These are the first 500.</p>
      </section>

      <section v-if="versions.length" class="mb-8" aria-labelledby="versions">
        <h2 id="versions" class="ax-h3 mb-3">Earlier versions</h2>
        <v-table v-if="all || lasting.length" class="ax-table">
          <thead><tr><th>Version</th><th>From</th><th class="d-none d-sm-table-cell">Until</th></tr></thead>
          <tbody>
            <tr v-for="v in all ? versions : lasting" :key="v.number">
              <td><router-link :to="{ name: 'campaign-version', params: { campaignId: c.id, number: v.number } }">Version {{ v.number }}</router-link></td>
              <td>{{ dateTime(v.since) }}</td>
              <td class="d-none d-sm-table-cell">{{ dateTime(v.until) }}</td>
            </tr>
          </tbody>
        </v-table>
        <v-btn v-if="!all && lasting.length < versions.length" variant="text" size="small" class="mt-2" @click="all = true">Show {{ versions.length - lasting.length }} that lasted less than a minute</v-btn>
      </section>

      </template>

      <campaign-form v-model="changing" :campaign="c" :part="part" @saved="show" />
      <campaign-test v-model="testing" :campaign="c" />
      <stage-form v-if="scenario" v-model="editing" :scenario="scenario" :stage="stage" @saved="load" />
      <form-dialog v-model="keeping" title="Save as a scenario" :busy="busy" @submit="save">
        <p class="ax-meta">{{ c.company.name }} gets a scenario with these pages and this email. People, answers and dates stay out.</p>
        <v-text-field v-model="title" label="Name" autofocus :error-messages="errors.name" />
      </form-dialog>
      <save-to-library v-model="leaving" :scenario-id="c.scenario.id" :client="c.company.name" />
      <form-dialog v-model="asked" :title="question.title" :button-text="question.button" :color="question.color" :busy="busy" @submit="question.run">
        <p v-for="text in question.text" :key="text">{{ text }}</p>
      </form-dialog>
    </div>
  </template>
  <v-progress-linear v-else indeterminate />
</template>

<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue';
import { useRoute, useRouter, type RouteLocationRaw } from 'vue-router';
import { api } from '@/api/client';
import type { Campaign, CampaignCheck, CampaignVersion, Scenario, SendingProblem, StageShort } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useRepeat } from '@/composables/repeat';
import { useSubmit } from '@/composables/submit';
import { useBreadcrumbs } from '@/stores/appbar';
import { useAuthStore } from '@/stores/auth';
import { FINISH, pathToCampaign, schedule } from '@/util/campaign';
import { OF_CAMPAIGN } from '@/util/tables';
import { count, dateTime, moment } from '@/util/format';
import ActionMenu, { type Action } from '@/components/ActionMenu.vue';
import CampaignPeople from '@/components/CampaignPeople.vue';
import CampaignResults from '@/components/CampaignResults.vue';
import CampaignReview from '@/components/CampaignReview.vue';
import CampaignForm, { type Part } from '@/components/CampaignForm.vue';
import CampaignState from '@/components/CampaignState.vue';
import CampaignTest from '@/components/CampaignTest.vue';
import CompanyTabs from '@/components/CompanyTabs.vue';
import FormDialog from '@/components/FormDialog.vue';
import SaveResults from '@/components/SaveResults.vue';
import SaveToLibrary from '@/components/SaveToLibrary.vue';
import StageForm from '@/components/StageForm.vue';

const PAUSED = {
  operator: 'Its pages stay open.',
  stopped: 'The engagement was stopped and goes on again, so its pages are open. Continue when emails may go out, too.',
  restored: 'SIPHON was restored from a backup. It does not know which emails went out after that backup was made, so some people may get one twice. Continue when that is all right.',
  sender: 'Its pages stay open. Continue when this is solved.',
};
const SENDING = { refused: 'Refused', unclear: 'Unclear, it may have arrived', planned: 'It is tried again' };

const route = useRoute();
const router = useRouter();
const loadError = useLoadError();
const auth = useAuthStore();
const { busy, errors, submit } = useSubmit('name');
const c = ref<Campaign | null>(null);
const problems = ref<SendingProblem[]>([]);
const versions = ref<CampaignVersion[]>([]);
/** Whoever uploads five pictures makes five versions in a row. */
const lasting = computed(() => versions.value.filter((v) => Date.parse(v.until) - Date.parse(v.since) >= 60_000));
const all = ref(false);
const url = computed(() => `/api/v1/campaigns/${encodeURIComponent(String(route.params.campaignId))}`);
const canChange = computed(() => !!c.value?.company.roles.includes('operator'));
const canEdit = computed(() => canChange.value && c.value?.state !== 'ended');
const going = computed(() => !!c.value && c.value.state !== 'draft' && c.value.state !== 'ended');
const s = computed(() => c.value?.sending);
const tab = computed(() => String(route.params.tab ?? ''));
const tabs = computed(() => [
  { tab: '', title: 'Overview' },
  ...(c.value?.started_at ? [{ tab: 'people', title: 'People' }] : []),
  ...(c.value?.started_at && c.value.company.roles.includes('reviewer') ? [{ tab: 'review', title: 'Review' }] : []),
]);
const engagement = computed(() => ({ name: 'engagement', params: { engagementId: c.value?.engagement.id } }));
useBreadcrumbs(() => (c.value ? [{ title: 'Companies', to: { name: 'companies' } }, ...pathToCampaign(c.value.company, c.value.engagement), { title: c.value.name }] : null));

// ---- reading ----

let turn = 0;
/** An answer from before a change must not bring the old state back. */
async function read() {
  const mine = ++turn;
  // The address can be that of another page by the time of the second question.
  const here = url.value;
  const now = await api<Campaign>('GET', here);
  const [failed, earlier] = await Promise.all([
    now.started_at ? api<SendingProblem[]>('GET', `${here}/problems`) : [],
    now.version > 1 ? api<CampaignVersion[]>('GET', `${here}/versions`) : [],
  ]);
  if (mine !== turn) return;
  [c.value, problems.value, versions.value] = [now, failed, earlier];
}
const load = () => read().catch(loadError);
/** Until then something is likely to happen: a certificate, a confirmation, the first email. */
let quickUntil = 0;
function show(now: Campaign) {
  turn++;
  c.value = now;
  quickUntil = Date.now() + 30_000;
}
const rest = useRepeat(read, () => {
  const now = c.value;
  if (!now || now.state === 'ended') return 30_000;
  if (Date.now() < quickUntil || testing.value || s.value?.on_its_way || (now.started_at && !now.backup)) return 1500;
  return now.state === 'draft' ? 10_000 : 5000;
});
watch(
  () => route.params.campaignId,
  (id) => {
    if (!id) return; // on the way to another page
    c.value = null;
    void load();
  },
  { immediate: true },
);

// ---- before the start ----

const { busy: checking, submit: askOthers } = useSubmit();
const stops = computed(() => !!c.value?.checks?.some((x) => x.required && !x.ready));
/** Whether an answer from somewhere else is on its way for it. */
const asking = (x: CampaignCheck) => checking.value && (x.kind === 'open' || (x.kind === 'sender' && !!c.value?.sender));
/** Something else was chosen since the question that is on its way. */
let once = false;
async function check() {
  if (checking.value) {
    once = true;
    return;
  }
  do {
    once = false;
    const now = await askOthers(() => api<Campaign>('POST', `${url.value}/check`, {}));
    // An answer about what was chosen before says nothing any more.
    if (now && !once && now.id === c.value?.id) show(now);
  } while (once);
}
/** What the mail server and the web address say depends on it. */
const around = computed(() => {
  const now = c.value;
  if (now?.state !== 'draft' || !canChange.value || !(now.sender || now.address)) return '';
  const there = now.checks?.filter((x) => ['agent', 'certificate', 'visitors'].includes(x.kind) && x.ready);
  return JSON.stringify([now.id, now.sender, now.address, there?.map((x) => x.kind)]);
});
watch(around, (now) => now && void check());

type Fix = { title: string; to?: RouteLocationRaw; run?: () => unknown };
/** What helps with something that is missing. */
function fix(x: CampaignCheck): Fix | null {
  const scenarioId = c.value?.scenario.id;
  const choose = (part: Part, title = 'Choose'): Fix => ({ title, run: () => change(part) });
  switch (x.kind) {
    case 'engagement':
    case 'certificate': return { title: 'Open', to: engagement.value };
    case 'schedule': return choose('schedule', 'Change');
    case 'people': return choose('people');
    case 'domains': return { title: 'Leave them out', run: leaveOut };
    case 'service': return { title: 'Choose', run: () => editStage(x.stage) };
    case 'email':
    case 'page':
    case 'problems':
    case 'form':
      if (x.stage) return { title: 'Edit', to: { name: 'page', params: { scenarioId, stageId: x.stage } } };
      return { title: 'Edit', to: { name: x.kind === 'email' && c.value?.scenario.email ? 'email' : 'scenario', params: { scenarioId } } };
    case 'address':
    case 'https': return choose('address');
    case 'sender': return c.value?.sender ? { title: 'Check again', run: check } : choose('sender');
    case 'open': return { title: 'Check again', run: check };
    default: return null;
  }
}
async function leaveOut() {
  const now = await submit(() => api<Campaign>('PATCH', url.value, { leave_out: true }));
  if (now) show(now);
}
const scenario = ref<Scenario | null>(null);
const stage = ref<StageShort | null>(null);
const editing = ref(false);
async function editStage(id: string | null) {
  const now = await submit(() => api<Scenario>('GET', `/api/v1/scenarios/${c.value?.scenario.id}`));
  if (!now) return;
  scenario.value = now;
  stage.value = now.stages.find((p) => p.id === id) ?? null;
  if (!stage.value) return load();
  // The form fills itself in when it opens, so it has to be there before.
  await nextTick();
  editing.value = true;
}

// ---- what is chosen ----

type Row = { name: string; title: string; text: string; part?: Part; to?: RouteLocationRaw };
const parts = computed<Row[]>(() => {
  const now = c.value;
  if (!now) return [];
  const draft = now.state === 'draft';
  /** What can still change now. */
  const may = (part: Part, also = false) => (canEdit.value && (draft || also) ? part : undefined);
  const [first, limits] = schedule(now);
  const lists = now.lists.map((l) => l.name).join(' · ');
  return [
    {
      name: 'Pages and email',
      title: `${now.scenario.email ? '1 email' : 'No email'}, ${count(now.scenario.pages, 'page')}`,
      text: now.version > 1 ? `Version ${now.version}, since ${moment(now.version_since!)}` : draft ? 'Its own copy. Changes here do not touch the library.' : 'Its own copy. What you correct reaches people right away.',
      to: { name: 'scenario', params: { scenarioId: now.scenario.id } },
    },
    {
      name: 'People',
      title: now.people === null ? lists || 'Not chosen' : `${now.people === 1 ? '1 person' : `${now.people.toLocaleString('en')} people`}`,
      text: now.people === null ? (now.leave_out ? 'Without those whose address the engagement does not cover.' : '') : lists,
      part: may('people'),
    },
    { name: 'Sent from', title: now.sender?.name ?? 'Not chosen', text: now.sender?.from_address ?? '', part: may('sender', true) },
    { name: 'Web address', title: now.link_origin ?? now.address?.url ?? 'Not chosen', text: now.address ? `Agent ${now.address.agent}` : '', part: may('address') },
    { name: 'Schedule', title: first, text: limits, part: may('schedule') },
    {
      name: 'Links',
      title: now.close_links ? 'Closed after the last page' : 'Open until the end',
      text: `${now.close_links ? 'Whoever opens a finished link again sees only the last page.' : 'People can go through the pages more than once.'} ${now.picture ? 'An invisible picture counts who opens the email.' : 'Nobody learns who opened the email.'}`,
      part: may('links', true),
    },
  ];
});
const changing = ref(false);
const part = ref<Part>('name');
function change(what: Part) {
  part.value = what;
  changing.value = true;
}

// ---- steps ----

const testing = ref(false);
watch(testing, (now) => !now && void load());
async function step(name: 'start' | 'pause' | 'continue' | 'end') {
  const now = await submit(() => api<Campaign>('POST', `${url.value}/${name}`, {}));
  if (now) show(now);
  asked.value = false;
  await load();
}
type Question = { title: string; text: string[]; button: string; color?: string; run: () => unknown };
const asked = ref(false);
const question = ref<Question>({ title: '', text: [], button: '', run: () => {} });
function ask(what: 'start' | 'end' | 'delete') {
  const checks = c.value?.checks ?? [];
  const said = (kind: string) => checks.filter((x) => x.kind === kind).map((x) => x.text);
  question.value = {
    start: { title: 'Start campaign?', text: [...said('people'), ...said('schedule'), `Emails go out from ${c.value?.sender?.from_address}. Then it is fixed who takes part, when and where.`], button: 'Start', run: () => step('start') },
    end: { title: 'Finish campaign?', text: [FINISH], button: 'Finish campaign', color: 'error', run: () => step('end') },
    delete: { title: 'Delete campaign?', text: [`“${c.value?.name}” and its copy of the pages and the email are removed.`], button: 'Delete', color: 'error', run: remove },
  }[what];
  asked.value = true;
}
const more = computed<Action[]>(() => [
  { title: 'Rename', icon: 'mdi-pencil-outline', run: () => change('name') },
  { title: 'Save as a scenario', icon: 'mdi-content-save-outline', run: keepScenario },
  ...(auth.can.changeLibrary ? [{ title: 'Save to the library', icon: 'mdi-bookshelf', run: () => (leaving.value = true) }] : []),
  ...(c.value?.state === 'draft' ? [{ title: 'Delete', icon: 'mdi-delete-outline', run: () => ask('delete') }] : []),
]);
const [keeping, leaving, title] = [ref(false), ref(false), ref('')];
function keepScenario() {
  [title.value, errors.value, keeping.value] = [c.value?.name ?? '', {}, true];
}
async function save() {
  const now = c.value;
  if (!now) return;
  const made = await submit(() => api<Scenario>('POST', `/api/v1/scenarios/${now.scenario.id}/copy`, { company: now.company.id, name: title.value }));
  if (made) await router.push({ name: 'scenario', params: { scenarioId: made.id } });
}
async function remove() {
  const goOn = rest();
  const gone = await submit(async () => {
    await api('DELETE', url.value);
    return true;
  });
  asked.value = false;
  if (gone) return void (await router.push(engagement.value));
  goOn();
  await load();
}

// ---- emails that did not simply go out ----

async function send(p: SendingProblem) {
  await submit(() => api('POST', `/api/v1/participations/${p.id}/send_again`, {}));
  asked.value = false;
  quickUntil = Date.now() + 30_000;
  await load();
}
function again(p: SendingProblem) {
  if (p.sending === 'refused') return send(p);
  const text = [`The mail server did not say whether it took the email to ${p.email}. If it did, this person may get it twice.`];
  question.value = { title: 'Send it again?', text, button: 'Send again', run: () => send(p) };
  asked.value = true;
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; min-width: 0; }
.ax-notice > ul > .check { display: grid; grid-template-columns: 76px minmax(0, 1fr) auto; gap: 4px 12px; min-height: 48px; }
.mark { font: 14px/1.4 var(--ax-machine); }
.mark--no { color: rgb(var(--v-theme-error)); font-weight: 600; }
.waits { font-size: inherit; }
.parts { border: 1px solid var(--ax-line); }
.part { display: grid; grid-template-columns: 140px minmax(0, 1fr) auto; gap: 4px 12px; align-items: center; min-height: 64px; padding: 10px 16px; }
.part + .part { border-top: 1px solid var(--ax-line); }
.again { text-align: right; }
@media (max-width: 600px) {
  /* The parts of a person stand below each other. */
  .problems :deep(thead) { display: none; }
  .problems :deep(tr) { display: block; padding: 8px 0; }
  .problems :deep(tr + tr) { border-top: 1px solid var(--ax-line); }
  .problems :deep(tr > td) { display: block; height: auto !important; border: 0 !important; padding-top: 2px !important; padding-bottom: 2px !important; }
  .problems :deep(tr > .d-none) { display: none; }
  .again { text-align: left; }
  .part { grid-template-columns: minmax(0, 1fr) auto; }
  .part > :first-child { grid-column: 1 / -1; }
  .ax-notice > ul > .check { grid-template-columns: minmax(0, 1fr) auto; }
  .check > .mark { grid-column: 1 / -1; }
}
</style>
