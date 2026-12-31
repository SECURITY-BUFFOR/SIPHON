<template>
  <div class="paper">
    <h3 class="ax-h4">Paper</h3>
    <v-select label="Size" :model-value="paper.size" :items="SIZES" v-bind="look" @update:model-value="turn" />
    <v-btn-toggle :model-value="lies" mandatory density="compact" variant="outlined" divided role="group" aria-label="How the paper lies" @update:model-value="(on: boolean) => on !== lies && emit('change', { sideways: on !== isSlide })">
      <v-btn :value="false" size="small" prepend-icon="mdi-crop-portrait">Upright</v-btn>
      <v-btn :value="true" size="small" prepend-icon="mdi-crop-landscape">Sideways</v-btn>
    </v-btn-toggle>
    <div class="two">
      <v-text-field :key="`margin ${paper.margin}`" label="Margins" type="number" min="0" max="80" step="1" suffix="mm" :model-value="paper.margin" v-bind="look" @change="(e: Event) => size('margin', e, 0, 80)" />
      <label class="colour">Colour of the paper <input type="color" :value="paper.colour" @change="(e) => emit('change', { colour: (e.target as HTMLInputElement).value })" /></label>
    </div>
    <h3 class="ax-h4">Text that says nothing else</h3>
    <v-select label="Font of the file" :model-value="paper.font" :items="FONTS" v-bind="look" @update:model-value="(font: Paper['font']) => emit('change', { font })" />
    <div class="two">
      <v-text-field :key="`text ${paper.text}`" label="Size of the text" type="number" min="6" max="72" step="0.5" suffix="pt" :model-value="paper.text" v-bind="look" @change="(e: Event) => size('text', e, 6, 72)" />
      <label class="colour">Colour of the text <input type="color" :value="paper.ink" @change="(e) => emit('change', { ink: (e.target as HTMLInputElement).value })" /></label>
    </div>
  </div>
</template>

<script setup lang="ts">
// What all pages of a file have in common.
import { computed } from 'vue';
import type { Paper } from '@/api/types';
import { isSlide as liesAlready, resized } from '@/util/attachments';

const props = defineProps<{ paper: Paper }>();
const emit = defineEmits<{ change: [change: Partial<Paper>] }>();
const look = { density: 'compact', hideDetails: true } as const;
const SIZES: { value: Paper['size']; title: string }[] = [
  { value: 'a4', title: 'A4, 210 × 297 mm' }, { value: 'a5', title: 'A5, 148 × 210 mm' }, { value: 'letter', title: 'Letter, 216 × 279 mm' },
  { value: 'wide', title: 'Slide, 16:9' }, { value: 'slide', title: 'Slide, 4:3' },
];
const FONTS: { value: Paper['font']; title: string }[] = [{ value: 'calibri', title: 'Calibri' }, { value: 'arial', title: 'Arial' }, { value: 'times', title: 'Times New Roman' }, { value: 'courier', title: 'Courier New' }];
const isSlide = computed(() => liesAlready(props.paper));
const lies = computed(() => props.paper.sideways !== isSlide.value);
function turn(to: Paper['size']) {
  const { size, sideways } = resized(props.paper, to);
  emit('change', { size, sideways });
}
function size(what: 'margin' | 'text', e: Event, least: number, most: number) {
  const input = e.target as HTMLInputElement;
  const now = input.value.trim() === '' ? NaN : Math.round(Math.min(most, Math.max(least, Number(input.value))) * 10) / 10;
  input.value = String(Number.isFinite(now) ? now : props.paper[what]);
  if (Number.isFinite(now) && now !== props.paper[what]) emit('change', { [what]: now });
}
</script>

<style scoped>
.paper { display: grid; gap: 12px; margin-top: 14px; }
.paper h3 { margin: 0; }
.two { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); align-items: center; gap: 12px 10px; }
.colour { display: flex; align-items: center; justify-content: space-between; gap: 6px; font-size: 13px; }
input[type='color'] { flex: none; width: 34px; height: 26px; padding: 2px; border: 1px solid rgba(var(--v-theme-on-surface), 0.5); background: none; cursor: pointer; }
</style>
