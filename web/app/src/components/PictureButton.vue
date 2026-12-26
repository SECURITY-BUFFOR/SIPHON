<template>
  <v-btn variant="outlined" size="small" class="picture" :aria-label="`Save “${title}” as a picture`" :loading="busy" @click="save">Picture</v-btn>
</template>

<script setup lang="ts">
import { ref } from 'vue';
import { download } from '@/api/client';
import { useToastStore } from '@/stores/toast';

const props = defineProps<{
  title: string;
  /** For the name of the file. */
  campaign: string;
  make: () => Promise<Blob>;
}>();
const toast = useToastStore();
const busy = ref(false);
async function save() {
  busy.value = true;
  try {
    const name = `${props.campaign} - ${props.title}`.replace(/[\\/:*?"<>|\p{Cc}]/gu, '').slice(0, 120).trim();
    download(await props.make(), `${name}.png`);
  } catch (e) {
    toast.error(e);
  } finally {
    busy.value = false;
  }
}
</script>

<style scoped>
.picture { flex-shrink: 0; }
</style>
