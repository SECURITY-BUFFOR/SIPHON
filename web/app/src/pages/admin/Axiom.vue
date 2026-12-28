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
            <p>Download the plugin. It has a key in it that lets AXIOM ask SIPHON, so give the file to nobody else.</p>
            <v-btn color="primary" prepend-icon="mdi-download" :loading="loading" @click="save">Download the plugin</v-btn>
            <p v-if="state.url" class="ax-meta mt-2">
              It asks SIPHON at <code>{{ state.url }}</code>. If the server of AXIOM reaches SIPHON at another address, change it in <code>plugin.toml</code>.
            </p>
          </li>
          <li>
            <p>Unpack it on the server of AXIOM, in the folder of AXIOM.</p>
            <command-line command="unzip siphon-for-axiom.zip -d plugins" />
          </li>
          <li>
            <p>Name it in this line of <code>deploy/app.env</code> there. The line holds every plugin that is to run, so keep the others that you use.</p>
            <command-line command="ENABLED_PLUGINS=scanimport,mdexport,siphon" />
          </li>
          <li>
            <p>Start AXIOM again, in its folder <code>deploy</code>.</p>
            <command-line command="docker compose up -d" />
          </li>
          <li>
            <p>Everybody who imports results connects their own account once. The code for it is under <router-link :to="{ name: 'security' }">Security</router-link> in their profile.</p>
          </li>
        </ol>
        <p class="mt-5 mb-0"><a href="https://siphon.securitybuffor.com/docs/axiom/import/" target="_blank" rel="noopener noreferrer">Other installations, and what to do when it does not work</a></p>
      </v-card>
      <v-card class="pa-5 mt-6">
        <h2 class="ax-h3 mb-3">Report design</h2>
        <p class="mb-3">The numbers of campaigns, the flow graph of their scenarios and places for screenshots only appear in a design that has fields for them, like this one. In AXIOM open <strong>Designs</strong>, choose <strong>Import</strong> and take the file. Then choose the design for the project.</p>
        <v-btn variant="outlined" prepend-icon="mdi-download" :loading="loadingDesign" @click="saveDesign">Download the design</v-btn>
        <p class="mt-3 mb-0"><a href="https://axiom.securitybuffor.com/designs/" target="_blank" rel="noopener noreferrer">See an example of the report</a></p>
      </v-card>
      <v-card v-if="state.has_key" class="pa-5 mt-6">
        <h2 class="ax-h3 mb-3">Key</h2>
        <p v-if="state.read_only" class="mb-0">The key is set as <code>AXIOM_PLUGIN_SECRET</code> in <code>app.env</code> and can only be changed there. Then download the plugin again.</p>
        <template v-else>
          <p class="mb-3">If somebody else got the file, remove the key. The next download has a new one.</p>
          <confirm-dialog title="Remove the key?" text="AXIOM cannot ask SIPHON any more until you download the plugin again and unpack it there. What was imported stays." button-text="Remove" :action="removeKey">
            <template #activator="{ props: p }"><v-btn v-bind="p" variant="outlined">Remove key</v-btn></template>
          </confirm-dialog>
        </template>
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
import { useToastStore } from '@/stores/toast';
import { relative } from '@/util/format';
import CommandLine from '@/components/CommandLine.vue';
import ConfirmDialog from '@/components/ConfirmDialog.vue';

const URL = '/api/v1/utils/axiom';
const toast = useToastStore();
const state = ref<AxiomSetup | null>(null);
const loading = ref(false);
const loadingDesign = ref(false);

async function load() {
  state.value = await api<AxiomSetup>('GET', URL);
}
load().catch((e) => toast.error(e));
useRepeat(load, () => 5000);

async function save() {
  loading.value = true;
  try {
    const { blob, filename } = await apiBlob('POST', `${URL}/plugin.zip`, {});
    download(blob, filename ?? 'siphon-for-axiom.zip');
  } catch (e) {
    toast.error(e);
  } finally {
    loading.value = false;
  }
  // The first download makes the key.
  await load().catch((e) => toast.error(e));
}
async function saveDesign() {
  loadingDesign.value = true;
  try {
    const { blob, filename } = await apiBlob('GET', `${URL}/design.tar.gz`);
    download(blob, filename ?? 'security-buffor-social-engineering-report.tar.gz');
  } catch (e) {
    toast.error(e);
  } finally {
    loadingDesign.value = false;
  }
}
async function removeKey() {
  try {
    await api('PATCH', '/api/v1/utils/configuration', { AXIOM_PLUGIN_SECRET: null });
    toast.success('Key removed');
  } catch (e) {
    toast.error(e);
  }
  await load().catch((e) => toast.error(e));
}
</script>

<style scoped>
.steps { margin: 0; padding-left: 20px; display: grid; gap: 20px; }
.steps > li { min-width: 0; }
.steps p { margin: 0 0 8px; }
code { overflow-wrap: anywhere; }
</style>
