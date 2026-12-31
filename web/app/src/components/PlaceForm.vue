<template>
  <div class="place" role="group" aria-label="Place">
    <v-select label="Place" :model-value="place" :items="items" density="compact" hide-details @update:model-value="(to: Place) => to !== place && emit('act', toPlace(found, to, stands, without))" />
    <template v-if="place === 'free'">
      <div class="sizes">
        <v-text-field v-for="x in FREE" :key="`${x.title} ${at[x.of]}`" :label="x.title" :model-value="at[x.of]" v-bind="number" @change="(e: Event) => set(x.of, e)" />
      </div>
      <div class="edges">
        <v-btn v-for="x in EDGES" :key="x.title" :icon="x.icon" variant="text" size="small" density="comfortable" rounded="0" :aria-label="x.title" :title="x.title" @click="to(x.run())" />
      </div>
      <p class="muted">Drag it on the page, or use the arrow keys: one millimetre each, and five with Shift. Text below goes on as if it was not there.</p>
    </template>
    <v-text-field v-if="place !== 'free' && isSized" :key="`width ${stands.width}`" label="Width" :model-value="stands.width" v-bind="number" @change="(e: Event) => set('width', e)" />
  </div>
</template>

<script setup lang="ts">
// Where the selected element stands on its page of paper.
import { computed } from 'vue';
import type { Stands } from '@/components/PageFrame.vue';
import { without } from '@/editor/cascade';
import { freeAt, isButton, placeOf, placesFor, toPlace, type Place } from '@/editor/place';
import type { Act } from '@/editor/several';
import type { Found } from '@/editor/source';
import { rounded } from '@/util/units';

const props = defineProps<{
  found: Found;
  /** The style of what it stands in. */
  around: string;
  /** Where the browser shows it. */
  stands: Stands;
}>();
const emit = defineEmits<{ act: [act: Act] }>();

const PLACES: Record<Place, string> = {
  text: 'In the text', middle: 'In the text, in the middle', end: 'In the text, at the right',
  left: 'At the left, with text beside it', right: 'At the right, with text beside it', free: 'Anywhere on the page',
};
const number = { type: 'number', min: 0, step: 0.5, suffix: 'mm', density: 'compact', hideDetails: true } as const;
const place = computed(() => placeOf(props.found));
const items = computed(() => placesFor(props.found, props.around).map((value) => ({ value, title: value === 'text' && !['img', 'a', 'div', 'table'].includes(props.found.tag) ? 'Where it is in the text' : PLACES[value] })));
/** Text is as wide as its page, and a button as its words. */
const isSized = computed(() => ['img', 'div', 'table'].includes(props.found.tag));
const at = computed(() => ({ ...freeAt(props.found.attributes.style ?? '', props.stands), width: props.stands.width }));
const FREE = computed(() => (['left', 'top', 'width'] as const).filter((of) => of !== 'width' || !isButton(props.found)).map((of) => ({ of, title: { left: 'From the left', top: 'From above', width: 'Width' }[of] })));

type Sizes = Partial<Record<'left' | 'top' | 'width', number>>;
const to = (now: Sizes) => emit('act', (s, x) => s.setStyles(x, Object.fromEntries(Object.entries(now).map(([name, n]) => [name, `${rounded(Math.max(0, n))}mm`]))));
function set(of: keyof Sizes, e: Event) {
  const n = Number((e.target as HTMLInputElement).value);
  if (Number.isFinite(n) && (n > 0 || of !== 'width')) to({ [of]: n });
}
const page = computed(() => props.stands.page);
const EDGES: { title: string; icon: string; run: () => Sizes }[] = [
  { title: 'To the left margin', icon: 'mdi-align-horizontal-left', run: () => ({ left: page.value.margin }) },
  { title: 'To the middle, from left to right', icon: 'mdi-align-horizontal-center', run: () => ({ left: (page.value.width - props.stands.width) / 2 }) },
  { title: 'To the right margin', icon: 'mdi-align-horizontal-right', run: () => ({ left: page.value.width - page.value.margin - props.stands.width }) },
  { title: 'To the upper margin', icon: 'mdi-align-vertical-top', run: () => ({ top: page.value.margin }) },
  { title: 'To the middle, from top to bottom', icon: 'mdi-align-vertical-center', run: () => ({ top: (page.value.height - props.stands.height) / 2 }) },
  { title: 'To the lower margin', icon: 'mdi-align-vertical-bottom', run: () => ({ top: page.value.height - page.value.margin - props.stands.height }) },
];
</script>

<style scoped>
.place { display: grid; gap: 12px; }
.sizes { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px 10px; }
.edges { display: flex; flex-wrap: wrap; }
.place .muted { margin: 0; font-size: 13px; }
</style>
