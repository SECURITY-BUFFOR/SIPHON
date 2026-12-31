<template>
  <div class="page-style">
    <h3 class="ax-h4">Colours</h3>
    <p v-if="!colours.length" class="muted">This {{ noun }} names no colours.</p>
    <ul class="plain">
      <li v-for="x in colours" :key="x.colour">
        <input type="color" :value="x.colour === COMPANY ? company : x.colour" :aria-label="`Colour ${nameOf(x.colour)}, used ${times(x.count)}`" @change="(e) => colour(x.colour, (e.target as HTMLInputElement).value)" />
        <span class="name">{{ nameOf(x.colour) }}</span>
        <span class="muted">{{ x.count }} ×</span>
        <v-btn v-if="x.colour !== COMPANY" icon="mdi-domain" variant="text" size="x-small" :aria-label="`Use the company’s colour for ${x.colour}`" :title="`Use the company’s colour for ${x.colour}`" @click="colour(x.colour, COMPANY)" />
      </li>
    </ul>
    <h3 class="ax-h4">Fonts</h3>
    <p v-if="!fonts.length" class="muted">This {{ noun }} names no fonts.</p>
    <v-select
      v-for="x in fonts"
      :key="x.font"
      :label="`${fontName(x.font)}, used ${times(x.count)}`"
      :model-value="x.font"
      :items="choices"
      density="compact"
      hide-details
      @update:model-value="(to: string) => to !== x.font && emit('change', (html, texts) => refont(html, texts, x.font, to))"
    />
    <p class="muted">A change here is made everywhere at once{{ noun === 'page' ? ', also in files with styles' : '' }}.</p>
  </div>
</template>

<script setup lang="ts">
// The colours and fonts of the whole page.
import { computed } from 'vue';
import { coloursOf, fontsOf, recolour, refont, type Changed } from '@/editor/palette';
import type { Files } from '@/editor/sheets';
import type { Noun } from '@/util/element';
import { COMPANY, colourOf, fontChoices, fontName, FONTS, PAPER_FONTS } from '@/util/look';

const props = defineProps<{ html: string; texts: Files; company: string; noun: Noun }>();
const emit = defineEmits<{ change: [change: (html: string, texts: Files) => Changed] }>();

const colours = computed(() => coloursOf(props.html, props.texts, colourOf));
const fonts = computed(() => fontsOf(props.html, props.texts));
const choices = computed(() => fontChoices(fonts.value.map((f) => f.font), props.noun === 'attachment' ? PAPER_FONTS : FONTS));
const nameOf = (colour: string) => (colour === COMPANY ? 'of the company' : colour);
const times = (n: number) => (n === 1 ? 'once' : `${n} times`);
function colour(from: string, to: string) {
  if (from !== to) emit('change', (html, texts) => recolour(html, texts, colourOf, from, to));
}
</script>

<style scoped>
.page-style { display: grid; gap: 12px; margin-top: 14px; }
.page-style h3, .page-style p { margin: 0; }
.plain { list-style: none; margin: 0; padding: 0; }
.plain > li { display: flex; align-items: center; gap: 8px; padding: 4px 0; border: 0; }
.name { flex: 1; font-family: var(--ax-mono); font-size: 13px; }
input[type='color'] { width: 34px; height: 26px; padding: 2px; border: 1px solid rgba(var(--v-theme-on-surface), 0.5); background: none; cursor: pointer; }
</style>
