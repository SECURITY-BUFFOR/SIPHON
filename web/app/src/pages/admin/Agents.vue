<template>
  <div class="page">
    <div class="page-header">
      <h1 class="ax-h1">Agents</h1>
      <v-spacer />
      <v-btn color="primary" prepend-icon="mdi-plus" @click="creating = true">New agent</v-btn>
    </div>
    <p class="ax-meta mb-6" style="max-width: 72ch">An agent serves the pages of campaigns. It runs on a machine of its own and connects to SIPHON by itself.</p>
    <v-table v-if="agents?.length" class="ax-table">
      <thead><tr><th>Name</th><th>State</th><th class="d-none d-md-table-cell">Version</th><th class="d-none d-md-table-cell">For</th></tr></thead>
      <tbody>
        <tr v-for="a in agents" :key="a.id" class="list-row" @click="open(a)">
          <td class="wrap py-2">
            <router-link :to="{ name: 'agent', params: { agentId: a.id } }" @click.stop>{{ a.name }}</router-link>
            <div v-for="p in problemsOf(a)" :key="p.text" class="ax-problem">{{ p.text }} <code v-if="p.command">{{ p.command }}</code></div>
          </td>
          <td class="wrap py-2">{{ stateOf(a) }}</td>
          <td class="d-none d-md-table-cell">{{ a.version || '—' }}{{ a.outdated ? ', older than the server' : '' }}</td>
          <td class="muted wrap d-none d-md-table-cell">{{ a.limited ? a.companies.map((c) => c.name).join(', ') || 'No company' : 'All companies' }}</td>
        </tr>
      </tbody>
    </v-table>
    <div v-else-if="agents" class="ax-empty">
      <div>No agents yet.</div>
      <div>Add one for a machine that people at your clients can reach. For a first try, this machine will do.</div>
    </div>
    <v-progress-linear v-else indeterminate />
    <agent-form v-model="creating" @saved="open" />
  </div>
</template>

<script setup lang="ts">
import { ref } from 'vue';
import { useRouter } from 'vue-router';
import { api } from '@/api/client';
import type { Agent } from '@/api/types';
import { useRepeat } from '@/composables/repeat';
import { useToastStore } from '@/stores/toast';
import { problemsOf, stateOf } from '@/util/agent';
import AgentForm from '@/components/AgentForm.vue';

const router = useRouter();
const toast = useToastStore();
const agents = ref<Agent[] | null>(null);
const creating = ref(false);
const open = (a: Agent) => router.push({ name: 'agent', params: { agentId: a.id } });

async function load() {
  agents.value = await api<Agent[]>('GET', '/api/v1/agents');
}
load().catch((e) => toast.error(e));
useRepeat(load, () => 5000);
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
</style>
