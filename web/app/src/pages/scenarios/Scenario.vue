<template>
  <template v-if="s">
    <company-tabs v-if="s.company" :company-id="s.company.id" :active="tabOfScenario(s)" />
    <div class="page">
      <div class="page-header">
        <h1 class="ax-h1 wrap">{{ nameOfScenario(s) }}</h1>
        <v-spacer />
        <v-btn v-if="s.stages.length" variant="outlined" :to="{ ...page(s.stages[0].id), query: { view: 'preview' } }">Preview</v-btn>
        <v-btn v-if="s.library && auth.operatorOf.length" :variant="canChange ? 'outlined' : 'flat'" :color="canChange ? undefined : 'primary'" @click="using = true">Use</v-btn>
        <template v-if="canChange">
          <action-menu label="Add page" :actions="ADD">
            <template #default="{ props: p }"><v-btn v-bind="p" color="primary" prepend-icon="mdi-plus">Add page</v-btn></template>
          </action-menu>
        </template>
        <action-menu v-if="!s.campaign && (canChange || s.library)" label="More about this scenario" :actions="whole" />
      </div>
      <p v-if="s.campaign" class="muted mb-4">{{ OF_CAMPAIGN[s.campaign.state] }}</p>
      <template v-else>
        <p v-if="s.description" class="muted wrap mb-4">{{ s.description }}</p>
        <tag-list :tags="s.tags" class="mb-4" />
      </template>

      <section v-if="changed.length" class="ax-notice" aria-labelledby="changed">
        <h2 id="changed">What SIPHON changed in this file</h2>
        <ul>
          <li class="muted">For example scripts that were taken out. The reports say what it was.</li>
          <li v-for="c in changed" :key="c.title"><router-link :to="c.to" class="link wrap">{{ c.title }}</router-link></li>
        </ul>
      </section>

      <section v-if="s.missing.length" class="ax-notice" aria-labelledby="missing">
        <h2 id="missing">{{ s.missing.length === 1 ? 'One thing is' : `${s.missing.length} things are` }} missing {{ s.campaign ? (s.campaign.state === 'draft' ? 'before it can start' : 'on the pages that people get') : 'before a campaign can use it' }}</h2>
        <ul>
          <li v-for="(m, i) in s.missing" :key="i">
            <button v-if="canChange && m.about === 'service'" type="button" class="link" @click="edit(m.stage)">{{ nameOf(m.stage) }}</button>
            <router-link v-else-if="m.stage" :to="page(m.stage)" class="link">{{ nameOf(m.stage) }}</router-link>
            <router-link v-else-if="m.about === 'email'" :to="{ name: 'email', params: { scenarioId: s.id } }" class="link">Email</router-link>
            <span class="muted">{{ m.text }}</span>
          </li>
        </ul>
      </section>

      <section class="email" aria-label="Email">
        <v-icon icon="mdi-email-outline" size="20" class="sign" />
        <div class="wrap">
          <router-link v-if="s.email" :to="{ name: 'email', params: { scenarioId: s.id } }" class="link">{{ s.email.subject || 'Email without a subject' }}</router-link>
          <span v-else class="muted">There is no email yet. A campaign begins with one.</span>
        </div>
        <template v-if="canChange">
          <action-menu v-if="s.email" label="More about the email" :actions="ofEmail">
            <template #default="{ props: a }"><v-btn v-bind="a" icon="mdi-dots-horizontal" variant="text" size="small" aria-label="More about the email" /></template>
          </action-menu>
          <span v-else class="d-flex flex-wrap ga-2">
            <v-btn variant="outlined" size="small" prepend-icon="mdi-upload" @click="receiving = true">Import an email</v-btn>
            <v-btn variant="outlined" size="small" :disabled="busy" @click="write">Write an email</v-btn>
          </span>
        </template>
      </section>

      <v-btn-toggle v-if="s.stages.length" :model-value="view" mandatory density="compact" variant="outlined" divided role="group" aria-label="Show pages as" class="mb-4" @update:model-value="show">
        <v-btn value="list" size="small">List</v-btn>
        <v-btn value="ways" size="small">Ways</v-btn>
      </v-btn-toggle>
      <scenario-ways v-if="s.stages.length && view === 'ways'" :scenario="s" :about="asksFor" />
      <ol v-else-if="s.stages.length" class="steps" aria-label="Pages">
        <li v-for="(p, i) in s.stages" :key="p.id">
          <span class="number" aria-hidden="true">{{ i + 1 }}</span>
          <div class="wrap">
            <router-link :to="page(p.id)" class="link" data-testid="page-name">{{ p.name }}</router-link> <span class="muted">/{{ p.slug }}</span>
            <div v-if="!p.reached" class="ax-problem">Nobody gets here: no page and no rule leads to it.</div>
            <div v-for="line in about(i)" :key="line" class="muted">{{ line }}</div>
          </div>
          <action-menu v-if="canChange" :label="`More about ${p.name}`" :actions="actions(p, i)">
            <template #default="{ props: a }"><v-btn v-bind="a" :ref="(b) => keep(p.id, b)" icon="mdi-dots-horizontal" variant="text" size="small" :aria-label="`More about ${p.name}`" /></template>
          </action-menu>
        </li>
      </ol>

      <p v-if="s.stages.length" class="end">
        <span v-if="s.redirect_url">After the last page people go to <b class="wrap">{{ s.redirect_url }}</b></span>
        <span v-else>At the end people stay on the last page.</span>
        <v-btn v-if="canChange" variant="outlined" size="small" @click="lead">{{ s.redirect_url ? 'Change' : 'Send people to an address instead' }}</v-btn>
      </p>

      <import-form v-model="importing" :scenario-id="s.id" :stage="current" @imported="imported" />
      <import-form v-model="receiving" :scenario-id="s.id" :stage="null" email :replaces="s.email" @email="router.push(emailReport())" />
      <stage-form v-model="editing" :scenario="s" :stage="current" @saved="load" />
      <form-dialog v-model="deleting" :title="current ? 'Delete page?' : 'Delete scenario?'" button-text="Delete" color="error" :busy="busy" @submit="remove">
        <p v-if="current">“{{ current.name }}” and its files are removed.</p>
        <p v-else>“{{ s.name }}” and all its pages are removed. {{ s.library ? 'Copies that companies and campaigns have stay.' : 'Test links that show it lead to the test page again.' }}</p>
      </form-dialog>
      <about-form v-model="naming" :url="url" :scenario="s" @saved="(now) => (s = now)" />
      <use-scenario v-if="s.library" v-model="using" :entry="s" />
      <save-to-library v-if="s.company" v-model="leaving" :scenario-id="s.id" :client="s.company.name" :as-file="asFile" />
      <form-dialog v-model="leading" title="After the last page" :busy="busy" @submit="save({ redirect_url: address })">
        <v-text-field v-model="address" label="Address" placeholder="https://intranet.example.com" hint="Where people go when they send the last form. Leave it empty to keep them on the last page." persistent-hint autofocus :error-messages="errors.redirect_url" />
      </form-dialog>
    </div>
  </template>
  <v-progress-linear v-else indeterminate />
