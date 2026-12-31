<template>
  <div class="style" role="group" aria-label="Style">
    <template v-if="!saysAll">
      <v-select label="Applies to" :model-value="keyOf(scope)" :items="kinds" density="compact" hide-details @update:model-value="(key: string) => (scope = kinds.find((k) => k.value === key)!.scope)" />
      <div class="when">
        <v-btn-toggle v-model="state" mandatory density="compact" variant="outlined" divided role="group" aria-label="State">
          <v-btn v-for="x in STATES" :key="x.value" :value="x.value" :aria-pressed="state === x.value" size="small" :title="x.about">{{ x.title }}</v-btn>
        </v-btn-toggle>
        <v-btn-toggle :model-value="phone" mandatory density="compact" variant="outlined" divided role="group" aria-label="Screens" @update:model-value="onPhones">
          <v-btn :value="false" :aria-pressed="!phone" size="small" title="On screens of every size">All</v-btn>
          <v-btn :value="true" :aria-pressed="phone" size="small" title="Only on screens up to 600 pixels">Phones</v-btn>
        </v-btn-toggle>
      </div>
    </template>
    <div class="row">
      <v-btn variant="outlined" size="small" prepend-icon="mdi-format-paint" @click="copyStyle">Copy style</v-btn>
      <v-btn variant="outlined" size="small" :disabled="!copied || copied.by !== auth.user?.id" @click="pasteStyle">Paste style</v-btn>
    </div>

    <!-- A picture has no text. The code is drawn in its colour. -->
    <div v-if="isCode" class="code"><look-colour label="Colour of the code" property="color" @change="(value) => set({ color: value })" /></div>
    <details v-if="!isPicture" :open="isOpen('text')">
      <summary @click.prevent="open.text = !isOpen('text')">Text</summary>
      <div class="fields">
        <look-field class="wide" label="Font" property="font-family" :items="fonts" :value="fontOf(own('font-family'))" @change="(value) => set({ 'font-family': value })" />
        <look-field label="Text size" property="font-size" @change="(value) => set({ 'font-size': value })" />
        <look-field label="Weight" property="font-weight" :items="WEIGHTS" :value="WEIGHT_WORDS[own('font-weight')]" @change="(value) => set({ 'font-weight': value })" />
        <look-field label="Line height" property="line-height" plain @change="(value) => set({ 'line-height': value })" />
        <look-field v-if="!onPaper" label="Letters apart" property="letter-spacing" @change="(value) => set({ 'letter-spacing': value })" />
        <look-field label="Align" property="text-align" :items="ALIGN" @change="(value) => set({ 'text-align': value })" />
        <look-colour label="Text colour" property="color" @change="(value) => set({ color: value })" />
      </div>
    </details>

    <details :open="isOpen('background')">
      <summary @click.prevent="open.background = !isOpen('background')">Background</summary>
      <div class="fields">
        <look-colour label="Background" property="background-color" @change="background" />
        <template v-if="!saysAll">
          <look-colour label="Second colour" property="background-image" :value="gradient?.to ?? ''" @change="(to) => over({ to })" />
          <look-field v-if="gradient" label="Goes over" property="background-image" :items="WAYS" :value="gradient.way" @change="(way) => over({ way: way || WAYS[0].value })" />
          <look-field class="wide" label="Picture behind it" property="background-image" :items="pictures" :value="picture" @change="behind" />
          <look-field v-if="picture" label="Picture size" property="background-size" :items="FILLS" @change="(value) => set({ 'background-size': value })" />
        </template>
      </div>
    </details>

    <details :open="isOpen('space')">
      <summary @click.prevent="open.space = !isOpen('space')">Space and size</summary>
      <div class="fields">
        <look-sides label="Space inside" property="padding" what="side" :parts="sides('padding')" />
        <look-sides label="Space around" property="margin" what="side" :parts="sides('margin')" />
        <look-field label="Width" property="width" @change="(value) => set({ width: value })" />
        <look-field v-if="!onPaper || ['div', 'tr', 'a'].includes(chosen[0].tag)" label="Height" property="height" @change="(value) => set({ height: value })" />
        <look-field v-if="!onPaper" label="At most this wide" property="max-width" @change="(value) => set({ 'max-width': value })" />
      </div>
    </details>

    <details :open="isOpen('border')">
      <summary @click.prevent="open.border = !isOpen('border')">Border and corners</summary>
      <div class="fields">
        <v-select v-model="side" label="Side" :items="BORDERS" density="compact" hide-details />
        <look-field label="Border width" :property="border('width')" @change="(value) => line({ width: value })" />
        <look-field label="Border kind" :property="border('style')" :items="LINES" @change="(value) => line({ style: value })" />
        <look-colour label="Border colour" :property="border('color')" @change="(value) => line({ color: value })" />
        <look-field v-if="onPaper && kind !== 'docx' && kind !== 'xlsx'" label="Corners" property="border-radius" @change="(value) => set({ 'border-radius': value })" />
        <look-sides v-if="!onPaper" label="Corners" property="border-radius" what="corner" :parts="CORNERS" />
      </div>
    </details>

    <details v-if="!saysAll" :open="isOpen('shadow')">
      <summary @click.prevent="open.shadow = !isOpen('shadow')">Shadow</summary>
      <div class="fields"><look-field class="wide" label="Shadow" property="box-shadow" :items="SHADOWS" :value="shadow" @change="(value) => set({ 'box-shadow': value })" /></div>
    </details>

    <details v-if="onPaper && isRow(chosen[0].attributes.style ?? '')" open>
      <summary>Columns</summary>
      <div class="fields">
        <look-field label="Space between" property="gap" @change="(value) => set({ gap: value })" />
        <look-field label="Up and down" property="align-items" :items="UPRIGHT" @change="(value) => set({ 'align-items': value })" />
      </div>
    </details>

    <details v-if="!saysAll" :open="isOpen('arrangement')">
      <summary @click.prevent="open.arrangement = !isOpen('arrangement')">Arrangement</summary>
      <div class="fields">
        <look-field class="wide" label="What stands in it" property="display" :items="DISPLAYS" @change="arrange" />
        <template v-if="display === 'flex' || display === 'grid'">
          <look-field v-if="display === 'grid'" label="Columns" property="grid-template-columns" :check="COUNT" plain :value="columns" hint="1" @change="(n) => set({ 'grid-template-columns': n && `repeat(${n}, minmax(0, 1fr))` })" />
          <look-field label="Space between" property="gap" @change="(value) => set({ gap: value })" />
          <look-field label="Up and down" property="align-items" :items="UPRIGHT" @change="(value) => set({ 'align-items': value })" />
          <look-field label="From left to right" property="justify-content" :items="ACROSS" @change="(value) => set({ 'justify-content': value })" />
        </template>
        <look-field v-if="['flex', 'grid', 'inline-flex', 'inline-grid'].includes(seen('around')) || own('order')" label="Order" property="order" plain @change="(value) => set({ order: value })" />
      </div>
    </details>
  </div>
