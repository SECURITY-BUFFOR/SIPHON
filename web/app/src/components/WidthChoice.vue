<template>
  <div class="size">
    <v-btn-toggle v-model="pageWidth" density="compact" variant="outlined" divided mandatory role="group" aria-label="Size of the page">
      <v-btn v-for="w in WIDTHS" :key="w.width" :value="w.width" size="small" :title="`${w.width} pixels wide`">{{ w.title }}</v-btn>
    </v-btn-toggle>
    <label class="own">
      <input type="number" aria-label="Width in pixels" :min="LEAST" :max="MOST" step="10" :value="pageWidth" @change="own" />
      px
    </label>
  </div>
</template>

<script setup lang="ts">
import { pageWidth, WIDTHS } from '@/composables/width';

const [LEAST, MOST] = [240, 2560];
function own(e: Event) {
  const input = e.target as HTMLInputElement;
  const wanted = Math.round(Number(input.value));
  if (wanted) pageWidth.value = Math.min(MOST, Math.max(LEAST, wanted));
  input.value = String(pageWidth.value);
}
</script>

<style scoped>
.size { display: flex; align-items: center; gap: 8px; }
/* A page takes all of a small screen. */
@media (max-width: 860px) { .size { display: none; } }
.own { display: flex; align-items: center; gap: 4px; font-size: 13px; }
.own input { width: 68px; height: 28px; padding: 0 6px; border: 1px solid rgba(var(--v-theme-on-surface), 0.5); background: transparent; color: inherit; font: inherit; }
</style>
