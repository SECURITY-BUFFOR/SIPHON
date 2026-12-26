<template>
  <v-card class="pa-4 mb-6">
    <h2 class="ax-h3 mb-3">Set up the agent</h2>
    <ol v-if="!agent.enrolled_at" class="steps">
      <li>
        <template v-if="setup">
          <p>Run this on the agent's machine. It installs the agent and connects it to SIPHON.</p>
          <command-line :command="setup.command" data-testid="setup-command" />
          <p class="ax-meta mt-1">
            Works once, until {{ clock(setup.expires) }}.
            <template v-if="setup.certificate === 'pinned'">It accepts only the certificate that SIPHON has now.</template>
          </p>
          <v-alert v-if="setup.certificate === 'unknown'" type="warning" variant="tonal" density="compact" class="mt-2">
            SIPHON does not reach itself at this address, so the agent may not either. Check <code>PUBLIC_URL</code> in <code>app.env</code>.
          </v-alert>
        </template>
        <template v-else>
          <p>{{ expired ? 'The command is not valid any more.' : 'The command for its machine is shown only once.' }}</p>
          <v-btn color="primary" :loading="busy" @click="renew">New command</v-btn>
        </template>
      </li>
      <li>
        <p>Start the agent there. It runs until somebody ends it.</p>
        <command-line command="sudo siphon-agent run" />
      </li>
    </ol>
    <template v-else>
      <p class="mb-2">The agent is installed. Start it on its machine. It runs until somebody ends it.</p>
      <command-line command="sudo siphon-agent run" />
    </template>
    <p class="waiting mt-4" role="status"><v-progress-circular indeterminate size="16" width="2" /> Waiting for the agent…</p>
  </v-card>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue';
import { api } from '@/api/client';
import type { Agent, AgentSetup } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { setups } from '@/stores/setups';
import { clock } from '@/util/format';
import CommandLine from '@/components/CommandLine.vue';

const props = defineProps<{ agent: Agent }>();
const { busy, submit } = useSubmit();
const now = ref(Date.now());
const timer = window.setInterval(() => (now.value = Date.now()), 5000);
onBeforeUnmount(() => window.clearInterval(timer));
const known = computed(() => setups.get(props.agent.id));
const expired = computed(() => !!known.value && new Date(known.value.expires).getTime() <= now.value);
const setup = computed(() => (expired.value ? undefined : known.value));

async function renew() {
  const made = await submit(() => api<AgentSetup>('POST', `/api/v1/agents/${props.agent.id}/code`, {}));
  if (made) setups.set(props.agent.id, made);
}
</script>

<style scoped>
.steps { margin: 0; padding-left: 20px; display: grid; gap: 16px; }
.steps > li { min-width: 0; }
p { margin: 0 0 6px; }
.waiting { display: flex; align-items: center; gap: 8px; margin-bottom: 0; }
</style>
