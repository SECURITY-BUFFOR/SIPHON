<template>
  <form-dialog v-model="open" :title="target ? 'Web address' : 'New web address'" :busy="busy" :wide="wide" @submit="save">
    <v-alert v-if="agents && !agents.length" type="info" variant="tonal" density="compact">
      There is no agent for this company yet. An administrator adds one under Agents.
    </v-alert>
    <v-select v-model="form.agent" label="Agent" :items="choices" item-title="title" item-value="value" :error-messages="errors.agent" />
    <v-text-field v-model="form.host" label="Host name" placeholder="portal.example.com" :hint="hostHint" persistent-hint :error-messages="errors.host" />
    <v-text-field v-model="form.port" label="Port" type="number" min="1" max="65535" :error-messages="errors.port" />
    <v-switch v-model="form.https" label="HTTPS" density="compact" :error-messages="errors.https" @update:model-value="usualPort" />
    <template v-if="form.https">
      <p v-if="issued" class="ax-meta">
        <span>This address still has a certificate from SIPHON. Browsers warn about it until they trust SIPHON's authority. To replace it, choose the files of another one.</span>{{ ' ' }}
        <a href="/api/public/utils/local-ca.pem" download="siphon-authority.pem">Download the authority's certificate</a>
      </p>
      <template v-else>
        <p class="ax-meta">From Let's Encrypt, ADCS or any other authority, as PEM files. Intermediate certificates go under your own in the same file. SIPHON checks that it fits, and says so if browsers will not trust it.</p>
        <p v-if="kept" class="ax-meta">Leave both empty to keep the certificate that is there.</p>
      </template>
      <v-file-input v-model="chain" label="Certificate file" :clearable="false" prepend-icon="" prepend-inner-icon="mdi-certificate-outline" :error-messages="errors.chain ?? errors.certificate" />
      <v-file-input v-model="key" label="Key file" :clearable="false" prepend-icon="" prepend-inner-icon="mdi-key-outline" hint="Not needed if the certificate file holds the key, too." persistent-hint :error-messages="errors.key" />
    </template>
    <v-select v-model="form.test_scenario" label="The test link shows" :items="shows" hint="For trying it out. Nothing typed there is kept." persistent-hint :error-messages="errors.test_scenario" />
    <for-strangers v-model="strangers" :scenarios="harmless" :errors="errors" :own="own" />
    <out-of-reach v-if="left" :agent="left.agent.name" :url="left.url" />
  </form-dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { api, ApiError } from '@/api/client';
import type { AgentShort, Engagement, ScenarioShort, WebAddress } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { fillIn, strangersAt, toSend, type Written } from '@/util/strangers';
import ForStrangers from '@/components/ForStrangers.vue';
import FormDialog from '@/components/FormDialog.vue';
import OutOfReach from '@/components/OutOfReach.vue';

type Chosen = File | File[] | null;
const props = defineProps<{ engagement: Engagement; address: WebAddress | null }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [] }>();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('agent', 'host', 'port', 'https', 'certificate', 'chain', 'key', 'test_scenario', 'neutral', 'neutral_scenario', 'neutral_url', 'neutral_status', 'neutral_headers', 'neutral_content');
const agents = ref<AgentShort[] | null>(null);
const scenarios = ref<ScenarioShort[]>([]);
const form = ref({ agent: null as string | null, host: '', port: '443', https: true, test_scenario: null as string | null });
const strangers = ref(strangersAt(null));
const chain = ref<Chosen>(null);
const key = ref<Chosen>(null);
/** The address to change; also one that was just made, when only its certificate was refused. */
const target = ref<WebAddress | null>(null);

