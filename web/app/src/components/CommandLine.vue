<template>
  <div class="command">
    <pre>{{ command }}</pre>
    <v-btn icon="mdi-content-copy" variant="text" size="small" aria-label="Copy command" @click="copy(command)" />
  </div>
</template>

<script setup lang="ts">
import { useCopy } from '@/composables/copy';

defineProps<{ command: string }>();
const copy = useCopy('command');
</script>

<style scoped>
.command { display: flex; align-items: flex-start; gap: 4px; background: rgba(var(--v-theme-on-surface), 0.05); }
pre { flex: 1; min-width: 0; margin: 0; padding: 10px 12px; font-family: var(--ax-mono); font-size: 13px; white-space: pre-wrap; overflow-wrap: anywhere; }
</style>