</template>

<script setup lang="ts">
// How the selected elements look: they alone or all of their kind, in each state and on phones.
import { computed, onBeforeUnmount, provide, watch } from 'vue';
import { LOOK, SIDES, type Styles } from '@/composables/look';
import { useAuthStore } from '@/stores/auth';
import { addressIn, fileAt } from '@/editor/addresses';
import { declared, Looks, together, valueIn, without, type Winner } from '@/editor/cascade';
import { stateOf, type State } from '@/editor/selectors';
import { restyle, SMALL, targets, WIDE, shows, sheetsOf, type Files, type Restyled, type Scope } from '@/editor/sheets';
import { fontsOf } from '@/editor/palette';
import { inline } from '@/editor/styles';
import type { Found, Source } from '@/editor/source';
import type { AttachmentKind, StageFile } from '@/api/types';
import { isRow } from '@/editor/place';
import { nameOf, type Noun } from '@/util/element';
import { colourOf, COMPANY, fontChoices, FONTS, PAPER_FONTS, solidColour, type Choice } from '@/util/look';
import { isQrCode } from '@/util/scenario';
import LookColour from '@/components/LookColour.vue';
import LookField from '@/components/LookField.vue';
import LookSides from '@/components/LookSides.vue';

const props = defineProps<{
  chosen: Found[];
  source: Source;
  /** The texts of its files with styles. */
  texts: Files;
  files: StageFile[];
  computedLook: Record<string, string>;
  /** The company's colour. */
  company: string;
  /** Changes when somebody selects something else. */
  turn: number;
  refused: number;
  noun: Noun;
  /** Of an attachment. */
  kind?: AttachmentKind;
}>();
const emit = defineEmits<{
  restyle: [change: (html: string, texts: Files, places: number[]) => Restyled | null];
  /** The declarations that show the selected elements in the chosen state. */
  pretend: [css: string];
  /** Something that can only be changed there. */
  code: [path: string | null, at: number];
}>();
const auth = useAuthStore();
/** There are no rules: each element says itself how it looks. */
const saysAll = computed(() => props.noun !== 'page');
const onPaper = computed(() => props.noun === 'attachment');
const isPicture = computed(() => onPaper.value && props.chosen.every((f) => f.tag === 'img'));
const isCode = computed(() => isPicture.value && props.chosen.every((f) => isQrCode(f.attributes.src ?? '')));

