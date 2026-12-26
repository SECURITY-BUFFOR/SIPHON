<template>
  <section class="mb-8" aria-labelledby="addresses">
    <div class="page-header mb-3">
      <h2 id="addresses" class="ax-h3">Web addresses</h2>
      <v-spacer />
      <v-btn v-if="canChange" variant="outlined" prepend-icon="mdi-plus" @click="edit(null)">Add address</v-btn>
    </div>
    <v-table class="ax-table addresses">
      <thead><tr><th>Address</th><th>Certificate</th><th v-if="canChange"><span class="sr-only">Actions</span></th></tr></thead>
      <tbody>
        <tr v-for="a in addresses" :key="a.id">
          <td class="wrap py-2">
            <div>{{ a.url }}</div>
            <div class="ax-meta">
              <span>{{ a.agent.name }}</span>
              <span v-if="a.agent.removed" class="ax-problem ml-2">removed, choose another agent</span>
              <span v-else-if="!a.agent.online" class="ml-2">offline</span>
            </div>
            <div v-if="a.test_scenario" class="ax-meta">Test link: {{ a.test_scenario.name }}</div>
            <div v-if="strangers(a)" class="ax-meta">Without a link: {{ strangers(a) }}</div>
            <div v-if="a.wrong_links?.count" class="ax-meta">Wrong links: {{ a.wrong_links.count }} since {{ moment(a.wrong_links.since) }}</div>
            <div v-if="a.wrong_links?.probed" class="ax-meta">Somebody was trying out links, last on {{ moment(a.wrong_links.probed) }}</div>
            <div v-if="a.problem && a.agent.online" class="ax-problem">{{ a.problem }}</div>
          </td>
          <td class="wrap py-2">
            <div :class="{ muted: a.certificate.status !== 'ready' }">{{ certificate(a) }}</div>
            <div v-if="a.certificate.problem" class="ax-problem">{{ a.certificate.problem }}</div>
          </td>
          <td v-if="canChange" class="py-2">
            <div class="buttons">
              <v-btn variant="outlined" size="small" :disabled="!!silent" @click="show(a)">Test page</v-btn>
              <v-btn icon="mdi-pencil-outline" variant="text" size="small" aria-label="Change" @click="edit(a)" />
              <confirm-dialog title="Remove web address?" button-text="Remove" :action="() => remove(a)">
                <template #activator="{ props: p }"><v-btn v-bind="p" icon="mdi-delete-outline" variant="text" size="small" aria-label="Remove" /></template>
                <out-of-reach v-if="!a.agent.online && !a.agent.removed" :agent="a.agent.name" :url="a.url" />
                <p v-else>Nothing is served at {{ a.url }} any more.</p>
              </confirm-dialog>
            </div>
          </td>
        </tr>
        <tr v-if="!addresses.length"><td :colspan="canChange ? 3 : 2" class="muted py-2">No web address yet. It says where an agent serves the pages.</td></tr>
      </tbody>
    </v-table>
    <p v-if="canChange && addresses.length && silent" class="ax-meta mt-2">{{ silent }}</p>
    <web-address-form v-model="editing" :engagement="engagement" :address="edited" @saved="emit('changed')" />
    <test-page v-model="testing" :engagement="engagement" :address="tested" />
  </section>
</template>

<script setup lang="ts">
import { computed, ref } from 'vue';
import { api } from '@/api/client';
import type { Engagement, EngagementStateName, WebAddress } from '@/api/types';
import { useReauth } from '@/composables/reauth';
import { day, moment } from '@/util/format';
import ConfirmDialog from '@/components/ConfirmDialog.vue';
import OutOfReach from '@/components/OutOfReach.vue';
import TestPage from '@/components/TestPage.vue';
import WebAddressForm from '@/components/WebAddressForm.vue';

const props = defineProps<{ engagement: Engagement; addresses: WebAddress[]; canChange: boolean }>();
const emit = defineEmits<{ changed: [] }>();
const guarded = useReauth();
const editing = ref(false);
const edited = ref<WebAddress | null>(null);
const testing = ref(false);
const testedId = ref('');
const tested = computed(() => props.addresses.find((a) => a.id === testedId.value) ?? null);
/** Why test pages do not answer now, as `engagements::State::is_served` decides on the server. */
const SILENT: Partial<Record<EngagementStateName, string>> = {
  incomplete: 'Test pages answer as soon as nothing is missing.',
  ended: 'Test pages do not answer any more: the last day is over.',
  stopped: 'Test pages do not answer while the engagement is stopped.',
};
const silent = computed(() => SILENT[props.engagement.state]);

function certificate({ certificate: c, agent }: WebAddress): string {
  if (c.kind === 'none') return 'None, plain HTTP';
  const from = c.kind === 'own' ? 'Uploaded' : 'From SIPHON';
  if (c.status === 'ready') return c.not_after ? `${from}, until ${day(c.not_after)}` : from;
  if (c.kind === 'own') return 'Missing: upload one under Change';
  if (c.status === 'failed') return 'Not issued';
  return agent.online ? 'Waiting for the agent…' : 'Comes when the agent is online';
}
/** What they get, unless it is the usual page. */
function strangers({ neutral: { kind, scenario, url, status, own } }: WebAddress): string | null {
  if (kind === 'answer') return `a custom answer with status ${status}`;
  return scenario?.name ?? url ?? (own ? 'your own page' : null);
}
function edit(a: WebAddress | null) {
  edited.value = a;
  editing.value = true;
}
function show(a: WebAddress) {
  testedId.value = a.id;
  testing.value = true;
}
async function remove(a: WebAddress) {
  await guarded(() => api('DELETE', `/api/v1/engagements/${props.engagement.id}/addresses/${a.id}`));
  emit('changed');
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
.buttons { display: flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: 4px; }
/* On a phone the parts of an address stand below each other. */
@media (max-width: 600px) {
  .addresses :deep(thead) { display: none; }
  .addresses :deep(tr) { display: block; padding: 8px 0; }
  .addresses :deep(tr + tr) { border-top: 1px solid var(--ax-line); }
  .addresses :deep(tr > td) { display: block; height: auto !important; border: 0 !important; padding-top: 2px !important; padding-bottom: 2px !important; }
  .buttons { justify-content: flex-start; }
}
</style>
