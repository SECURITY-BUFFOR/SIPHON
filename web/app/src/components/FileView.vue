<template>
  <div class="view">
    <v-progress-linear v-if="!blob && !failed" indeterminate />
    <template v-else>
      <img v-if="picture" :src="picture" :alt="file.path" @load="(e) => (size = sizeOf(e.target as HTMLImageElement))" />
      <p v-else-if="failed">This file cannot be read. Upload it again under “Files of this {{ noun }}”.</p>
      <p v-else>This file is no text, so there is nothing to change here. Another one can take its place under “Files of this {{ noun }}”.</p>
      <p class="ax-meta">{{ [size, bytes(file.size)].filter(Boolean).join(', ') }}</p>
      <v-btn v-if="blob" variant="outlined" @click="download(blob, nameIn(file.path))">Download</v-btn>
    </template>
  </div>
</template>

<script setup lang="ts">
// A file that nobody changes as a text.
import { ref, shallowRef, watch } from 'vue';
import { apiBlob, download } from '@/api/client';
import type { StageFile } from '@/api/types';
import { isPicture, nameIn } from '@/util/files';
import { bytes } from '@/util/format';

/** `url` is that of the page. */
const props = defineProps<{ url: string; file: StageFile; noun: string }>();
const blob = shallowRef<Blob | null>(null);
const picture = ref('');
const size = ref('');
const failed = ref(false);
const sizeOf = (i: HTMLImageElement) => `${i.naturalWidth} × ${i.naturalHeight} pixels`;
const asAddress = (blob: Blob) =>
  new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
watch(
  () => props.file.id,
  async (id) => {
    [blob.value, picture.value, size.value, failed.value] = [null, '', '', false];
    try {
      const got = (await apiBlob('GET', `${props.url}/files/${id}`)).blob;
      // The server sends every file as plain bytes.
      const address = isPicture(props.file) ? await asAddress(new Blob([got], { type: props.file.content_type })) : '';
      if (id === props.file.id) [blob.value, picture.value] = [got, address];
    } catch {
      if (id === props.file.id) failed.value = true;
    }
  },
  { immediate: true },
);
</script>

<style scoped>
.view { display: flex; flex-direction: column; align-items: flex-start; gap: 12px; padding: 20px; overflow: auto; }
.view p { margin: 0; }
/* What can be seen through shows as such. */
img { max-width: 100%; border: 1px solid var(--ax-line); background: repeating-conic-gradient(rgba(var(--v-theme-on-surface), 0.12) 0 25%, transparent 0 50%) 0 0 / 16px 16px; }
</style>