// ---- what is changed ----

const ONE: Scope = { selector: null, media: null };
const LOOK_NAME = /^\.look-\d+$/;
const STATES: { value: State; title: string; about: string }[] = [
  { value: 'normal', title: 'Normal', about: 'How it looks usually' },
  { value: 'hover', title: 'Hover', about: 'While the mouse is over it' },
  { value: 'focus', title: 'Focus', about: 'While somebody types in it or goes there with the keyboard' },
];
const scope = ref<Scope>(ONE);
const state = ref<State>('normal');
/** Mail programs know nothing but how an element looks usually. */
const when = computed(() => (saysAll.value ? { state: 'normal' as const, phone: false } : { state: state.value, phone: phone.value }));
watch(() => props.turn, () => ([scope.value, state.value] = [ONE, 'normal']));
function onPhones(on: boolean) {
  if (on === phone.value) return;
  phone.value = on;
  if (on) {
    before = pageWidth.value;
    if (pageWidth.value > 600) pageWidth.value = SMALL;
  } else pageWidth.value = before;
}
// Whoever makes the page wide again looks at all screens.
watch(pageWidth, (now) => now > 600 && (phone.value = false), { immediate: true });

const looks = computed(() => new Looks(props.source, props.texts));
const main = computed(() => props.chosen[0]);
const keyOf = ({ selector, media }: Scope) => `${selector ?? ''}\n${media ?? ''}`;
const kinds = computed(() => {
  const several = props.chosen.length;
  const own = { value: keyOf(ONE), scope: ONE, title: several > 1 ? `Only these ${several}` : 'Only this one' };
  const known = looks.value.kinds(props.chosen);
  // Its last rule may be gone, and it can still be written again.
  const now = scope.value;
  if (now.selector !== null && !known.some((k) => keyOf(k.scope) === keyOf(now))) known.push({ scope: now, count: looks.value.count(now.selector), rule: true });
  const all = known.map(({ scope, count, rule }) => {
    const { selector, media } = scope as { selector: string; media: string | null };
    const name = selector === '*' ? 'Every element (*)' : rule ? `${selector}${media ? ` where ${media}` : ''}` : selector.startsWith('.') ? `All with “${selector.slice(1).replace(/\\/g, '')}”` : `Every ${nameOf(main.value)} (${selector})`;
    return { value: keyOf(scope), scope, title: `${name} · ${count}` };
  });
  return [own, ...all];
});

