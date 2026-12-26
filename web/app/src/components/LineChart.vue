<template>
  <div
    ref="box" class="plot" role="slider" tabindex="0" :aria-label="label" aria-valuemin="0" :aria-valuemax="last" :aria-valuenow="at ?? last" :aria-valuetext="text(at ?? last)"
    @pointermove="point" @pointerdown="point" @pointerleave="at = null" @focus="focused" @blur="at = null" @keydown="move"
  >
    <svg v-if="d" :width="d.width" :height="d.height" aria-hidden="true">
      <g v-for="(level, i) in d.levels" :key="level.text">
        <line class="grid" :class="{ base: !i }" :x1="d.left" :x2="d.right" :y1="level.y" :y2="level.y" />
        <text class="level" :x="d.left - 8" :y="level.y + 4" text-anchor="end">{{ level.text }}</text>
      </g>
      <text v-for="tick in d.ticks" :key="tick.text" class="tick" :x="tick.x" :y="d.height - 6" text-anchor="middle">{{ tick.text }}</text>
      <line v-if="at !== null" class="cross" :x1="d.xs[at]" :x2="d.xs[at]" :y1="d.top" :y2="d.bottom" />
      <g v-for="line in d.lines" :key="line.key" :class="line.key">
        <path class="line" :d="line.path" />
        <line class="lead" :x1="line.x" :y1="line.y" :x2="line.label.x - 4" :y2="line.label.y" />
        <circle class="dot" :cx="line.x" :cy="line.y" r="4" />
        <circle v-if="at !== null" class="dot" :cx="d.xs[at]" :cy="d.y(lines[line.key][at])" r="4" />
        <text class="end" :x="line.label.x" :y="line.label.y + 4"><tspan class="value">{{ line.value }}</tspan> {{ line.name }}</text>
      </g>
    </svg>
    <div v-if="d && at !== null" role="tooltip" class="tip" :style="{ left: `${beside(d.xs[at], at)}px` }">
      <div class="muted">{{ x.say(at) }}</div>
      <div v-for="key in KEYS" :key="key"><i class="ax-key" :class="key" /><b>{{ number(lines[key][at]) }}</b> {{ KINDS[key].did }}</div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef } from 'vue';
import { type Axis, draw, KEYS, KINDS, type Lines, number, wide } from '@/util/chart';

const props = defineProps<{ x: Axis; lines: Lines; label: string }>();

const box = ref<HTMLElement>();
const width = shallowRef(0);
/** Texts are measured again when their font is there. */
const fonts = ref(0);
const watching = new ResizeObserver(([entry]) => { width.value = Math.floor(entry.contentRect.width); });
onMounted(() => {
  watching.observe(box.value!);
  void document.fonts.ready.then(() => fonts.value++);
});
onBeforeUnmount(() => watching.disconnect());
const d = computed(() => (void fonts.value, width.value > 100 ? draw(width.value, 230, props.x, props.lines) : null));

/** The point that somebody reads. */
const at = ref<number | null>(null);
const last = computed(() => props.x.points.length - 1);
/** The left end of what is said about a point: where it hides neither the point nor sticks out. */
function beside(x: number, i: number) {
  const room = Math.max(wide(props.x.say(i)), ...KEYS.map((key) => 24 + wide(`${number(props.lines[key][i])}  ${KINDS[key].did}`))) + 24;
  const left = x + 10 + room <= width.value ? x + 10 : x - 10 - room;
  return Math.max(0, Math.min(left, width.value - room));
}
const text = (i: number) => `${props.x.say(i)}: ${KEYS.map((key) => `${number(props.lines[key][i])} ${KINDS[key].did}`).join(', ')}`;

function point(e: PointerEvent) {
  if (!d.value) return;
  const x = e.clientX - box.value!.getBoundingClientRect().left;
  const near = d.value.xs.reduce((best, to, i, all) => (Math.abs(to - x) < Math.abs(all[best] - x) ? i : best), 0);
  at.value = near;
}
function focused() {
  if (box.value!.matches(':focus-visible')) at.value ??= last.value;
}
function move(e: KeyboardEvent) {
  const now = at.value ?? last.value;
  const to: Record<string, number | null> = {
    ArrowLeft: now - 1, ArrowDown: now - 1, ArrowRight: now + 1, ArrowUp: now + 1, PageDown: now - 10, PageUp: now + 10, Home: 0, End: last.value, Escape: null,
  };
  if (!(e.key in to)) return;
  e.preventDefault();
  const next = to[e.key];
  at.value = next === null ? null : Math.min(Math.max(next, 0), last.value);
}
</script>

<style scoped>
.plot { position: relative; min-height: 230px; touch-action: pan-y; }
.plot svg { display: block; font: 13px var(--ax-font); fill: rgb(var(--v-theme-on-surface)); }
.level, .tick { fill: rgba(var(--v-theme-on-surface), var(--v-medium-emphasis-opacity)); font-variant-numeric: tabular-nums; }
.grid { stroke: var(--ax-line); }
.base, .cross { stroke: rgba(var(--v-theme-on-surface), 0.6); }
.clicked { --is: var(--ax-clicked); }
.password { --is: var(--ax-password); }
.reported { --is: var(--ax-reported); }
.line { fill: none; stroke: var(--is); stroke-width: 2; stroke-linejoin: round; }
.lead { stroke: var(--is); }
.dot { fill: var(--is); stroke: rgb(var(--v-theme-surface)); stroke-width: 2; }
.value { font-weight: 600; }
.tip {
  position: absolute; top: 6px; padding: 6px 10px; pointer-events: none; white-space: nowrap; font-size: 13px;
  background: rgb(var(--v-theme-surface)); border: 1px solid rgb(var(--v-theme-on-surface));
}
</style>
