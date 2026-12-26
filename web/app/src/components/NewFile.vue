<template>
  <v-btn variant="outlined" size="small" block prepend-icon="mdi-plus" class="mb-3" @click="open = true">New file</v-btn>
  <form-dialog v-model="open" title="New file" button-text="Make" :busy="busy" @submit="make">
    <v-text-field v-model="name" label="Name" placeholder="css/extra.css" persistent-placeholder autofocus :error-messages="errors.path" />
    <p class="ax-meta">A name with .css is for styles, one with .js for a script. The page uses the file as soon as you save. Other files, such as pictures, are uploaded where they are used.</p>
  </form-dialog>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue';
import { apiFile, qs } from '@/api/client';
import type { StageFile } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import FormDialog from '@/components/FormDialog.vue';

/** `url` is that of the page. */
const props = defineProps<{ url: string }>();
const emit = defineEmits<{ made: [file: StageFile] }>();
const open = ref(false);
const name = ref('');
const { busy, errors, submit } = useSubmit('path');
watch(open, (now) => {
  if (now) [name.value, errors.value] = ['', {}];
});
async function make() {
  const path = name.value.trim();
  const refuse = (why: string) => (errors.value = { path: [why] });
  if (!path) return refuse('Enter a name, such as css/extra.css.');
  if (!/[^/]\.(css|m?js)$/i.test(path)) return refuse('End the name with .css or .js.');
  const made = await submit(() => apiFile<StageFile>('POST', `${props.url}/files${qs({ path, new: true })}`, new File([], 'new')));
  if (!made) return;
  open.value = false;
  emit('made', made);
}
</script>