const said = computed(() => props.chosen.map((f) => together(looks.value.said(f.at, scope.value, when.value).list)));
const values = (property: string) => new Set(said.value.map((s) => valueIn(s, property)));
const differ = (property: string) => values(property).size > 1;
const own = (property: string) => (differ(property) ? '' : ([...values(property)][0] ?? ''));
const seen = (property: string) => props.computedLook[property] ?? '';
function set(styles: Styles) {
  const now = Object.fromEntries(Object.entries(styles).map(([name, value]) => [name, value || null]));
  const [to, how] = [scope.value, when.value];
  emit('restyle', (html, texts, places) => restyle(html, texts, places, to, [{ when: how, styles: now }], without));
}
function beaten(property: string) {
  const more = looks.value.beats(main.value.at, scope.value, when.value, property);
  if (!more) return null;
  const { by } = more;
  const selector = by?.rule.selector.replace(/\s+/g, ' ') ?? '';
  return { title: by ? `“${selector.length > 40 ? `${selector.slice(0, 40)}…` : selector}” counts more` : 'Its own style counts more', go: () => goTo(more) };
}
/** To what counts more. */
function goTo({ by, state: its }: Winner) {
  if (!by) return onPhones(false), ([scope.value, state.value] = [ONE, 'normal']);
  const { rule, sheet } = by;
  const own = LOOK_NAME.test(stateOf(rule.selector).base);
  const kind = own ? ONE : looks.value.kindOf(by);
  if (!kind) return emit('code', sheet.path, sheet.from + rule.from);
  onPhones(!shows(sheet, rule, WIDE));
  [scope.value, state.value] = [kind, its];
}
/** A file does not know the company. */
const inFile = computed(() => scope.value.selector !== null && targets(sheetsOf(props.source, props.texts).sheets, scope.value, when.value).some((t) => t.sheet.path !== null));
const company = computed(() => (inFile.value ? null : props.company));
/** Paper is measured in millimetres, and what stands on it in points. */
const unit = (property: string) => (!onPaper.value ? 'px' : property === 'font-size' || property === 'line-height' || /^border-.*width$/.test(property) ? 'pt' : 'mm');
provide(LOOK, { own, differ, seen, beaten, set, company, unit, again: computed(() => `${props.turn} ${props.refused}`) });

// ---- the state is shown on the page ----

const pretended = computed(() => {
  if (state.value === 'normal' || !main.value) return '';
  const now = declared([...looks.value.winners(main.value.at, when.value)].filter(([, w]) => w.state === state.value)).filter(({ value }) => !value.includes('url('));
  return now.map(({ name, value }) => `${name}: ${value.replaceAll(COMPANY, props.company)} !important`).join('; ');
});
watch(pretended, (css) => emit('pretend', css), { immediate: true });
onBeforeUnmount(() => emit('pretend', ''));

// ---- fields ----

