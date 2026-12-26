<template>
  <form-dialog v-model="open" title="Import a scenario" button-text="Import" :busy="busy" @submit="send">
    <p class="ax-meta">A file that somebody saved here or in another SIPHON. Look at its pages before you use it: scripts are taken out, but nobody has read the texts.</p>
    <v-file-input v-model="file" label="File" accept=".zip" :clearable="false" prepend-icon="" prepend-inner-icon="mdi-folder-zip-outline" :error-messages="problem" />
  </form-dialog>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import { apiFile, ApiError } from '@/api/client';
import type { Scenario } from '@/api/types';
import FormDialog from '@/components/FormDialog.vue';

/** `url` takes the file. */
const props = defineProps<{ url: string }>();
const open = defineModel<boolean>({ required: true });
const router = useRouter();
const busy = ref(false);
const file = ref<File | File[] | null>(null);
const problem = ref<string[]>([]);

watch(open, (now) => now && (file.value = null));
watch([open, file], () => (problem.value = []));
async function send() {
  const chosen = [file.value].flat()[0];
  problem.value = chosen ? [] : ['Choose a file.'];
  if (!chosen) return;
  busy.value = true;
  try {
    const made = await apiFile<Scenario>('POST', props.url, chosen);
    await router.push({ name: 'scenario', params: { scenarioId: made.id }, query: { imported: '1' } });
  } catch (e) {
    problem.value = e instanceof ApiError ? e.messages : [String(e)];
  } finally {
    busy.value = false;
  }
}
</script>
