<template>
  <!-- The cursor stays on the page while somebody presses a button here. -->
  <div v-if="box || pulled.held" ref="bar" class="element-bar" :class="{ away: !box }" role="toolbar" :aria-label="typing ? 'The words' : 'The selected element'" :style="{ left: `${left}px`, top: `${top}px` }" @mousedown="keep">
    <template v-if="typing">
      <v-btn v-for="m in MARKS" :key="m.what" v-bind="small" :icon="m.icon" :aria-label="m.title" :title="`${m.title} (Ctrl+${m.what.toUpperCase()})`" :active="marks?.[m.what]" :aria-pressed="!!marks?.[m.what]" @click="emit('mark', m.what)" />
      <v-menu v-model="linking" :close-on-content-click="false" @after-enter="address?.focus()">
        <template #activator="{ props: p }">
          <v-btn v-bind="{ ...small, ...p }" icon="mdi-link" aria-label="Link" title="Link (Ctrl+K)" :active="!!marks?.link" :disabled="!marks?.words && !marks?.link" />
        </template>
        <form class="link-form" @submit.prevent="link(href)" @keydown.esc="back">
          <v-text-field ref="address" v-model="href" label="Leads to" density="compact" hide-details placeholder="https://" />
          <div class="row">
            <v-btn type="submit" color="primary" size="small" :disabled="!href.trim()">Set link</v-btn>
            <v-btn v-if="noun !== 'page'" variant="outlined" size="small" @click="link('{{ link }}')">To the campaign</v-btn>
            <v-btn v-if="marks?.link" variant="outlined" size="small" @click="link('')">Remove link</v-btn>
          </div>
        </form>
      </v-menu>
      <v-btn variant="text" size="small" title="Done (Esc)" @click="emit('done')">Done</v-btn>
    </template>
    <template v-else>
      <span class="name" title="Drag it to another place" @pointerdown="(e) => begin(e, name, pull)" @click="(e) => emit('under', e)"><v-icon icon="mdi-drag" size="18" aria-hidden="true" />{{ name }}</span>
      <v-btn v-for="a in actions" :key="a.title" v-bind="small" :icon="a.icon" :aria-label="a.title" :title="a.key ? `${a.title} (${a.key})` : a.title" :disabled="a.disabled" @click="a.run" />
    </template>
  </div>
</template>

<script setup lang="ts">
// What can be done with the selected element, right beside it on the page.
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import type { VTextField } from 'vuetify/components';
import { pulled, usePull, type Pull } from '@/composables/pull';
import type { Box, Marks } from '@/components/PageFrame.vue';
import type { Noun } from '@/util/element';

export type BarAction = { title: string; icon: string; key?: string; disabled?: boolean; run: () => unknown };
const props = defineProps<{
  /** Where the element is, in the sizes of the page. */
  box: Box | null;
  scale: number;
  /** The room there is. */
  width: number;
  height: number;
  name: string;
  actions: BarAction[];
  pull: Pull;
  /** Somebody types in it. */
  typing: boolean;
  marks: Marks | null;
  noun: Noun;
}>();
/** `under`: a click was meant for what the bar hides. */
const emit = defineEmits<{ mark: [what: 'b' | 'i' | 'u' | 'a', href?: string]; done: []; under: [click: MouseEvent]; back: [] }>();
const begin = usePull();

const small = { variant: 'text', size: 'small', density: 'comfortable', rounded: 0 } as const;
const MARKS = [
  { what: 'b', title: 'Bold', icon: 'mdi-format-bold' },
  { what: 'i', title: 'Italic', icon: 'mdi-format-italic' },
  { what: 'u', title: 'Underlined', icon: 'mdi-format-underline' },
] as const;

const linking = ref(false);
const href = ref('');
const address = ref<VTextField>();
watch(linking, (on) => {
  if (on) href.value = props.marks?.href ?? '';
});
function link(to: string) {
  linking.value = false;
  emit('mark', 'a', to.trim());
}
/** Without a link, typing goes on. The menu gives the cursor to its button first. */
function back() {
  linking.value = false;
  setTimeout(() => emit('back'));
}
function keep(e: MouseEvent) {
  if (props.typing) e.preventDefault();
}

const bar = ref<HTMLElement>();
const own = ref({ width: 0, height: 36 });
const measure = new ResizeObserver(([now]) => (own.value = { width: (now.target as HTMLElement).offsetWidth, height: (now.target as HTMLElement).offsetHeight }));
watch(bar, (e) => {
  measure.disconnect();
  if (e) measure.observe(e);
}, { flush: 'post' });
onBeforeUnmount(() => measure.disconnect());

const GAP = 8;
const left = computed(() => Math.max(0, Math.min((props.box?.[0] ?? 0) * props.scale, props.width - own.value.width)));
const top = computed(() => {
  // There is room for it above the page, so it never hides what follows the element.
  const above = (props.box?.[1] ?? 0) * props.scale - own.value.height - GAP;
  return Math.min(Math.max(above, -own.value.height - 2), props.height - own.value.height);
});
defineExpose({ link: () => (linking.value = !!props.marks?.words || !!props.marks?.link) });
</script>

<style scoped>
.element-bar { position: absolute; z-index: 1; display: flex; align-items: center; max-width: 100%; background: rgb(var(--v-theme-surface)); color: rgb(var(--v-theme-on-surface)); border: 1px solid rgb(var(--v-theme-primary)); }
/* What is dragged by it would be let go of without it. */
.away { visibility: hidden; }
.name { display: flex; align-items: center; padding: 0 8px 0 2px; font-size: 13px; white-space: nowrap; cursor: grab; user-select: none; touch-action: none; }
.link-form { width: 320px; max-width: 90vw; padding: 12px; background: rgb(var(--v-theme-surface)); border: 1px solid var(--ax-line); }
.row { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 10px; }
</style>
