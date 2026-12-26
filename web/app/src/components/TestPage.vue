<template>
  <v-dialog v-model="open" max-width="520">
    <v-card v-if="address">
      <v-card-title>Test page</v-card-title>
      <v-card-text>
        <p class="mb-3">Open the page, send its form, and see here what arrives. Nothing typed there is kept.</p>
        <p v-if="address.test_scenario" class="mb-3">The link opens the pages of “{{ address.test_scenario.name }}”.</p>
        <p v-if="!address.agent.online" class="mb-3">The agent is offline. What it collects arrives when it connects again.</p>
        <v-btn v-if="test" color="primary" prepend-icon="mdi-open-in-new" :href="test.link" target="_blank" rel="noopener noreferrer">Open test page</v-btn>
        <p v-if="address.certificate.kind === 'local'" class="ax-meta mt-3">Your browser warns about the certificate as long as it does not trust SIPHON's authority.</p>
        <h3 class="ax-h3 mt-5 mb-2">What arrived</h3>
        <TestEvents :events="test?.events ?? []" />
        <h3 class="ax-h3 mt-5 mb-2">Email</h3>
        <p v-if="!address.test_scenario" class="muted">To send yourself its email, choose a scenario for the test page first.</p>
        <p v-else-if="senders && !senders.length" class="muted">Emails go out through a mail server. <router-link :to="{ name: 'company-senders', params: { companyId: engagement.company.id } }" class="link">Add a sender</router-link></p>
        <form v-else-if="senders" class="email" @submit.prevent="send">
          <v-select v-model="sender" label="Sender" :items="senders" item-title="name" item-value="id" density="compact" hide-details />
          <v-btn type="submit" variant="outlined" :loading="busy">Send me a test</v-btn>
        </form>
        <p v-if="result" role="status" class="mt-3" :class="{ 'ax-problem': !result.ok }">{{ result.text }}</p>
      </v-card-text>
      <v-card-actions><v-spacer /><v-btn variant="text" @click="open = false">Close</v-btn></v-card-actions>
    </v-card>
  </v-dialog>
</template>

<script setup lang="ts">
import { ref, shallowRef, watch } from 'vue';
import { api, ApiError } from '@/api/client';
import type { Engagement, Sender, TestEvent, WebAddress } from '@/api/types';
import { useRepeat } from '@/composables/repeat';
import { useToastStore } from '@/stores/toast';
import TestEvents from '@/components/TestEvents.vue';

const props = defineProps<{ engagement: Engagement; address: WebAddress | null }>();
const open = defineModel<boolean>({ required: true });
const toast = useToastStore();
const test = ref<{ link: string; events: TestEvent[] } | null>(null);
const senders = shallowRef<Sender[] | null>(null);
const sender = ref('');
const busy = ref(false);
/** What became of the last test email. */
const result = ref<{ ok: boolean; text: string } | null>(null);

const place = (address: WebAddress) => `/api/v1/engagements/${props.engagement.id}/addresses/${address.id}`;
async function load() {
  const address = props.address;
  if (!open.value || !address) return;
  const now = await api<NonNullable<typeof test.value>>('GET', `${place(address)}/test`);
  if (address === props.address || address.id === props.address?.id) test.value = now;
}
async function loadSenders() {
  senders.value = await api<Sender[]>('GET', `/api/v1/companies/${props.engagement.company.id}/senders`);
  if (!senders.value.some((s) => s.id === sender.value)) sender.value = senders.value[0]?.id ?? '';
}
async function send() {
  const address = props.address;
  if (!address) return;
  busy.value = true;
  result.value = null;
  try {
    const { to } = await api<{ to: string }>('POST', `${place(address)}/test_email`, { sender: sender.value });
    result.value = { ok: true, text: `Sent to ${to}. Its link opens the test pages.` };
  } catch (e) {
    result.value = { ok: false, text: e instanceof ApiError ? e.messages.join(' ') : 'SIPHON did not answer.' };
  } finally {
    busy.value = false;
  }
}
watch(sender, () => (result.value = null));
watch(open, (now) => {
  if (!now) return;
  [test.value, result.value] = [null, null];
  Promise.all([load(), loadSenders()]).catch((e) => toast.error(e));
});
useRepeat(load, () => (open.value ? 1500 : 60_000));
</script>

<style scoped>
p { margin: 0; }
.email { display: flex; flex-wrap: wrap; align-items: center; gap: 12px; }
.email > :first-child { flex: 1 1 200px; }
</style>
