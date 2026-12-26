<template>
  <section class="mt-10" aria-labelledby="mailbox">
    <h2 id="mailbox" class="ax-h3 mb-1">Mailbox for reported emails</h2>
    <p class="ax-meta mb-4 text">Where the client collects suspicious emails. SIPHON looks for its own ones in there and changes nothing.</p>
    <v-progress-linear v-if="mailbox === undefined" indeterminate />
    <template v-else-if="!mailbox">
      <v-btn v-if="canChange" variant="outlined" prepend-icon="mdi-inbox-arrow-down-outline" @click="editing = true">Set up the mailbox</v-btn>
      <p v-else>None is set up. Only an operator of this company can do that.</p>
    </template>
    <template v-else>
      <div v-if="mailbox.problem" class="ax-notice ax-notice--stop" role="alert">
        <h2>It cannot be read</h2>
        <div class="pa-4">
          <p class="mb-1 wrap">{{ mailbox.problem.text }}</p>
          <p class="ax-meta mb-0">Since {{ moment(mailbox.problem.since) }} no reports from there are counted.</p>
        </div>
      </div>
      <dl class="ax-facts">
        <dt>Mailbox</dt>
        <dd class="wrap">{{ mailbox.address }}<div class="muted">{{ mailbox.kind === 'microsoft' ? 'Microsoft 365' : `${mailbox.host}:${mailbox.port}, ${ENCRYPTIONS[mailbox.encryption]}` }}, folder {{ mailbox.folder }}</div></dd>
        <dt>Read</dt>
        <dd>{{ mailbox.read_at ? relative(mailbox.read_at) : 'Not yet' }}<div class="muted">{{ mailbox.reads ? 'Every 2 minutes while an engagement with a started campaign is running.' : 'Not at the moment: no engagement with a started campaign is running.' }}</div></dd>
        <dt>Found</dt>
        <dd>{{ mailbox.found ? `${count(mailbox.found, 'report')} so far` : 'No reports yet' }}</dd>
        <template v-if="mailbox.left_out">
          <dt>Left out</dt>
          <dd>{{ count(mailbox.left_out, 'email') }}<div class="muted">The mail server did not hand {{ mailbox.left_out === 1 ? 'it' : 'them' }} over. Look into the mailbox, and enter by hand what was a report.</div></dd>
        </template>
      </dl>
      <div v-if="canChange" class="d-flex flex-wrap ga-2 mt-4">
        <v-btn variant="outlined" :loading="busy" @click="check">Check now</v-btn>
        <v-btn variant="outlined" @click="editing = true">Change</v-btn>
        <confirm-dialog title="Remove the mailbox?" text="SIPHON forgets the mailbox and its sign-in. The reports that were found stay." button-text="Remove" :action="remove">
          <template #activator="{ props: p }"><v-btn v-bind="p" variant="text" color="error">Remove</v-btn></template>
        </confirm-dialog>
      </div>
      <div v-if="said" role="status" class="said" :class="said.ok ? 'said--ok' : 'said--bad'">
        <v-icon size="small" :icon="said.ok ? 'mdi-check' : 'mdi-alert-circle-outline'" />
        <span class="wrap">{{ said.ok ? `${said.message} ${recognised(said)}` : said.message }}</span>
      </div>
    </template>
    <mailbox-form v-if="canChange" v-model="editing" :url="url" :mailbox="mailbox ?? null" @saved="saved" />
  </section>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { api } from '@/api/client';
import type { Company, Mailbox, MailboxCheck } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { count, moment, relative } from '@/util/format';
import { ENCRYPTIONS } from '@/util/mailServer';
import ConfirmDialog from '@/components/ConfirmDialog.vue';
import MailboxForm from '@/components/MailboxForm.vue';

const props = defineProps<{ company: Company }>();
const toast = useToastStore();
const { busy, submit } = useSubmit();
/** `null` when there is none, and nothing until that is known. */
const mailbox = ref<Mailbox | null>();
const editing = ref(false);
const said = ref<MailboxCheck | null>(null);
const url = `/api/v1/companies/${props.company.id}/mailbox`;
const canChange = computed(() => props.company.roles.includes('operator'));

async function load() {
  try {
    mailbox.value = await api<Mailbox | null>('GET', url);
  } catch (e) {
    toast.error(e);
  }
}
onMounted(load);
function saved(now: Mailbox) {
  mailbox.value = now;
  said.value = null;
}
/** What of SIPHON's was in the last emails. */
function recognised(c: MailboxCheck) {
  const all = [c.tests ? count(c.tests, 'test email') : '', c.found ? (c.found === 1 ? 'the email of 1 person' : `the emails of ${c.found.toLocaleString('en')} people`) : ''].filter(Boolean);
  return all.length ? `Recognised: ${all.join(' and ')}.` : 'None of them is from SIPHON.';
}
async function check() {
  said.value = null;
  const now = await submit(() => api<MailboxCheck>('POST', `${url}/check`, {}));
  if (!now) return;
  // A warning ends when it can be read again.
  if (now.ok) await load();
  said.value = now;
}
async function remove() {
  await api('DELETE', url);
  mailbox.value = null;
  said.value = null;
}
</script>

<style scoped>
.text { max-width: 72ch; }
.wrap { overflow-wrap: anywhere; }
.said { display: flex; gap: 6px; align-items: flex-start; margin-top: 12px; font-size: 0.875rem; }
.said--ok { color: rgb(var(--v-theme-success)); }
.said--bad { color: rgb(var(--v-theme-error)); }
</style>