const choices = computed(() => (agents.value ?? []).map((a) => ({ value: a.id, title: a.online ? a.name : `${a.name} (offline)` })));
const shows = computed(() => [{ value: null, title: 'The test page' }, ...scenarios.value.filter((s) => s.pages.length).map((s) => ({ value: s.id, title: s.name }))]);
/** Scenarios whose first page asks for nothing, and the one that is chosen already. */
const harmless = computed(() => scenarios.value.filter((s) => s.fields_first === 0 || s.id === props.address?.neutral.scenario?.id).map((s) => ({ value: s.id, title: s.name })));
const chosen = computed(() => agents.value?.find((a) => a.id === form.value.agent));
const hostHint = computed(() => (chosen.value?.address ? `This name has to lead to ${chosen.value.address} in DNS.` : 'This name has to lead to the agent in DNS.'));
/** The certificate that is there fits as long as the name stays; an uploaded one was given to one agent. */
const kept = computed(() => {
  const now = target.value;
  if (!now || now.host !== form.value.host.trim().toLowerCase()) return false;
  return now.certificate.kind === 'local' || (now.certificate.kind === 'own' && now.certificate.status === 'ready' && now.agent.id === form.value.agent);
});
const issued = computed(() => kept.value && target.value?.certificate.kind === 'local');
const url = computed(() => `/api/v1/engagements/${props.engagement.id}/addresses`);
/** Where the page is that an operator wrote for everybody without a link. */
const own = computed(() => (target.value?.neutral.kind === 'not_found' && target.value.neutral.own ? `${url.value}/${target.value.id}/neutral` : null));
/** Code needs room. */
const wide = computed(() => strangers.value.kind === 'answer' || (strangers.value.kind === 'not_found' && strangers.value.page !== null));
/** The address as it was, if the change takes it away from an agent that does not hear of it now. */
const left = computed(() => {
  const [now, { agent, host, port, https }] = [target.value, form.value];
  if (!now || now.agent.online || now.agent.removed) return null;
  const same = now.agent.id === agent && now.host === host.trim().toLowerCase() && String(now.port) === String(port) && now.https === https;
  return same ? null : now;
});

watch(open, async (now) => {
  if (!now) return;
  const a = props.address;
  target.value = a;
  form.value = { agent: a?.agent.id ?? null, host: a?.host ?? '', port: String(a?.port ?? 443), https: a?.https ?? true, test_scenario: a?.test_scenario?.id ?? null };
  strangers.value = strangersAt(a);
  chain.value = null;
  key.value = null;
  errors.value = {};
  try {
    const company = `/api/v1/companies/${props.engagement.company.id}`;
    [agents.value, scenarios.value] = await Promise.all([api<AgentShort[]>('GET', `${company}/agents`), api<ScenarioShort[]>('GET', `${company}/scenarios`)]);
    if (!form.value.agent && agents.value.length === 1) form.value.agent = agents.value[0].id;
    if (a?.neutral.kind === 'answer') fillIn(strangers.value, await api<Written>('GET', `${url.value}/${a.id}/neutral`));
  } catch (e) {
    toast.error(e);
  }
});
// The usual port goes with the switch; one that somebody chose stays.
function usualPort() {
  const { https, port } = form.value;
  if (port === (https ? '80' : '443')) form.value.port = https ? '443' : '80';
}

async function save() {
  const { agent, host, port, https, test_scenario } = form.value;
  const [chainFile, keyFile] = [[chain.value].flat()[0], [key.value].flat()[0]];
  const now = await submit(async () => {
    if (https && !chainFile && (keyFile || !kept.value)) throw new ApiError(400, { chain: ['Choose the file with the certificate.'] });
    const body = { agent, host, port: port === '' ? null : Number(port), https, test_scenario, ...toSend(strangers.value) };
    const there = target.value;
    target.value = there ? await api<WebAddress>('PATCH', `${url.value}/${there.id}`, body) : await api<WebAddress>('POST', url.value, body);
    if (!https || !chainFile) return target.value;
    const files = new FormData();
    files.append('chain', chainFile);
    if (keyFile) files.append('key', keyFile);
    return api<WebAddress>('PUT', `${url.value}/${target.value.id}/certificate`, files);
  });
  if (now) open.value = false;
  // Also after a refused certificate: the address itself may be new.
  if (target.value) emit('saved');
}
</script>