</template>

<script setup lang="ts">
import { computed, nextTick, ref, watch, type ComponentPublicInstance } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { api, apiBlob, download } from '@/api/client';
import type { CampaignStateName, Email, Scenario, Service, Stage, StageShort } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useSubmit } from '@/composables/submit';
import { useBreadcrumbs } from '@/stores/appbar';
import { useAuthStore } from '@/stores/auth';
import { canChangeScenario, nameOfScenario, pathToScenario, tabOfScenario } from '@/util/campaign';
import { isPassword, summary } from '@/util/scenario';
import { oneOf } from '@/util/services';
import AboutForm from '@/components/AboutForm.vue';
import ActionMenu, { type Action } from '@/components/ActionMenu.vue';
import CompanyTabs from '@/components/CompanyTabs.vue';
import FormDialog from '@/components/FormDialog.vue';
import ImportForm from '@/components/ImportForm.vue';
import SaveToLibrary from '@/components/SaveToLibrary.vue';
import ScenarioWays from '@/components/ScenarioWays.vue';
import StageForm from '@/components/StageForm.vue';
import TagList from '@/components/TagList.vue';
import UseScenario from '@/components/UseScenario.vue';

const CORRECT = 'People get what you save here right away. What they saw before is kept with its dates.';
const OF_CAMPAIGN: Record<CampaignStateName, string> = {
  draft: 'The own copy of this campaign. Changes here do not touch the library.',
  waiting: CORRECT,
  running: CORRECT,
  paused: CORRECT,
  ended: 'This campaign has ended, so its pages and its email stay as they were.',
};
const route = useRoute();
const router = useRouter();
const loadError = useLoadError();
const auth = useAuthStore();
const { busy, errors, submit } = useSubmit('redirect_url');
const s = ref<Scenario | null>(null);
const services = ref<Service[]>([]);
/** The page that a dialog is about; `null` for a new page or the scenario itself. */
const current = ref<StageShort | null>(null);
const [importing, receiving, editing, deleting, naming, leading, using, leaving, asFile] = Array.from({ length: 9 }, () => ref(false));
const address = ref('');
const canChange = computed(() => canChangeScenario(s.value));
const url = computed(() => `/api/v1/scenarios/${encodeURIComponent(String(route.params.scenarioId))}`);
useBreadcrumbs(() =>
  s.value ? [...(s.value.company ? [{ title: 'Companies', to: { name: 'companies' } }] : []), ...pathToScenario(s.value), { title: nameOfScenario(s.value) }] : null,
);

