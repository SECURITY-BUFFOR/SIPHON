<template>
  <form-dialog v-model="open" :title="title" button-text="Import" :busy="busy" @submit="send">
    <p v-if="stage" class="ax-meta">Its content is replaced. Its name, address, service and rules stay, and so does what you decided about fields that are still there.</p>
    <p v-if="email" class="ax-meta">{{ replaces ? 'It takes the place of the email that is there. ' : '' }}Save the email in your mail program as a file that ends with .eml. An HTML file works, too, and a ZIP with one and its pictures.</p>
    <p v-else class="ax-meta">Open the page in your browser and save it as “single file”. Or save it as “complete” and put the file and the folder beside it into one ZIP.</p>
    <v-file-input v-model="file" label="File" :accept="`${email ? '.eml,' : ''}.mhtml,.mht,.html,.htm,.zip`" :clearable="false" prepend-icon="" prepend-inner-icon="mdi-file-code-outline" :error-messages="problem" />
    <v-radio-group v-if="pages.length" v-model="page" label="Which page do you want?" density="compact" hide-details>
      <v-radio v-for="p in pages" :key="p" :label="p" :value="p" />
    </v-radio-group>
  </form-dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { api, apiFile, ApiError, qs } from '@/api/client';
import type { EmailShort, Stage, StageShort } from '@/api/types';
import FormDialog from '@/components/FormDialog.vue';

/** With a page it replaces the content of that one. */
const props = defineProps<{
  scenarioId: string;
  stage: StageShort | null;
  /** The email of the scenario instead; `replaces` is the one that is there. */
  email?: boolean;
  replaces?: EmailShort | null;
}>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ imported: [stage: Stage]; email: [] }>();
const title = computed(() => (props.email ? 'Import an email' : props.stage ? `Import “${props.stage.name}” again` : 'Import a page'));
const scenario = computed(() => `/api/v1/scenarios/${props.scenarioId}`);
/** What is replaced. */
const place = computed(() => (props.email ? `${scenario.value}/email` : props.stage && `${scenario.value}/stages/${props.stage.id}`));
const busy = ref(false);
const file = ref<File | File[] | null>(null);
const problem = ref<string[]>([]);
/** The pages of a ZIP that has several. */
const pages = ref<string[]>([]);
const page = ref<string | null>(null);
/** The version of the page that somebody knows they replace. */
let version: number | undefined;

function forget() {
  problem.value = [];
  pages.value = [];
  page.value = null;
}
watch(open, (now) => {
  if (!now) return;
  file.value = null;
  version = props.email ? props.replaces?.version : props.stage?.version;
  forget();
});
watch(file, forget);
async function changed(url: string) {
  try {
    ({ version } = await api<{ version: number }>('GET', url));
    problem.value = [`Somebody changed this ${props.email ? 'email' : 'page'} after you opened the scenario. Look at it first, or press “Import” again to replace it.`];
  } catch (e) {
    problem.value = e instanceof ApiError ? e.messages : [String(e)];
  }
}
async function send() {
  const chosen = [file.value].flat()[0];
  problem.value = [];
  if (!chosen) return void (problem.value = ['Choose a file.']);
  if (pages.value.length && !page.value) return void (problem.value = ['Choose one of the pages.']);
  busy.value = true;
  try {
    if (props.email) {
      await apiFile('POST', `${scenario.value}/email/import${qs({ version, page: page.value })}`, chosen);
      open.value = false;
      emit('email');
      return;
    }
    const query = qs({ stage: props.stage?.id, version, page: page.value });
    const stage = await apiFile<Stage>('POST', `${scenario.value}/import${query}`, chosen);
    open.value = false;
    emit('imported', stage);
  } catch (e) {
    if (e instanceof ApiError && e.code === 'choose_page') pages.value = (e.data as { pages: string[] }).pages;
    else if (e instanceof ApiError && e.status === 409 && place.value) await changed(place.value);
    else problem.value = e instanceof ApiError ? e.messages : [String(e)];
  } finally {
    busy.value = false;
  }
}
</script>
