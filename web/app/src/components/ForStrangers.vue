<template>
  <v-select v-model="form.kind" label="Everybody without a link sees" :items="KINDS" hint="Also people who may not open the pages, and everybody outside the dates." persistent-hint :error-messages="errors.neutral" />
  <v-select v-if="form.kind === 'page'" v-model="form.scenario" label="Scenario" :items="scenarios" no-data-text="No scenario starts with a page without fields." hint="They see its first page, which must have no fields." persistent-hint :error-messages="errors.neutral_scenario" />
  <v-text-field v-else-if="form.kind === 'redirect'" v-model="form.url" label="Website" placeholder="https://www.example.com" :error-messages="errors.neutral_url" />
  <div v-else-if="form.kind === 'not_found' && form.page === null" class="line">
    <p v-if="own" class="ax-meta">This is a page of your own.</p>
    <v-btn variant="outlined" size="small" prepend-icon="mdi-code-tags" :loading="loading" @click="load">Change the page</v-btn>
  </div>
  <v-progress-linear v-else-if="!form.loaded" indeterminate aria-label="Loading" />
  <template v-else>
    <template v-if="form.kind === 'answer'">
      <v-text-field v-model="form.status" label="Status" inputmode="numeric" class="status" hint="Such as 404, 403 or 503." persistent-hint :error-messages="errors.neutral_status" />
      <header-rows v-model="form.headers" :errors="errors.neutral_headers" :usual="HEADERS">Only these are sent, besides what the connection itself needs.</header-rows>
    </template>
    <div class="line">
      <v-btn-toggle v-if="isPage" v-model="view" mandatory density="compact" variant="outlined" divided role="group" aria-label="View">
        <v-btn value="code" size="small">Code</v-btn>
        <v-btn value="preview" size="small">Preview</v-btn>
      </v-btn-toggle>
      <v-spacer />
      <v-btn v-if="form.kind === 'not_found'" variant="text" size="small" :disabled="text === USUAL_PAGE" @click="text = USUAL_PAGE">Back to the usual page</v-btn>
    </div>
    <div class="text">
      <page-frame v-if="isPage && view === 'preview'" still :html="text" title="What everybody without a link sees" />
      <code-editor v-else :key="`${form.kind} ${language}`" v-model="text" :language="language" :label="form.kind === 'answer' ? 'Content' : 'HTML and CSS'" />
    </div>
    <p v-if="errors.neutral_content?.length" class="ax-problem" role="alert">{{ errors.neutral_content[0] }}</p>
    <p class="ax-meta">{{ form.kind === 'answer' ? 'It is sent as it is, up to 256 KB. No fields: nobody without a link should type anything here.' : 'The styles stand in <style>. Pictures have to be in the page as data: addresses, and it can have no fields.' }}</p>
  </template>
</template>

<script setup lang="ts">
import { computed, ref } from 'vue';
import { api } from '@/api/client';
import type { NeutralKind } from '@/api/types';
import { useToastStore } from '@/stores/toast';
import type { Language } from '@/util/files';
import { fillIn, USUAL_PAGE, type Strangers, type Written } from '@/util/strangers';
import CodeEditor from '@/components/CodeEditor.vue';
import HeaderRows from '@/components/HeaderRows.vue';
import PageFrame from '@/components/PageFrame.vue';

const KINDS: { value: NeutralKind; title: string }[] = [
  { value: 'not_found', title: 'Not found' },
  { value: 'page', title: 'A page of a scenario' },
  { value: 'redirect', title: 'Another website' },
  { value: 'answer', title: 'Custom answer' },
];
const HEADERS = ['Content-Type', 'Cache-Control', 'Content-Language', 'Content-Security-Policy', 'Location', 'Referrer-Policy', 'Retry-After', 'Server', 'Set-Cookie', 'Strict-Transport-Security', 'WWW-Authenticate', 'X-Content-Type-Options', 'X-Frame-Options', 'X-Robots-Tag'];
const props = defineProps<{
  scenarios: { value: string; title: string }[];
  errors: Record<string, string[] | undefined>;
  /** Where the page is that an operator wrote before, if there is one. */
  own: string | null;
}>();
const form = defineModel<Strangers>({ required: true });
const toast = useToastStore();
const view = ref<'code' | 'preview'>('code');
const loading = ref(false);

const text = computed({
  get: () => (form.value.kind === 'answer' ? form.value.content : (form.value.page ?? '')),
  set: (now) => (form.value.kind === 'answer' ? (form.value.content = now) : (form.value.page = now)),
});
const type = computed(() => form.value.headers.find((h) => h.name.trim().toLowerCase() === 'content-type')?.value.toLowerCase() ?? '');
const language = computed<Language>(() => {
  if (form.value.kind !== 'answer' || type.value.includes('html') || type.value.includes('xml')) return 'html';
  if (type.value.includes('css')) return 'css';
  return /json|javascript/.test(type.value) ? 'js' : 'text';
});
const isPage = computed(() => form.value.kind !== 'answer' || type.value.includes('html'));

async function load() {
  if (!props.own) return void (form.value.page = USUAL_PAGE);
  loading.value = true;
  try {
    fillIn(form.value, await api<Written>('GET', props.own));
  } catch (e) {
    toast.error(e);
  } finally {
    loading.value = false;
  }
}
</script>

<style scoped>
.line { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 12px; }
.status { max-width: 220px; }
.text { flex: none; display: flex; border: 1px solid var(--ax-line); height: min(360px, 50vh); overflow: hidden; }
.text > * { flex: 1; min-width: 0; }
</style>
