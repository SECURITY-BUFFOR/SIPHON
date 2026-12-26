<template>
  <div class="page page-narrow">
    <div class="page-header">
      <h1 class="ax-h1">AXIOM</h1>
    </div>
    <p class="ax-meta mb-6" style="max-width: 72ch">With this plugin AXIOM imports the results of campaigns from SIPHON into its projects. Only numbers go there: no names, answers or passwords.</p>
    <template v-if="state">
      <p v-if="state.has_key" class="mb-6" role="status">{{ state.last_call ? `AXIOM called ${relative(state.last_call)}.` : 'AXIOM has not called yet.' }}</p>
      <v-alert v-if="state.problem" type="error" variant="tonal" density="compact" class="mb-6">A request was refused {{ relative(state.problem_at) }}. {{ state.problem }}</v-alert>
      <v-card class="pa-5">
        <h2 class="ax-h3 mb-3">Set up</h2>
        <ol class="steps">
          <li>
            <p>Unpack the plugin on the server of AXIOM, in a folder that <code>PLUGIN_DIRS</code> names there.</p>
            <v-btn color="primary" prepend-icon="mdi-download" :loading="loading" @click="save">Download the plugin</v-btn>
            <p v-if="state.url" class="ax-meta mt-2">
              It asks SIPHON at <code>{{ state.url }}</code>. If the server of AXIOM reaches SIPHON at another address, change it in <code>plugin.toml</code>.
            </p>
          </li>
          <li>
            <p>Switch it on, then restart AXIOM.</p>
            <command-line command="axiom plugin enable siphon" />
          </li>
          <li>
            <p>Let AXIOM print the key of the plugin, and save it here.</p>
            <command-line command="axiom plugin secret siphon" />
            <p v-if="state.read_only" class="mt-3">The key is set as <code>AXIOM_PLUGIN_SECRET</code> in <code>app.env</code> and can only be changed there.</p>
            <v-form v-else class="key mt-3" @submit.prevent="saveKey">
              <v-text-field
                v-model="key"
                label="Key of AXIOM"
                type="password"
                autocomplete="off"
                :hint="state.has_key ? 'There is a key. A new one takes its place.' : undefined"
                persistent-hint
                :error-messages="errors.AXIOM_PLUGIN_SECRET"
              />
              <v-btn type="submit" color="primary" :disabled="!key.trim()" :loading="busy">Save key</v-btn>
            </v-form>
          </li>
          <li>
            <p>Everybody who imports results connects their own account once. The code for it is under <router-link :to="{ name: 'security' }">Security</router-link> in their profile.</p>
          </li>
        </ol>
      </v-card>
    </template>
    <v-progress-linear v-else indeterminate />
  </div>
</template>

<script setup lang="ts">
import { ref } from 'vue';
import { api, apiBlob, download } from '@/api/client';
import type { AxiomSetup } from '@/api/types';
import { useRepeat } from '@/composables/repeat';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { relative } from '@/util/format';
import CommandLine from '@/components/CommandLine.vue';

const URL = '/api/v1/utils/axiom';
const toast = useToastStore();
const state = ref<AxiomSetup | null>(null);
const key = ref('');
const loading = ref(false);
const { busy, errors, submit } = useSubmit('AXIOM_PLUGIN_SECRET');

async function load() {
  state.value = await api<AxiomSetup>('GET', URL);
}
load().catch((e) => toast.error(e));
useRepeat(load, () => 5000);

async function save() {
  loading.value = true;
  try {
    const { blob, filename } = await apiBlob('GET', `${URL}/plugin.zip`);
    download(blob, filename ?? 'siphon-for-axiom.zip');
  } catch (e) {
    toast.error(e);
  } finally {
    loading.value = false;
  }
}
async function saveKey() {
  const saved = await submit(() => api('PATCH', '/api/v1/utils/configuration', { AXIOM_PLUGIN_SECRET: key.value.trim() }));
  if (!saved) return;
  key.value = '';
  toast.success('Key saved');
  await load().catch((e) => toast.error(e));
}
</script>

<style scoped>
.steps { margin: 0; padding-left: 20px; display: grid; gap: 20px; }
.steps > li { min-width: 0; }
.steps p { margin: 0 0 8px; }
.key { display: flex; flex-wrap: wrap; align-items: flex-start; gap: 12px; }
.key > :first-child { flex: 1 1 260px; }
code { overflow-wrap: anywhere; }
</style>
