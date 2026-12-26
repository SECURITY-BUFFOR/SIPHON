<template>
  <div class="command">
    <pre>{{ command }}</pre>
    <v-btn icon="mdi-content-copy" variant="text" size="small" aria-label="Copy command" @click="copy" />
  </div>
</template>

<script setup lang="ts">
import { useToastStore } from '@/stores/toast';

const props = defineProps<{ command: string }>();
const toast = useToastStore();
async function copy() {
  try {
    await navigator.clipboard.writeText(props.command);
    toast.success('Copied');
  } catch {
    // Browsers allow it only over HTTPS.
    toast.push('The browser does not allow copying here. Select the command and copy it.', 'warning');
  }
}
</script>

<style scoped>
.command { display: flex; align-items: flex-start; gap: 4px; background: rgba(var(--v-theme-on-surface), 0.05); }
pre { flex: 1; min-width: 0; margin: 0; padding: 10px 12px; font-family: var(--ax-mono); font-size: 13px; white-space: pre-wrap; overflow-wrap: anywhere; }
</style>
