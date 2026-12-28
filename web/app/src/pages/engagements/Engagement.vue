<template>
  <template v-if="e">
    <company-tabs :company-id="e.company.id" active="company-engagements" />
    <div class="page">
      <div class="page-header">
        <h1 class="ax-h1 wrap">{{ e.name }}</h1>
        <engagement-state :state="e.state" :missing="e.missing" :unconfirmed="e.unconfirmed_agents" />
        <v-spacer />
        <v-btn v-if="!e.stopped_at" variant="outlined" color="error" prepend-icon="mdi-stop" @click="stopping = true">Stop everything</v-btn>
        <v-btn v-else-if="canChange" color="primary" prepend-icon="mdi-play" @click="stopping = true">Resume</v-btn>
      </div>

      <section v-if="e.unconfirmed_agents.length" class="ax-notice ax-notice--stop" aria-labelledby="unconfirmed">
        <h2 id="unconfirmed">{{ e.unconfirmed_agents.length === 1 ? 'An agent' : 'Some agents' }} did not confirm the stop yet</h2>
        <ul>
          <li v-for="a in e.unconfirmed_agents" :key="a.id">
            <b>{{ a.name }}</b>
            <span v-if="a.online" class="muted">is told right now</span>
            <span v-else class="muted">{{ a.last_seen ? `offline since ${dateTime(a.last_seen)}` : 'offline' }}. It may still serve pages until it connects again.</span>
          </li>
          <li>To stop it now, run on its machine: <code>sudo siphon-agent stop</code></li>
        </ul>
      </section>

      <section v-if="e.stopped_at" class="ax-notice ax-notice--stop" aria-labelledby="stopped">
        <h2 id="stopped">{{ e.unconfirmed_agents.length ? 'This engagement was stopped' : 'Nothing is sent or served for this engagement' }}</h2>
        <ul>
          <li>Stopped by {{ e.stopped_by ? e.stopped_by.name || e.stopped_by.username : 'a deleted account' }} on {{ moment(e.stopped_at) }}</li>
          <li v-if="e.stop_reason" class="muted wrap">{{ e.stop_reason }}</li>
        </ul>
      </section>

      <section v-if="e.missing.length" class="ax-notice" aria-labelledby="missing">
        <h2 id="missing">{{ COUNT[e.missing.length] }} missing before a campaign can start</h2>
        <ul>
          <li v-for="m in e.missing" :key="m">
            <button v-if="canChange" type="button" class="link" @click="fill(m)">{{ MISSING[m].title }}</button>
            <b v-else>{{ MISSING[m].title }}</b>
            <span class="muted">{{ MISSING[m].text }}</span>
          </li>
        </ul>
      </section>

      <campaign-list :engagement="e" :campaigns="campaigns" :can-change="canChange" @changed="load" />

      <div class="ax-two-col mb-6">
        <v-card class="pa-4">
          <h2 class="ax-h3 mb-2">Scope</h2>
          <dl class="ax-facts">
            <dt>Domains</dt>
            <dd><span v-if="!e.domains.length" class="muted">Not set</span><span v-for="d in e.domains" :key="d" class="domain">{{ d }}</span></dd>
            <dt>First day</dt>
            <dd :class="{ muted: !e.starts_on }">{{ e.starts_on ? day(e.starts_on) : 'Not set' }}</dd>
            <dt>Last day</dt>
            <dd :class="{ muted: !e.ends_on }">{{ e.ends_on ? `${day(e.ends_on)}, until midnight` : 'Not set' }}</dd>
            <dt>Time zone</dt>
            <dd>{{ e.time_zone }}</dd>
            <dt>Engagement header</dt>
            <dd v-if="e.mark" class="wrap"><code>{{ e.mark.name }}: {{ e.mark.value }}</code><div class="muted">Every email carries it, so that the client can recognise it.</div></dd>
            <dd v-else>None<div class="muted">The client cannot recognise the emails by a header.</div></dd>
          </dl>
          <div class="d-flex flex-wrap mt-4" style="gap: 8px">
            <v-btn v-if="canChange" variant="outlined" @click="scoping = true">Change scope</v-btn>
            <v-btn v-if="canChange" variant="outlined" @click="marking = true">Change header</v-btn>
          </div>
        </v-card>
        <v-card class="pa-4">
          <h2 class="ax-h3 mb-2">People at the client</h2>
          <dl class="ax-facts">
            <dt>Approved by</dt>
            <dd v-if="e.approver.name || e.approver.contact">{{ [e.approver.name, e.approver.role].filter(Boolean).join(', ') }}<div class="muted">{{ e.approver.contact }}</div></dd>
            <dd v-else class="muted">Not set</dd>
            <dt>Emergency</dt>
            <dd v-if="e.emergency_contact.name || e.emergency_contact.contact">{{ e.emergency_contact.name }}<div class="muted">{{ e.emergency_contact.contact }}</div></dd>
            <dd v-else class="muted">Not set</dd>
          </dl>
          <v-btn v-if="canChange" variant="outlined" class="mt-4" @click="naming = true">Change people</v-btn>
        </v-card>
      </div>

      <visitors-card class="mb-8" :engagement="e" :can-change="canChange" @saved="show" />

      <web-addresses :engagement="e" :addresses="addresses" :can-change="canChange" @changed="expect" />

      <div class="page-header mb-3">
        <h2 class="ax-h3">Signed authorizations</h2>
        <v-spacer />
        <file-button v-if="canChange" ref="upload" label="Signed authorization" button-text="Upload file" :loading="busy" @file="addFile" />
      </div>
      <v-table class="ax-table mb-8">
        <thead><tr><th>File</th><th class="d-none d-sm-table-cell">Added by</th><th>Added</th><th v-if="canChange"><span class="sr-only">Actions</span></th></tr></thead>
        <tbody>
          <tr v-for="a in files" :key="a.id">
            <td class="wrap py-2">
              <a :href="`${url}/authorizations/${a.id}/file`" download>{{ a.name }}</a>
              <span class="ax-meta ml-2">{{ bytes(a.size) }}</span>
              <span v-if="a.covers_scope" class="domain ml-2">covers the scope</span>
              <v-btn v-else-if="canChange && replaces(a)" variant="outlined" size="small" class="ml-2" :loading="busy" @click="useForScope(a)">Use for the scope</v-btn>
            </td>
            <td class="d-none d-sm-table-cell">{{ a.uploaded_by ? a.uploaded_by.name || a.uploaded_by.username : '—' }}</td>
            <td>{{ dateTime(a.created) }}</td>
            <td v-if="canChange" class="text-right">
              <confirm-dialog title="Remove this file?" button-text="Remove" :action="() => removeFile(a)">
                <template #activator="{ props: p }"><v-btn v-bind="p" icon="mdi-delete-outline" variant="text" size="small" :aria-label="`Remove ${a.name}`" /></template>
                <p class="wrap">“{{ a.name }}” is deleted. Its name stays in the audit log.</p>
                <p v-if="a.covers_scope" class="mt-3">{{ isLast(a) ? 'It covers the scope. No campaign can start until another file covers it.' : 'It covers the scope. The newest file after it takes its place.' }}</p>
              </confirm-dialog>
            </td>
          </tr>
          <tr v-if="!files.length"><td :colspan="canChange ? 4 : 3" class="muted">No file yet.</td></tr>
        </tbody>
      </v-table>

      <template v-if="auth.can.admin">
        <confirm-dialog title="Delete engagement?" text="The engagement and all its evidence are removed for good. Only backups still hold them." button-text="Delete" :confirm-input="e.name" :action="remove">
          <template #activator="{ props: p }"><v-btn v-bind="p" variant="outlined" color="error" prepend-icon="mdi-delete">Delete engagement</v-btn></template>
        </confirm-dialog>
      </template>

      <stop-dialog v-model="stopping" :engagement-id="e.id" :resume="!!e.stopped_at" :offline="offline" @saved="show" />
      <scope-form v-model="scoping" :engagement="e" :authorizations="files" @saved="show" />
      <client-people-form v-model="naming" :engagement="e" @saved="show" />
      <mark-form v-model="marking" :engagement="e" @saved="show" />
    </div>
  </template>
  <v-progress-linear v-else indeterminate />
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { api, apiFile } from '@/api/client';
import type { Authorization, Campaign, Engagement, MissingPart, WebAddress } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useReauth } from '@/composables/reauth';
import { useRepeat } from '@/composables/repeat';
import { useSubmit } from '@/composables/submit';
import { useBreadcrumbs } from '@/stores/appbar';
import { useAuthStore } from '@/stores/auth';
import { useToastStore } from '@/stores/toast';
import { MISSING } from '@/util/engagement';
import { bytes, dateTime, day, moment } from '@/util/format';
import CampaignList from '@/components/CampaignList.vue';
import ClientPeopleForm from '@/components/ClientPeopleForm.vue';
import CompanyTabs from '@/components/CompanyTabs.vue';
import ConfirmDialog from '@/components/ConfirmDialog.vue';
import EngagementState from '@/components/EngagementState.vue';
import FileButton from '@/components/FileButton.vue';
import MarkForm from '@/components/MarkForm.vue';
import ScopeForm from '@/components/ScopeForm.vue';
import StopDialog from '@/components/StopDialog.vue';
import VisitorsCard from '@/components/VisitorsCard.vue';
import WebAddresses from '@/components/WebAddresses.vue';