async function load() {
  try {
    const now = await api<Scenario>('GET', url.value);
    services.value = now.company ? await api<Service[]>('GET', `/api/v1/companies/${now.company.id}/services`) : [];
    s.value = now;
  } catch (e) {
    loadError(e);
  }
}
watch(
  () => route.params.scenarioId,
  (id) => {
    if (!id) return; // on the way to another page
    s.value = null;
    void load();
  },
  { immediate: true },
);

const page = (stageId: string) => ({ name: 'page', params: { scenarioId: s.value?.id, stageId } });
const nameOf = (stage: string | null) => s.value?.stages.find((p) => p.id === stage)?.name ?? '';
const view = computed(() => (route.query.view === 'ways' ? 'ways' : 'list'));
const show = (now: string) => router.replace({ query: { ...route.query, view: now === 'ways' ? now : undefined } });
function asksFor(page: StageShort): string {
  const service = services.value.find((x) => x.id === page.service);
  if (service) return `Asks for ${service.name}`;
  return page.service_kind && page.fields.some((f) => isPassword(f.handling)) ? `Asks for the password of ${oneOf(page.service_kind)}` : '';
}
function about(number: number): string[] {
  if (!s.value) return [];
  return [asksFor(s.value.stages[number]), ...summary(s.value, number)].filter(Boolean);
}
function ask(dialog: typeof editing, stage: StageShort | null = null) {
  current.value = stage;
  dialog.value = true;
}
const edit = (stage: string | null) => ask(editing, s.value?.stages.find((p) => p.id === stage) ?? null);
const ADD: Action[] = [
  { title: 'Import a page', icon: 'mdi-upload', run: () => ask(importing) },
  { title: 'Empty page', icon: 'mdi-file-outline', run: () => ask(editing) },
];
const emailReport = () => ({ name: 'email-import', params: { scenarioId: s.value?.id } });
const pageReport = (stageId: string) => ({ name: 'page-import', params: { scenarioId: s.value?.id, stageId } });
const REPORT = { title: 'Import report', icon: 'mdi-text-box-check-outline' };
const ofEmail = computed<Action[]>(() => [
  { title: 'Import another one', icon: 'mdi-upload', run: () => (receiving.value = true) },
  ...(s.value?.email?.imported ? [{ ...REPORT, run: () => router.push(emailReport()) }] : []),
]);
/** The parts with a report, right after the whole scenario was read from a file. */
const changed = computed(() => {
  if (route.query.imported === undefined || !s.value) return [];
  const pages = s.value.stages.filter((p) => p.imported).map((p) => ({ title: p.name, to: pageReport(p.id) }));
  return [...(s.value.email?.imported ? [{ title: 'Email', to: emailReport() }] : []), ...pages];
});
async function write() {
  const made = await submit(() => api<Email>('PUT', `${url.value}/email`, {}));
  // Somebody else may have written one.
  if (made) await router.push({ name: 'email', params: { scenarioId: made.scenario } });
  else await load();
}
function leave(file: boolean) {
  asFile.value = file;
  leaving.value = true;
}
/** An entry of the library names nobody, so there is nothing to look at first. */
const saveEntry = () =>
  submit(async () => {
    const { blob, filename } = await apiBlob('GET', `${url.value}/export`);
    download(blob, filename ?? 'scenario.zip');
  });
