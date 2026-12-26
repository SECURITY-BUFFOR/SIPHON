<template>
  <div v-if="c && v" class="editor">
    <div class="bar">
      <h1 class="ax-h3 name">Version {{ v.number }}</h1>
      <span class="muted">{{ moment(v.since) }} to {{ moment(v.until) }}</span>
      <v-btn-toggle v-model="shown" mandatory density="compact" variant="outlined" divided role="group" aria-label="Part" class="names">
        <v-btn v-if="v.email" :value="EMAIL" size="small">Email</v-btn>
        <v-btn v-for="p in v.stages" :key="p.id" :value="p.id" size="small">{{ p.name }}</v-btn>
      </v-btn-toggle>
    </div>
    <email-preview v-if="shown === EMAIL" :url="`${url}/email`" />
    <div v-else class="canvas version">
      <p class="muted">As Anna Kowalska saw it. The name, the logo and the colour of the company are those of today.</p>
      <page-frame v-if="html" :key="shown" :html="html" />
      <v-progress-linear v-else-if="busy" indeterminate />
    </div>
  </div>
  <v-progress-linear v-else indeterminate />
</template>

<script setup lang="ts">
// What people got to see before somebody corrected it.
import { onMounted, ref, shallowRef, watch } from 'vue';
import { useRoute } from 'vue-router';
import { api } from '@/api/client';
import type { Campaign, CampaignVersion } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useSubmit } from '@/composables/submit';
import { useBreadcrumbs } from '@/stores/appbar';
import { pathToCampaign } from '@/util/campaign';
import { moment } from '@/util/format';
import EmailPreview from '@/components/EmailPreview.vue';
import PageFrame from '@/components/PageFrame.vue';

const EMAIL = 'email';
const route = useRoute();
const loadError = useLoadError();
const { busy, submit } = useSubmit();
const campaign = `/api/v1/campaigns/${encodeURIComponent(String(route.params.campaignId))}`;
const url = `${campaign}/versions/${encodeURIComponent(String(route.params.number))}`;
const c = ref<Campaign | null>(null);
const v = shallowRef<(CampaignVersion & { email: object | null; stages: { id: string; name: string }[] }) | null>(null);
/** The email or the id of a page. */
const shown = ref('');
const html = ref('');
useBreadcrumbs(() => (c.value && v.value ? [...pathToCampaign(c.value.company, c.value.engagement), { title: c.value.name, to: { name: 'campaign', params: { campaignId: c.value.id } } }, { title: `Version ${v.value.number}` }] : null));

onMounted(async () => {
  try {
    [c.value, v.value] = await Promise.all([api<Campaign>('GET', campaign), api<NonNullable<typeof v.value>>('GET', url)]);
    shown.value = v.value?.email ? EMAIL : (v.value?.stages[0]?.id ?? '');
  } catch (e) {
    loadError(e);
  }
});
watch(shown, async (now) => {
  html.value = '';
  if (!now || now === EMAIL) return;
  const page = await submit(() => api<{ html: string }>('GET', `${url}/stages/${now}/preview`));
  if (page && shown.value === now) html.value = page.html;
});
</script>

<style lang="scss" src="@/editor/editor.scss"></style>
<style scoped>
.names { flex-wrap: wrap; height: auto; }
.version { flex: 1; }
@media (max-width: 860px) { .version { flex: none; } }
</style>
