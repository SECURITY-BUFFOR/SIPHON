<template>
  <div v-if="a" class="page">
    <div class="page-header">
      <h1 class="ax-h1 wrap">{{ a.name }}</h1>
      <agent-state :agent="a" />
      <v-spacer />
      <v-btn variant="outlined" @click="changing = true">Change</v-btn>
    </div>

    <agent-command v-if="!a.last_seen" :agent="a" />

    <section v-if="problems.length" class="ax-notice" aria-labelledby="problems">
      <h2 id="problems">This needs attention</h2>
      <ul>
        <li v-for="p in problems" :key="p.text">{{ p.text }} <code v-if="p.command">{{ p.command }}</code></li>
      </ul>
    </section>
    <section v-if="a.outdated" class="ax-notice" aria-labelledby="outdated">
      <h2 id="outdated">Its version is older than the server</h2>
      <div class="pa-4">
        <p v-if="a.serves_nothing" class="mb-2">It serves nothing until it is updated.</p>
        <p class="mb-2">Run this on its machine, then end the agent and start it again. It keeps everything.</p>
        <command-line v-if="update" :command="update" />
      </div>
    </section>

    <section v-else-if="offline" class="ax-notice" aria-labelledby="offline">
      <h2 id="offline">It is offline</h2>
      <div class="pa-4 tries">
        <p>Nothing starts it by itself. If it does not run any more, start it on its machine:</p>
        <command-line command="sudo siphon-agent run" />
        <p>If it runs, it can say what is wrong:</p>
        <command-line command="sudo siphon-agent status" />
        <template v-if="update">
          <p>If SIPHON got a new certificate, run this there, then end the agent and start it again. It keeps everything.</p>
          <command-line :command="update" />
        </template>
      </div>
    </section>

    <div class="ax-two-col mb-6">
      <v-card class="pa-4">
        <h2 class="ax-h3 mb-2">Machine</h2>
        <dl class="ax-facts">
          <dt>Address</dt>
          <dd :class="{ muted: !address }">{{ address || 'Not known yet' }}</dd>
          <dt>Last contact</dt>
          <dd :class="{ muted: !a.last_seen }">{{ a.online ? 'Now' : a.last_seen ? dateTime(a.last_seen) : 'Never' }}</dd>
          <dt>Version</dt>
          <dd :class="{ muted: !a.version }">{{ a.version || 'Not known yet' }}</dd>
          <dt>Ports</dt>
          <dd :class="{ muted: !a.ports.length }">{{ a.ports.map((p) => (p.problem ? `${p.port} (not working)` : p.port)).join(', ') || 'None in use' }}</dd>
          <dt>Undelivered</dt>
          <dd :class="{ muted: !a.held }">{{ a.held ? `${a.held} ${a.held === 1 ? 'result' : 'results'}` : 'No results' }}{{ a.held && !a.online ? ' at the last contact' : '' }}</dd>
        </dl>
      </v-card>
      <v-card class="pa-4">
        <h2 class="ax-h3 mb-2">Use</h2>
        <dl class="ax-facts">
          <dt>Companies</dt>
          <dd v-if="!a.limited">All</dd>
          <dd v-else-if="!a.companies.length" class="muted">None: its companies were deleted</dd>
          <dd v-else><div v-for="c in a.companies" :key="c.id">{{ c.name }}</div></dd>
          <dt>Added</dt>
          <dd>{{ dateTime(a.created) }}</dd>
        </dl>
      </v-card>
    </div>

    <confirm-dialog title="Remove agent?" button-text="Remove" :confirm-input="a.name" :action="remove">
      <template #activator="{ props: p }"><v-btn v-bind="p" variant="outlined" color="error" prepend-icon="mdi-delete">Remove agent</v-btn></template>
      <p v-if="!a.enrolled_at">Its setup command stops working.</p>
      <p v-else-if="a.online">It stops serving, gives SIPHON the results it still holds, and does not connect again. Web addresses on it stop working.</p>
      <template v-else>
        <p>It is offline, so SIPHON cannot tell it to stop. It may still serve pages and hold results that SIPHON does not have. If it connects again, it stops and delivers them.</p>
        <p class="mt-3 mb-1">To stop it now, run on its machine:</p>
        <command-line command="sudo siphon-agent stop" />
      </template>
      <template v-if="a.enrolled_at">
        <p class="mt-3 mb-1">To take it off its machine afterwards, end it there with Ctrl+C and run:</p>
        <command-line command="sudo siphon-agent uninstall" />
        <p class="mt-1">This removes its program, its data and its user. It refuses while results wait that SIPHON does not have.</p>
        <p v-if="a.outdated" class="mt-1">This version may not know the command: update it first.</p>
      </template>
    </confirm-dialog>

    <agent-form v-model="changing" :agent="a" @saved="show" />
  </div>
  <v-progress-linear v-else indeterminate />
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { api } from '@/api/client';
import type { Agent } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useReauth } from '@/composables/reauth';
import { useRepeat } from '@/composables/repeat';
import { useBreadcrumbs } from '@/stores/appbar';
import { useToastStore } from '@/stores/toast';
import { problemsOf } from '@/util/agent';
import { dateTime } from '@/util/format';
import AgentCommand from '@/components/AgentCommand.vue';
import AgentForm from '@/components/AgentForm.vue';
import AgentState from '@/components/AgentState.vue';
import CommandLine from '@/components/CommandLine.vue';
import ConfirmDialog from '@/components/ConfirmDialog.vue';

const route = useRoute();
const router = useRouter();
const toast = useToastStore();
const guarded = useReauth();
const loadError = useLoadError();
const a = ref<Agent | null>(null);
const update = ref('');
const changing = ref(false);
const url = computed(() => `/api/v1/agents/${encodeURIComponent(String(route.params.agentId))}`);
const problems = computed(() => (a.value ? problemsOf(a.value) : []));
const address = computed(() => a.value?.public_address || a.value?.seen_address);
useBreadcrumbs(() => [{ title: 'Agents', to: { name: 'agents' } }, ...(a.value ? [{ title: a.value.name }] : [])]);

const offline = computed(() => !!a.value?.last_seen && !a.value.online);

let turn = 0;
/** An answer from before a change must not bring the old values back. */
async function load() {
  const mine = ++turn;
  const now = await api<Agent>('GET', url.value);
  if (mine === turn) a.value = now;
}
function show(now: Agent) {
  turn++;
  a.value = now;
}
watch(
  () => route.params.agentId,
  (id) => {
    if (!id) return; // on the way to another page
    a.value = null;
    load().catch(loadError);
  },
  { immediate: true },
);
const rest = useRepeat(load, () => (a.value?.online ? 5000 : 2000));

watch(
  () => a.value?.outdated || offline.value,
  async (needed) => {
    if (!needed || update.value) return;
    try {
      update.value = (await api<{ command: string }>('GET', '/api/v1/agents/update-command')).command;
    } catch (e) {
      toast.error(e);
    }
  },
);

async function remove() {
  const goOn = rest();
  const done = await guarded(() => api('DELETE', url.value, { name: a.value!.name }));
  if (done === undefined) goOn();
  else await router.push({ name: 'agents' });
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
p { margin: 0; }
.tries { display: grid; gap: 8px; }
.tries > * { min-width: 0; }
</style>