const open = OPEN;
const RARE: Partial<Record<keyof typeof OPEN, string[]>> = { border: ['border-style', 'border-radius', ...SIDES.map((s) => `border-${s}-style`)], shadow: ['box-shadow'], arrangement: ['display', 'order'] };
/** What is needed less often is open when something is said there. */
const isOpen = (name: keyof typeof OPEN) => open[name] ?? RARE[name]?.some(own) ?? true;
const sides = (of: string) => SIDES.map((title) => ({ property: `${of}-${title}`, title }));
const CORNERS = [['top-left', 'upper left'], ['top-right', 'upper right'], ['bottom-right', 'lower right'], ['bottom-left', 'lower left']].map(([at, title]) => ({ property: `border-${at}-radius`, title }));
const EVERY_WEIGHT = [['300', 'Light'], ['400', 'Normal'], ['500', 'Medium'], ['600', 'Half bold'], ['700', 'Bold'], ['900', 'Black']].map(([value, title]) => ({ value, title }));
const WEIGHTS = computed(() => (onPaper.value ? EVERY_WEIGHT.filter((x) => ['400', '700'].includes(x.value)) : EVERY_WEIGHT));
const WEIGHT_WORDS: Record<string, string | undefined> = { normal: '400', bold: '700' };
const ALIGN = [['left', 'Left'], ['center', 'Centre'], ['right', 'Right'], ['justify', 'Both sides']].map(([value, title]) => ({ value, title }));
const UPRIGHT = [['stretch', 'As high as the row'], ['flex-start', 'Top'], ['center', 'Middle'], ['flex-end', 'Bottom']].map(([value, title]) => ({ value, title }));
const ACROSS = [['flex-start', 'Left'], ['center', 'Centre'], ['flex-end', 'Right'], ['space-between', 'Space between them']].map(([value, title]) => ({ value, title }));
const COUNT = { fits: /^([1-9]|1[0-2])$/, hint: 'Write a whole number from 1 to 12.' };
const DISPLAYS = [['block', 'Below each other'], ['flex', 'Side by side'], ['grid', 'In columns'], ['none', 'Hidden']].map(([value, title]) => ({ value, title }));
const LINES = [['none', 'None'], ['solid', 'Line'], ['dashed', 'Dashes'], ['dotted', 'Dots'], ['double', 'Two lines']].map(([value, title]) => ({ value, title }));
const FILLS = [['cover', 'Fills it'], ['contain', 'Shown whole'], ['auto', 'As large as it is']].map(([value, title]) => ({ value, title }));
const WAYS = [['to bottom', 'Downwards'], ['to right', 'To the right'], ['to bottom right', 'To the lower right'], ['to top right', 'To the upper right']].map(([value, title]) => ({ value, title }));
const SHADOWS: Choice[] = [
  { value: 'none', title: 'None' },
  { value: '0 1px 3px rgba(0, 0, 0, 0.2)', title: 'Soft' },
  { value: '0 4px 12px rgba(0, 0, 0, 0.2)', title: 'Medium' },
  { value: '0 10px 30px rgba(0, 0, 0, 0.3)', title: 'Strong' },
];
const BORDERS = [{ value: '', title: 'All sides' }, ...SIDES.map((value) => ({ value, title: value[0].toUpperCase() + value.slice(1) }))];

/** The browser writes them in its own way. */
const asRead = (property: string, value: string) => valueIn(together([{ name: property, value, important: false }]), property);
const choiceOf = (property: string, list: Choice[]) => list.find((x) => asRead(property, x.value) === own(property))?.value;
const fontOf = (now: string) => choiceOf('font-family', fonts.value) ?? now;
const shadow = computed(() => choiceOf('box-shadow', SHADOWS));
const fonts = computed(() => fontChoices(fontsOf(props.source.html, props.texts).map((f) => f.font), onPaper.value ? PAPER_FONTS : FONTS));

const side = ref('');
const border = (what: string) => `border-${side.value && `${side.value}-`}${what}`;
/** A line is seen only when it has a kind. */
function line(now: Styles) {
  const styles = Object.fromEntries(Object.entries(now).map(([what, value]) => [border(what), value]));
  const none = seen(border('style')).split(' ').every((x) => x === 'none');
  set(none && Object.values(now).some(Boolean) && !('style' in now) ? { ...styles, [border('style')]: 'solid' } : styles);
}

