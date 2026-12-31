<template>
  <div ref="room" class="page-frame">
    <div class="sheet" :style="{ width: `${wide * scale}px` }">
      <div class="clip"><iframe
        ref="frame"
        :class="{ passes: pulled.held }"
        :src="scripts ? '/frame?scripts=1' : '/frame'"
        sandbox="allow-scripts allow-forms"
        :title="title ?? 'The page as people see it'"
        :style="{ width: `${wide}px`, height: `${size.height / scale}px`, transform: scale === 1 ? undefined : `scale(${scale})` }"
      /></div>
      <slot :scale="scale" :width="wide * scale" :height="size.height" />
    </div>
  </div>
</template>

<script setup lang="ts">
// Shows a page that somebody else wrote. The frame has no access to SIPHON; both sides only send
// each other messages.
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue';
import { pulled } from '@/composables/pull';
import { WEB, type Places } from '@/editor/html';
import { fontsForPaper } from '@/util/fonts';
import { LOOKS } from '@/util/look';
import type { Spot } from '@/editor/source';
import type { Typed, Word } from '@/editor/words';

/** What somebody typed on the page: the element, and what stands in each one that it became. `href`: it is a link itself, and leads there now. */
export type OnPage = { at: number; parts: Word[][]; href?: string | null };
/** Where an element is on its page of paper, and how large that is, in millimetres. */
export type Stands = { at: number; left: number; top: number; width: number; height: number; page: { width: number; height: number; margin: number } };
/** Elements that somebody moved on paper, all to this page. */
export type Carried = { into: number; all: { at: number; left: number; top: number }[] };
/** What the words at the cursor are. `link`: they are one, and lead to `href`. `words`: some are selected that could become one. */
export type Marks = { b: boolean; i: boolean; u: boolean; link: boolean; href: string | null; words: boolean };
export type Box = [left: number, top: number, width: number, height: number];
export type Key = { key: string; shift: boolean; alt: boolean; ctrl: boolean };
type ToFrame =
  | { type: Typed & { all?: boolean; x?: number; y?: number } }
  | { stop: true }
  /** What was typed until now is in the text. Typing goes on. */
  | { taken: true }
  /** Typing goes on where the cursor was. */
  | { goOn: true }
  | { mark: 'b' | 'i' | 'u' | 'a'; href?: string }
  | { over: { x: number; y: number; at?: number[]; tag?: string; done?: boolean } | null }
  | { click: { x: number; y: number; add: boolean } };

const props = defineProps<{
  html: string;
  title?: string;
  /** For Design: the selected elements, by their places in the text. */
  pick?: number[];
  /** For Design: the declarations with which the selected elements look as in a state. */
  state?: string;
  /** It is only looked at: links and fields do nothing. */
  still?: boolean;
  /** The scripts of the page may run. */
  scripts?: boolean;
  /** As wide as this, and made smaller if there is less room. Otherwise it takes all the room. */
  width?: number;
  /** It takes all the room, but at least this much, and is made smaller if there is less. */
  least?: number;
  /** For Design: what can stand in what. */
  places?: Places;
  /** It shows a file: each section is a page. */
  paper?: boolean;
}>();
const emit = defineEmits<{
  picked: [at: number, add: boolean];
  look: [look: Record<string, string>];
  key: [key: Key];
  sent: [answers: [string, string][]];
  /** Somebody wants to type here. */
  type: [at: number, x: number, y: number];
  /** Somebody types, or no longer does. */
  writes: [on: boolean];
  typing: [now: OnPage];
  marks: [marks: Marks];
  /** Something is dragged on the page. */
  busy: [on: boolean];
  /** Without elements it is what came from beside the page. */
  drop: [at: number[], to: Spot];
  sized: [at: number, size: { width?: number; height?: number }];
  moved: [to: Carried];
  /** Where the selected element is on paper. */
  stands: [where: Stands | null];
  /** Where the selected elements are. */
  box: [box: Box | null];
}>();
const frame = ref<HTMLIFrameElement>();
const room = ref<HTMLElement>();
let ready = false;
/** Counts the pages that were shown: what is about an earlier one comes too late. */
let page = 0;

const size = reactive({ width: 0, height: 0 });
/** With a little less room than wanted it is a little narrower: made smaller, its text would only be less sharp. */
const wide = computed(() => (props.least ? Math.max(size.width, props.least) : props.width && (size.width < props.width * 0.9 || size.width > props.width) ? props.width : size.width));
const scale = computed(() => (size.width ? Math.min(1, size.width / wide.value) : 1));
const measure = new ResizeObserver(([now]) => Object.assign(size, { width: now.contentRect.width, height: now.contentRect.height }));

