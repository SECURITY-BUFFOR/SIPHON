<template>
  <div
    ref="list"
    class="layers"
    role="tree"
    aria-label="Layers"
    aria-multiselectable="true"
    tabindex="0"
    :aria-activedescendant="main >= from && main < to ? `layer-${rows[main].at}` : undefined"
    @scroll="top = list!.scrollTop"
    @keydown="press"
  >
    <p v-if="!rows.length" class="muted">Nothing is {{ noun === 'page' ? 'on' : 'in' }} the {{ noun }} yet.</p>
    <div ref="all" class="all" :style="{ height: `${rows.length * ROW}px` }">
      <div
        v-for="(x, i) in rows.slice(from, to)"
        :id="`layer-${x.at}`"
        :key="x.at"
        role="treeitem"
        class="layer"
        :class="{ chosen: chosen.includes(x.at), into: mark?.row === from + i && mark.where === 'into' }"
        :style="{ top: `${(from + i) * ROW}px`, paddingLeft: `${4 + Math.min(x.depth, 12) * 12}px` }"
        :aria-level="x.depth + 1"
        :aria-selected="chosen.includes(x.at)"
        :aria-expanded="x.inside ? !folded.has(x.at) : undefined"
        @pointerdown="(e) => !still && begin(e, nameOf(x, noun), pull(x))"
        @click="(e) => emit('select', x.at, e.shiftKey || e.ctrlKey || e.metaKey)"
      >
        <button v-if="x.inside" type="button" tabindex="-1" class="fold" aria-hidden="true" :title="folded.has(x.at) ? 'Show what is in it' : 'Hide what is in it'" @pointerdown.stop @click.stop="fold(x.at)">
          <v-icon :icon="folded.has(x.at) ? 'mdi-chevron-right' : 'mdi-chevron-down'" size="16" />
        </button>
        <span v-else class="fold" />
        <span class="name">{{ nameOf(x, noun) }}</span>
        <span class="muted says">{{ x.text }}</span>
      </div>
      <div v-if="mark && mark.where !== 'into'" class="line" :style="{ top: `${(mark.row + (mark.where === 'behind' ? 1 : 0)) * ROW - 1}px`, left: `${4 + Math.min(rows[mark.row].depth, 12) * 12}px` }" />
    </div>
  </div>
</template>

<script setup lang="ts">
// What stands in what on the page. Only the rows in sight are drawn: a page can have many thousands.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue';
import { usePull, type Pull } from '@/composables/pull';
import { followed, type Moved } from '@/editor/edits';
import type { Places } from '@/editor/html';
import type { Layer, Spot } from '@/editor/source';
import type { Key } from '@/components/PageFrame.vue';
import { nameOf, type Noun } from '@/util/element';

const ROW = 26;
const props = defineProps<{
  layers: Layer[];
  /** The selected elements, the main one first. */
  chosen: number[];
  /** They are only looked at. */
  still?: boolean;
  noun: Noun;
  /** What can stand in what. */
  places: Places;
}>();
const emit = defineEmits<{ select: [at: number, add: boolean]; /** One more is selected, or one less on the way back. */ extend: [at: number]; move: [at: number, to: Spot]; key: [key: Key] }>();
const begin = usePull();

const folded = shallowRef(new Set<number>());
function fold(at: number, on = !folded.value.has(at)) {
  const now = new Set(folded.value);
  if (on) now.add(at);
  else now.delete(at);
  folded.value = now;
}
/** Those that are not inside of a folded one. */
const rows = computed(() => {
  const list: Layer[] = [];
  let hidden = Infinity;
  for (const x of props.layers) {
    if (x.depth > hidden) continue;
    hidden = folded.value.has(x.at) ? x.depth : Infinity;
    list.push(x);
  }
  return list;
});
const main = computed(() => rows.value.findIndex((x) => x.at === props.chosen[0]));

const list = ref<HTMLElement>();
const all = ref<HTMLElement>();
const [top, height] = [ref(0), ref(0)];
const from = computed(() => Math.max(0, Math.floor(top.value / ROW) - 5));
const to = computed(() => Math.min(rows.value.length, Math.ceil((top.value + height.value) / ROW) + 5));
const measure = new ResizeObserver(([now]) => (height.value = now.contentRect.height));
onMounted(() => measure.observe(list.value!));
onBeforeUnmount(() => measure.disconnect());