const GRADIENT = /^linear-gradient\((?:(to [a-z ]+), )?((?:rgba?\([^()]*\)|#[\da-f]+|\{\{[^{}]*\}\}|[a-z]+)), ((?:rgba?\([^()]*\)|#[\da-f]+|\{\{[^{}]*\}\}|[a-z]+))\)$/i;
const gradient = computed(() => {
  const [all, way, from, to] = GRADIENT.exec(own('background-image')) ?? [];
  return all ? { way: way ?? WAYS[0].value, from, to } : null;
});
const written = (colour: string) => (colourOf(colour) === COMPANY ? COMPANY : (colourOf(colour)?.slice(0, 7) ?? colour));
/** From the background colour to a second one. */
function over(now: { from?: string; to?: string; way?: string }) {
  const { way, from, to } = { way: WAYS[0].value, from: own('background-color') || solidColour(seen('background-color'), '') || '#ffffff', to: '', ...gradient.value, ...now };
  set({ 'background-image': to ? `linear-gradient(${way}, ${written(from)}, ${written(to)})` : '', ...(now.from === undefined ? {} : { 'background-color': now.from }) });
}
function background(colour: string) {
  if (gradient.value && colour) over({ from: colour });
  else set({ 'background-color': colour });
}
const pictures = computed(() => props.files.filter((f) => f.content_type.startsWith('image/')).map((f) => ({ value: f.path, title: f.path })));
const picture = computed(() => {
  const [, address] = /^url\("?(.*?)"?\)$/.exec(own('background-image')) ?? [];
  return address === undefined ? '' : (fileAt(address) ?? address);
});
function behind(path: string) {
  set(path ? { 'background-image': `url(${addressIn(path).replace(/[()]/g, (c) => `%${c.charCodeAt(0).toString(16)}`)})`, 'background-size': 'cover', 'background-position': 'center' } : { 'background-image': '', 'background-size': '', 'background-position': '' });
}

const display = computed(() => own('display') || (scope.value.selector === null ? seen('display') : ''));
const columns = computed(() => /^repeat\((\d+),/.exec(own('grid-template-columns'))?.[1] ?? '');
function arrange(value: string) {
  const grid = value === 'grid' && !own('grid-template-columns');
  set({ display: value, ...(grid ? { 'grid-template-columns': 'repeat(2, minmax(0, 1fr))' } : value !== 'grid' && columns.value ? { 'grid-template-columns': '' } : {}) });
}

// ---- the look of one element for others ----

/** Not how large it is and where it stands. */
const COPIED = /^(color|font-|line-height|letter-spacing|text-|background-|padding-|border-|box-shadow|opacity)/;
function copyStyle() {
  const of = ({ state, phone }: { state: State; phone: boolean }) => {
    const now = [...looks.value.winners(main.value.at, { state, phone })].filter(([name, w]) => COPIED.test(name) && w.state === state && (!phone || (w.by && !shows(w.by.sheet, w.by.rule, WIDE))));
    const all = declared(now);
    // Values that nobody can take apart stand first: what is said about a part of them counts more.
    const wholes = new Set(now.flatMap(([, { whole }]) => (whole ? [whole.name] : [])));
    const { cssText } = together(all.filter((d) => !wholes.has(d.name)));
    return Object.fromEntries([...all.filter((d) => wholes.has(d.name)).map((d) => [d.name, d.value]), ...inline(cssText).map((d) => [d.name, valueIn(together([d]), d.name)])]);
  };
  const all = saysAll.value ? [{ state: 'normal' as const, phone: false }] : [...STATES.map((s) => ({ state: s.value, phone: false })), { state: 'normal' as const, phone: true }];
  copied.value = { by: auth.user?.id, looks: all.map((when) => ({ when, styles: of(when) })).filter((x) => Object.keys(x.styles).length) };
}
function pasteStyle() {
  const looks = (copied.value?.looks ?? []).filter((x) => !saysAll.value || (x.when.state === 'normal' && !x.when.phone));
  if (looks.length) emit('restyle', (html, texts, places) => restyle(html, texts, places, ONE, looks, without));
}
</script>

<script lang="ts">
import { reactive, ref, shallowRef } from 'vue';
import { pageWidth, WIDTHS } from '@/composables/width';
import type { Look } from '@/editor/sheets';

/** Which groups are open stays while the web interface is open. */
const OPEN = reactive<Record<'text' | 'background' | 'space' | 'border' | 'shadow' | 'arrangement', boolean | null>>({ text: null, background: null, space: null, border: null, shadow: null, arrangement: null });
/** Whether only phones are changed, and how wide the page was before. */
const phone = ref(false);
let before = WIDTHS[0].width;
/** Not for somebody else who signs in. */
const copied = shallowRef<{ by: string | undefined; looks: Look[] } | null>(null);
</script>

<style scoped>
.style { display: grid; gap: 12px; margin-top: 14px; }
.code { border-top: 1px solid var(--ax-line); padding-top: 8px; }
.when, .row { display: flex; flex-wrap: wrap; gap: 6px 10px; }
.fields { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); align-items: start; gap: 12px 10px; padding: 12px 0 6px; }
.wide { grid-column: 1 / -1; }
details { border-top: 1px solid var(--ax-line); padding-top: 8px; }
summary { cursor: pointer; font-weight: 600; font-size: 13px; }
</style>
