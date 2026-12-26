<template>
  <section v-if="files.length || missing.length" aria-labelledby="files" class="part">
    <h2 id="files" class="ax-h3">Files of this {{ email ? 'email' : 'page' }}</h2>
    <ul class="plain">
      <li v-for="path in missing" :key="path" class="file">
        <span class="wrap">{{ path }}<span class="ax-problem d-block">This file is missing.</span></span>
        <file-button v-if="!readonly" size="small" :label="`File for ${path}`" button-text="Upload" :aria-label="`Upload ${path}`" :disabled="busy" @file="(file: File) => put(path, file)" />
      </li>
      <li v-for="f in files" :key="f.path" class="file">
        <span class="wrap">{{ f.path }} <span class="muted">{{ bytes(f.size) }}</span></span>
        <span v-if="!readonly" class="d-flex">
          <file-button icon="mdi-upload" :prepend-icon="undefined" variant="text" size="x-small" :label="`New file for ${f.path}`" button-text="" :aria-label="`Replace ${f.path}`" :disabled="busy" @file="(file: File) => put(f.path, file, f.id)" />
          <v-btn icon="mdi-delete-outline" variant="text" size="x-small" :aria-label="`Remove ${f.path}`" :disabled="busy" @click="remove(f)" />
        </span>
      </li>
    </ul>
  </section>
  <section v-if="elsewhere.length" aria-labelledby="elsewhere" class="part">
    <h2 id="elsewhere" class="ax-h3">{{ email ? 'From' : 'Loaded from' }} other servers</h2>
    <p v-if="email" class="muted">{{ LEFT_OUT }}</p>
    <p v-else class="muted">Design and Preview leave them out, agents do not. Their owners see who opens the page. Better save these files and use them from here.</p>
    <ul class="plain"><li v-for="from in elsewhere" :key="from">{{ from }}</li></ul>
  </section>
</template>

<script setup lang="ts">
import { api, apiFile, qs } from '@/api/client';
import type { StageFile } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { bytes } from '@/util/format';
import { LEFT_OUT } from '@/util/scenario';
import FileButton from '@/components/FileButton.vue';

/** `url` is that of the page. */
const props = defineProps<{ url: string; files: StageFile[]; missing: string[]; elsewhere: string[]; email?: boolean; readonly?: boolean }>();
/** `null`: nothing was changed here, but perhaps by somebody else. */
const emit = defineEmits<{ changed: [path: string | null] }>();
const { busy, submit } = useSubmit();
async function put(path: string, file: File, replaces?: string) {
  const done = await submit(() => apiFile('POST', `${props.url}/files${qs({ path, replaces })}`, file));
  emit('changed', done ? path : null);
}
async function remove(file: StageFile) {
  const done = await submit(async () => {
    await api('DELETE', `${props.url}/files/${file.id}`);
    return true;
  });
  if (done) emit('changed', file.path);
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; min-width: 0; }
.file { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
</style>
