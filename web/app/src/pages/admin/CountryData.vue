<template>
  <div class="page">
    <div class="page-header">
      <h1 class="ax-h1">Country data</h1>
    </div>
    <p class="ax-meta mb-6" style="max-width: 72ch">SIPHON looks up here which country an address belongs to, for engagements that are only for some countries. No address is sent to anybody.</p>
    <template v-if="data">
      <v-alert v-if="data.problem" type="error" variant="tonal" density="compact" class="mb-6">{{ data.problem }} Until then nobody gets in by their country.</v-alert>
      <v-card class="pa-5" max-width="640">
        <dl class="ax-facts mb-4">
          <template v-if="data.type && data.built">
            <dt>Data</dt>
            <dd>{{ data.type }}</dd>
            <dt>Made on</dt>
            <dd>{{ day(data.built.slice(0, 10)) }}</dd>
            <dt>Countries</dt>
            <dd>{{ data.codes.length }}</dd>
          </template>
          <dt>Source</dt>
          <dd>{{ data.uploaded ? `Uploaded on ${moment(data.uploaded)}` : 'Comes with SIPHON' }}</dd>
        </dl>
        <data-credit :type="data.type" class="mb-4" />
        <v-alert v-if="errors.file" type="error" variant="tonal" density="compact" class="mb-4">{{ errors.file[0] }}</v-alert>
        <div class="actions">
          <file-button label="File with country data" button-text="Upload newer data" :loading="busy" @file="upload" />
          <confirm-dialog v-if="data.uploaded" title="Use the built-in data?" text="The uploaded file is removed." button-text="Use the built-in data" color="primary" :action="reset">
            <template #activator="{ props: p }"><v-btn v-bind="p" variant="text">Use the built-in data</v-btn></template>
          </confirm-dialog>
        </div>
        <p class="ax-meta mt-4">
          A new file comes out every month: <a href="https://db-ip.com/db/download/ip-to-country-lite" target="_blank" rel="noopener noreferrer">IP to Country Lite</a> of DB-IP, in the format MMDB. GeoLite2 Country of MaxMind works, too.
        </p>
      </v-card>
    </template>
    <v-progress-linear v-else indeterminate />
  </div>
</template>

<script setup lang="ts">
import { onMounted, ref } from 'vue';
import { api, apiFile } from '@/api/client';
import type { CountryData } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { loadCountries } from '@/util/countries';
import { day, moment } from '@/util/format';
import ConfirmDialog from '@/components/ConfirmDialog.vue';
import DataCredit from '@/components/DataCredit.vue';
import FileButton from '@/components/FileButton.vue';

const URL = '/api/v1/utils/countries';
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('file');
const data = ref<CountryData | null>(null);
onMounted(async () => {
  try {
    data.value = await loadCountries();
  } catch (e) {
    toast.error(e);
  }
});

async function upload(file: File) {
  data.value = (await submit(() => apiFile<CountryData>('PUT', URL, file))) ?? data.value;
}
async function reset() {
  data.value = (await submit(() => api<CountryData>('DELETE', URL))) ?? data.value;
}
</script>

<style scoped>
.actions { display: flex; flex-wrap: wrap; gap: 8px; }
</style>