function tell(message: object) {
  // A frame without rights has no address that could be named here.
  if (ready) frame.value?.contentWindow?.postMessage(message, '*');
}
const picked = () => (props.pick === undefined ? {} : { state: props.state ?? '', pick: [...props.pick] });
function show() {
  page++;
  write();
}
/** Its places are the same as before, so what the page told just before still counts. */
function write() {
  const mode = props.pick ? 'design' : props.still ? 'look' : 'preview';
  const { takesIn, homes } = props.places ?? WEB;
  tell({ show: props.html, page, mode, rules: { takesIn, homes, looks: [...LOOKS], paper: props.paper ?? false }, ...picked() });
}
const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null;
const isNumber = (x: unknown): x is number => typeof x === 'number' && Number.isFinite(x);
const isStands = (x: unknown): x is Stands => isRecord(x) && [x.at, x.left, x.top, x.width, x.height].every(isNumber) && isRecord(x.page) && [x.page.width, x.page.height, x.page.margin].every(isNumber);
function listen(e: MessageEvent) {
  if (!frame.value || e.source !== frame.value.contentWindow || typeof e.data !== 'object' || !e.data) return;
  const { data } = e;
  if (data.ready) {
    ready = true;
    if (props.paper) void fontsForPaper().then((fonts) => fonts.length && tell({ fonts }));
    return show();
  }
  // It is meant for whatever is there by now.
  if (typeof data.key === 'string') return emit('key', { key: data.key, shift: !!data.shift, alt: !!data.alt, ctrl: !!data.ctrl });
  if (data.page !== page) return;
  if (isNumber(data.picked)) emit('picked', data.picked, !!data.add);
  else if (isRecord(data.look)) emit('look', Object.fromEntries(Object.entries(data.look).filter((x): x is [string, string] => typeof x[1] === 'string')));
  else if (Array.isArray(data.sent)) emit('sent', data.sent);
  else if (isRecord(data.typing)) emit('typing', data.typing as OnPage);
  else if (typeof data.writes === 'boolean') emit('writes', data.writes);
  else if (isRecord(data.marks)) {
    const { b, i, u, link, href, words } = data.marks;
    emit('marks', { b: !!b, i: !!i, u: !!u, link: !!link, href: typeof href === 'string' ? href : null, words: !!words });
  }
  else if (typeof data.busy === 'boolean') emit('busy', data.busy);
  else if (data.type && isNumber(data.type.at)) emit('type', data.type.at, Number(data.type.x), Number(data.type.y));
  else if (data.drop && Array.isArray(data.drop.at)) emit('drop', data.drop.at.filter(isNumber), data.drop);
  else if (data.sized && isNumber(data.sized.at)) emit('sized', data.sized.at, data.sized);
  else if (isRecord(data.moved) && isNumber(data.moved.into) && Array.isArray(data.moved.all)) emit('moved', { into: data.moved.into, all: data.moved.all.filter((x: unknown) => isRecord(x) && [x.at, x.left, x.top].every(isNumber)) });
  else if ('stands' in data) emit('stands', isStands(data.stands) ? data.stands : null);
  else if ('box' in data) emit('box', Array.isArray(data.box) && data.box.length === 4 && data.box.every(isNumber) ? data.box : null);
}
watch([() => props.html, () => props.still, () => props.pick, () => props.state], ([html, still], [before, was]) => (html === before && still === was ? tell(picked()) : show()));
onMounted(() => {
  window.addEventListener('message', listen);
  measure.observe(room.value!);
});
onBeforeUnmount(() => {
  window.removeEventListener('message', listen);
  measure.disconnect();
});

defineExpose({
  send(message: ToFrame) {
    // Whoever types there types with the keyboard.
    if ('type' in message || 'mark' in message || 'goOn' in message || 'taken' in message) frame.value?.focus();
    tell(message);
  },
  /** Shows the same page once more, as it is written. */
  again: write,
  /** A place on the screen as one on the page, also outside of it. */
  onPage(x: number, y: number) {
    const { left, top } = frame.value!.getBoundingClientRect();
    return { x: (x - left) / scale.value, y: (y - top) / scale.value };
  },
});
</script>

<style scoped>
.page-frame { flex: 1; align-self: stretch; min-width: 0; min-height: 0; }
.clip { height: 100%; overflow: hidden; }
.sheet { position: relative; height: 100%; margin: 0 auto; }
iframe { display: block; border: 0; background: #fff; color-scheme: light; transform-origin: 0 0; }
.passes { pointer-events: none; }
</style>
