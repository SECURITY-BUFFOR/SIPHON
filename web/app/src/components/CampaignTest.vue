<template>
  <v-dialog v-model="open" max-width="520">
    <v-card>
      <v-card-title>Send me a test</v-card-title>
      <v-card-text>
        <p class="mb-3">You get the email as everybody else will. Its link opens the pages, and nothing typed there is kept.</p>
        <div class="d-flex flex-wrap ga-3">
          <v-btn color="primary" prepend-icon="mdi-email-outline" :loading="busy" @click="send">Send me the email</v-btn>
          <v-btn v-if="test" variant="outlined" prepend-icon="mdi-open-in-new" :href="test.link" target="_blank" rel="noopener noreferrer">Open the pages</v-btn>
        </div>
        <p v-if="result" role="status" class="mt-3" :class="{ 'ax-problem': !result.ok }">{{ result.text }}</p>
        <h3 class="ax-h3 mt-5 mb-2">What happened with the link</h3>
        <TestEvents :events="test?.events ?? []" />
      </v-card-text>
      <v-card-actions><v-spacer /><v-btn variant="text" @click="open = false">Close</v-btn></v-card-actions>
    </v-card>
  </v-dialog>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue';
import { api, ApiError } from '@/api/client';
import type { Campaign, TestEvent } from '@/api/types';
import { useRepeat } from '@/composables/repeat';
import { useToastStore } from '@/stores/toast';
import TestEvents from '@/components/TestEvents.vue';

const props = defineProps<{ campaign: Campaign }>();
const open = defineModel<boolean>({ required: true });
const toast = useToastStore();
const test = ref<{ link: string; events: TestEvent[] } | null>(null);
const busy = ref(false);
/** What became of the last test email. */
const result = ref<{ ok: boolean; text: string } | null>(null);
const url = () => `/api/v1/campaigns/${props.campaign.id}`;

async function load() {
  if (open.value) test.value = await api<NonNullable<typeof test.value>>('GET', `${url()}/test`);
}
async function send() {
  busy.value = true;
  result.value = null;
  try {
    const { to } = await api<{ to: string }>('POST', `${url()}/test_email`, {});
    result.value = { ok: true, text: `Sent to ${to}. Its link opens the pages.` };
  } catch (e) {
    result.value = { ok: false, text: e instanceof ApiError ? e.messages.join(' ') : 'SIPHON did not answer.' };
  } finally {
    busy.value = false;
  }
}
watch(open, (now) => {
  if (!now) return;
  [test.value, result.value] = [null, null];
  load().catch((e) => toast.error(e));
});
useRepeat(load, () => (open.value ? 1500 : 60_000));
</script>

<style scoped>
p { margin: 0; }
</style>
