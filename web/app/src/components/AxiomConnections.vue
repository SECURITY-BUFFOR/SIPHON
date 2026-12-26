<template>
  <v-card v-if="shown" class="pa-4 mt-4">
    <div class="d-flex align-center flex-wrap mb-2" style="row-gap: 8px">
      <div class="text-subtitle-1">AXIOM</div>
      <v-spacer />
      <v-btn v-if="state!.available" size="small" variant="outlined" prepend-icon="mdi-link-variant" @click="connect">Connect with AXIOM</v-btn>
    </div>
    <v-table v-if="state!.connections.length" density="compact">
      <thead><tr><th>User in AXIOM</th><th class="d-none d-sm-table-cell">Since</th><th>Last used</th><th></th></tr></thead>
      <tbody>
        <tr v-for="c in state!.connections" :key="c.id">
          <td class="name">{{ c.username }}</td>
          <td class="muted d-none d-sm-table-cell">{{ day(c.since.slice(0, 10)) }}</td>
          <td class="muted">{{ relative(c.last_used) }}</td>
          <td class="text-right">
            <confirm-dialog title="End this connection?" :text="`${c.username} no longer sees anything of SIPHON in AXIOM. Findings that are there stay.`" button-text="End it" :action="() => end(c.id)">
              <template #activator="{ props: p }"><v-btn v-bind="p" size="small" variant="text" icon="mdi-delete" :aria-label="`End the connection of ${c.username}`" /></template>
            </confirm-dialog>
          </td>
        </tr>
      </tbody>
    </v-table>
    <div v-else class="muted text-body-2">Not connected. With a connection you import results into a project in AXIOM.</div>

    <v-dialog :model-value="!!code" max-width="440" @update:model-value="code = null">
      <v-card>
        <v-card-title>Connect with AXIOM</v-card-title>
        <v-card-text>
          <p class="mb-3">In AXIOM, open a project and then SIPHON, and type in this code. It is valid for {{ code?.minutes }} minutes and works once.</p>
          <p class="code mono" data-testid="axiom-code">{{ code?.code }}</p>
          <p class="ax-meta mt-3">Give it to nobody: whoever types it in sees the results that you see.</p>
        </v-card-text>
        <v-card-actions><v-spacer /><v-btn color="primary" @click="code = null">Close</v-btn></v-card-actions>
      </v-card>
    </v-dialog>
  </v-card>
</template>

<script setup lang="ts">
import { computed, ref } from 'vue';
import { api } from '@/api/client';
import type { AxiomConnections } from '@/api/types';
import { useReauth } from '@/composables/reauth';
import { useRepeat } from '@/composables/repeat';
import { useToastStore } from '@/stores/toast';
import { day, relative } from '@/util/format';
import ConfirmDialog from '@/components/ConfirmDialog.vue';

const URL = '/api/v1/users/self/axiom';
const toast = useToastStore();
const guarded = useReauth();
const state = ref<AxiomConnections | null>(null);
const code = ref<{ code: string; minutes: number } | null>(null);
/** Without the key of an AXIOM there is nothing to say, unless somebody is still connected. */
const shown = computed(() => !!state.value && (state.value.available || state.value.connections.length > 0));

async function load() {
  const before = state.value?.connections.map((c) => c.id + c.since) ?? [];
  state.value = await api<AxiomConnections>('GET', URL);
  // Somebody has typed the code in.
  if (code.value && state.value.connections.some((c) => !before.includes(c.id + c.since))) {
    code.value = null;
    toast.success('Connected with AXIOM');
  }
}
load().catch((e) => toast.error(e));
useRepeat(load, () => (code.value ? 2000 : 30_000));

async function connect() {
  code.value = (await guarded(() => api<{ code: string; minutes: number }>('POST', `${URL}/code`, {}))) ?? null;
}
async function end(id: string) {
  try {
    await api('DELETE', `${URL}/${id}`);
    await load();
  } catch (e) {
    toast.error(e);
  }
}
</script>

<style scoped>
.name { overflow-wrap: anywhere; }
.code { font-size: 24px; text-align: center; user-select: all; }
</style>