/** What was selected on the page is shown here, too. */
async function reveal() {
  const number = props.layers.findIndex((x) => x.at === props.chosen[0]);
  if (number < 0) return;
  let { depth } = props.layers[number];
  for (let i = number - 1; i >= 0 && depth > 0; i--) {
    if (props.layers[i].depth >= depth) continue;
    ({ depth } = props.layers[i]);
    if (folded.value.has(props.layers[i].at)) fold(props.layers[i].at, false);
  }
  await nextTick();
  const place = main.value * ROW;
  const e = list.value;
  if (e && (place < e.scrollTop || place + ROW > e.scrollTop + e.clientHeight)) e.scrollTop = place - e.clientHeight / 2;
}
watch(() => [props.chosen[0], props.layers], reveal, { immediate: true, flush: 'post' });

function press(e: KeyboardEvent) {
  const x = rows.value[main.value];
  const key = e.key.toLowerCase();
  const plain = !e.altKey && !e.ctrlKey && !e.metaKey;
  const go = (row: Layer | undefined) => {
    if (row && e.shiftKey && row !== x) emit('extend', row.at);
    else if (row) emit('select', row.at, false);
  };
  if (plain && key === 'arrowdown') go(rows.value[main.value + 1]);
  else if (plain && key === 'arrowup') go(rows.value[Math.max(0, main.value - 1)]);
  else if (plain && key === 'arrowright' && x) {
    if (folded.value.has(x.at)) fold(x.at, false);
    else if (x.inside) go(rows.value[main.value + 1]);
  } else if (plain && key === 'arrowleft' && x) {
    if (x.inside && !folded.value.has(x.at)) fold(x.at, true);
    else go(rows.value.slice(0, main.value).filter((y) => y.depth < x.depth).pop());
  } else if ((plain && ['delete', 'backspace', 'enter'].includes(key)) || (e.altKey && ['arrowup', 'arrowdown'].includes(key))) emit('key', { key, shift: e.shiftKey, alt: e.altKey, ctrl: false });
  else return;
  e.preventDefault();
  e.stopPropagation();
}

const mark = shallowRef<{ row: number; where: 'before' | 'into' | 'behind'; to: Spot } | null>(null);
function markAt(x: number, y: number, moved: Layer) {
  const box = list.value!.getBoundingClientRect();
  if (y < box.top + 20) list.value!.scrollTop -= 10;
  if (y > box.bottom - 20) list.value!.scrollTop += 10;
  const place = (y - all.value!.getBoundingClientRect().top) / ROW;
  const row = Math.floor(place);
  const over = rows.value[row];
  const start = rows.value.indexOf(moved);
  let end = start + 1;
  while (rows.value[end]?.depth > moved.depth) end++;
  if (!over || x < box.left || x > box.right || y < box.top || y > box.bottom || (row >= start && row < end)) return (mark.value = null);
  const part = place - row;
  if (part > 0.25 && part < 0.75 && props.places.takes(over.tag, moved.tag)) return (mark.value = { row, where: 'into', to: { into: over.at, before: null } });
  // Below an open one comes the first element in it.
  if (part < 0.5) return (mark.value = { row, where: 'before', to: { into: null, beside: over.at, before: over.at } });
  let next = props.layers.indexOf(over) + 1;
  while (props.layers[next]?.depth > over.depth) next++;
  const before = props.layers[next]?.depth === over.depth ? props.layers[next].at : null;
  mark.value = { row, where: 'behind', to: { into: null, beside: over.at, before } };
}
function pull(x: Layer): Pull {
  const off = () => (mark.value = null);
  return {
    over: (left, y) => markAt(left, y, x),
    drop: () => {
      if (mark.value) emit('move', x.at, mark.value.to);
      off();
    },
    off,
  };
}

defineExpose({
  /** The text changed. What is folded stays folded, also at another place. */
  moved(where: (at: number) => number, gone: (at: number) => boolean, moves: Moved[]) {
    folded.value = new Set([...folded.value].map((at) => (gone(at) ? followed(moves, at) : where(at))).filter((at) => at !== null));
  },
});
</script>

<style scoped>
.layers { height: 100%; overflow-y: auto; overflow-x: hidden; }
.all { position: relative; }
.layer { position: absolute; left: 0; right: 0; height: 26px; display: flex; align-items: center; gap: 4px; padding-right: 8px; font-size: 13px; white-space: nowrap; overflow: hidden; cursor: default; user-select: none; }
.layer:hover { background: rgba(var(--v-theme-on-surface), 0.06); }
.chosen, .chosen:hover { background: rgb(var(--v-theme-primary)); color: rgb(var(--v-theme-on-primary)); }
.chosen .muted { color: inherit; }
.into { outline: 2px dashed rgb(var(--v-theme-primary)); outline-offset: -2px; }
.line { position: absolute; right: 0; height: 2px; background: rgb(var(--v-theme-primary)); pointer-events: none; }
.fold { flex: none; width: 16px; height: 16px; display: grid; place-items: center; cursor: pointer; }
/* A flex item would shrink below its text. */
.name { flex: none; }
.says { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
</style>