const COUNT = ['', 'One thing is', 'Two things are', 'Three things are', 'Four things are', 'Five things are'];
const route = useRoute();
const router = useRouter();
const auth = useAuthStore();
const toast = useToastStore();
const guarded = useReauth();
const loadError = useLoadError();
const { busy, submit } = useSubmit();
const e = ref<Engagement | null>(null);
const files = ref<Authorization[]>([]);
const addresses = ref<WebAddress[]>([]);
const campaigns = ref<Campaign[]>([]);
const upload = ref<{ open: () => void } | null>(null);
const stopping = ref(false);
const scoping = ref(false);
const naming = ref(false);
const marking = ref(false);
const url = computed(() => `/api/v1/engagements/${encodeURIComponent(String(route.params.engagementId))}`);
const canChange = computed(() => !!e.value?.company.roles.includes('operator'));
useBreadcrumbs(() => [
  { title: 'Companies', to: { name: 'companies' } },
  ...(e.value ? [{ title: e.value.company.name, to: { name: 'company-engagements', params: { companyId: e.value.company.id } } }, { title: e.value.name }] : []),
]);

const offline = computed(() => [...new Set(addresses.value.filter((a) => !a.agent.online && !a.agent.removed).map((a) => a.agent.name))]);

let turn = 0;
/**
 * The engagement and its files belong together: a new scope changes which file covers it. An answer
 * from before a change must not bring the old values back.
 */