const whole = computed<Action[]>(() => [
  ...(canChange.value ? [{ title: 'Edit details', icon: 'mdi-pencil-outline', run: () => (naming.value = true) }] : []),
  ...(s.value?.company && auth.can.changeLibrary ? [{ title: 'Save to the library', icon: 'mdi-bookshelf', run: () => leave(false) }] : []),
  { title: 'Save as a file', icon: 'mdi-download', run: () => (s.value?.library ? saveEntry() : leave(true)) },
  ...(canChange.value ? [{ title: 'Delete', icon: 'mdi-delete-outline', run: () => ask(deleting) }] : []),
]);
const actions = (p: StageShort, i: number): Action[] => [
  { title: 'Edit details', icon: 'mdi-pencil-outline', run: () => ask(editing, p) },
  { title: 'Move up', icon: 'mdi-arrow-up', disabled: i === 0, run: () => move(p, i, -1) },
  { title: 'Move down', icon: 'mdi-arrow-down', disabled: i === (s.value?.stages.length ?? 0) - 1, run: () => move(p, i, 1) },
  { title: 'Import it again', icon: 'mdi-upload', run: () => ask(importing, p) },
  ...(p.imported ? [{ ...REPORT, run: () => router.push(pageReport(p.id)) }] : []),
  { title: 'Delete', icon: 'mdi-delete-outline', run: () => ask(deleting, p) },
];
function lead() {
  address.value = s.value?.redirect_url ?? '';
  errors.value = {};
  leading.value = true;
}

const buttons = new Map<string, HTMLElement>();
function keep(id: string, button: Element | ComponentPublicInstance | null) {
  if (button && '$el' in button) buttons.set(id, button.$el as HTMLElement);
  else buttons.delete(id);
}
async function move(p: StageShort, from: number, by: -1 | 1) {
  const order = (s.value?.stages ?? []).map((x) => x.id);
  order.splice(from + by, 0, ...order.splice(from, 1));
  const now = await submit(() => api<Scenario>('PUT', `${url.value}/order`, { stages: order }));
  // Somebody else may have added or removed a page.
  if (now) s.value = now;
  else await load();
  await nextTick();
  buttons.get(p.id)?.focus();
}
async function save(change: { redirect_url: string }) {
  const now = await submit(() => api<Scenario>('PATCH', url.value, change));
  if (!now) return;
  s.value = now;
  leading.value = false;
}
async function remove() {
  const [stage, scenario] = [current.value, s.value];
  if (!scenario) return;
  const gone = await submit(async () => {
    await api('DELETE', stage ? `${url.value}/stages/${stage.id}` : url.value);
    return true;
  });
  deleting.value = false;
  if (!gone || stage) await load();
  else await router.push(scenario.company ? { name: 'company-scenarios', params: { companyId: scenario.company.id } } : { name: 'library' });
}
const imported = (stage: Stage) => router.push({ name: 'page-import', params: { scenarioId: stage.scenario, stageId: stage.id } });
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; min-width: 0; }
.email { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 12px; min-height: 57px; margin-bottom: 16px; padding: 10px 16px; border: 1px solid var(--ax-line); }
.email .sign { width: 24px; }
.email .wrap { flex: 1 1 220px; }
.steps { list-style: none; margin: 0; padding: 0; border: 1px solid var(--ax-line); }
.steps li { display: grid; grid-template-columns: 24px minmax(0, 1fr) auto; gap: 4px 12px; padding: 12px 16px; align-items: center; }
.steps li + li { border-top: 1px solid var(--ax-line); }
.number { font: 16px/24px var(--ax-machine); }
.end { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 16px; margin: 16px 0 0; }
</style>