async function read() {
  const mine = ++turn;
  const [engagement, authorizations, places, all] = await Promise.all([
    api<Engagement>('GET', url.value),
    api<Authorization[]>('GET', `${url.value}/authorizations`),
    api<WebAddress[]>('GET', `${url.value}/addresses`),
    api<Campaign[]>('GET', `${url.value}/campaigns`),
  ]);
  if (mine !== turn) return;
  e.value = engagement;
  files.value = authorizations;
  addresses.value = places;
  campaigns.value = all;
}
const load = () => read().catch(loadError);

/** Until then an agent is likely to answer with a certificate, a problem or its confirmation. */
let quickUntil = 0;
function expect() {
  quickUntil = Date.now() + 30_000;
  void load();
}
const rest = useRepeat(read, () => (e.value?.unconfirmed_agents.length || Date.now() < quickUntil ? 1500 : 15_000));
watch(
  () => route.params.engagementId,
  (id) => {
    if (!id) return; // on the way to another page
    e.value = null;
    void load();
  },
  { immediate: true },
);

function show(now: Engagement) {
  e.value = now;
  expect();
}
function fill(part: MissingPart) {
  if (part === 'authorization') upload.value?.open();
  else if (part === 'domains' || part === 'dates') scoping.value = true;
  else naming.value = true;
}
async function addFile(file: File) {
  if (await submit(() => apiFile<Authorization>('POST', `${url.value}/authorizations`, file))) toast.success('File added');
  await load();
}
/** Whether this file can take the place of the one that covers the scope, or there is none. */
function replaces(file: Authorization) {
  const used = files.value.find((f) => f.covers_scope);
  return !used || file.created > used.created;
}
/** Whether nothing came after this file that could take its place. */
const isLast = (file: Authorization) => !files.value.some((f) => f.created > file.created);
async function removeFile(file: Authorization) {
  const now = await submit(() => api<Engagement>('DELETE', `${url.value}/authorizations/${file.id}`));
  if (now) toast.success('File removed');
  await load();
}
async function useForScope(file: Authorization) {
  const now = await submit(() => api<Engagement>('PUT', `${url.value}/scope`, { authorization: file.id }));
  if (now) show(now);
}
async function remove() {
  const { id: companyId } = e.value!.company;
  const goOn = rest();
  const done = await guarded(() => api('DELETE', url.value, { name: e.value!.name }));
  if (done === undefined) goOn();
  else await router.push({ name: 'company-engagements', params: { companyId } });
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
.link { font-weight: 600; text-decoration: underline; text-underline-offset: 3px; cursor: pointer; }
.domain { display: inline-block; border: 1px solid var(--ax-line); padding: 1px 8px; margin: 0 4px 4px 0; }
</style>
