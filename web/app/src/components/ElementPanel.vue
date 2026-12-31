<template>
  <section ref="panel" class="part" aria-labelledby="selected">
    <h2 id="selected" class="ax-h3">{{ !found ? `Change the ${noun}` : `Selected: ${count > 1 ? `${count} elements` : nameOf(found, noun)}` }}</h2>
    <v-tabs v-model="tab" grow density="compact" aria-label="What to change">
      <v-tab value="element">Element</v-tab>
      <v-tab value="style">Style</v-tab>
      <v-tab value="page">{{ noun === 'email' ? 'Email' : 'Page' }}</v-tab>
    </v-tabs>
    <div v-if="tab !== 'element' && unreadable.length" class="help">
      <p v-for="path in unreadable" :key="path" class="wrap">{{ path }} cannot be read, so what it says is not known here.</p>
      <v-btn variant="outlined" size="small" @click="emit('retry')">Try again</v-btn>
    </div>
    <p v-if="tab !== 'element' && waiting" class="muted help" role="status">Reading the styles of this page …</p>
    <template v-else-if="tab === 'page'">
      <paper-form v-if="about" :paper="about.paper" @change="(change) => emit('paper', change)" />
      <page-style :html="source.html" :texts="texts" :company="company" :noun="noun" @change="(change) => emit('everywhere', change)" />
    </template>
    <style-panel
      v-else-if="tab === 'style' && found && visible"
      :chosen="chosen"
      :source="source"
      :texts="texts"
      :files="files"
      :computed-look="computedLook"
      :company="company"
      :turn="turn"
      :refused="refused"
      :noun="noun"
      :kind="about?.kind"
      @restyle="(change) => emit('restyle', change)"
      @pretend="(css) => emit('pretend', css)"
      @code="(path, at) => emit('code', path, at)"
    />
    <p v-else-if="tab === 'style' && found" class="muted help">Nobody sees this element.</p>
    <template v-else-if="tab === 'element' && found">
      <p v-if="count > 1" class="muted help">Their look is changed under Style. Select one of them to change what stands in it.</p>
      <template v-else>
      <nav aria-label="Path" class="path">
        <span v-if="path.length > NEAR" class="muted">… › </span>
        <template v-for="(x, i) in path.slice(-NEAR)" :key="x.at">
          <span v-if="i" aria-hidden="true"> › </span>
          <b v-if="x.at === found.at">{{ x.tag }}</b>
          <button v-else type="button" class="link" @click="emit('select', x.at)">{{ x.tag }}</button>
        </template>
      </nav>
      <div class="row">
        <v-btn v-for="x in steps" :key="x.title" variant="outlined" size="small" :disabled="x.at === null" @click="x.at !== null && emit('select', x.at)">{{ x.title }}</v-btn>
      </div>
      <div :key="`${found.at} ${again}`" class="fields">
        <v-textarea
          v-for="(text, i) in found.texts"
          :key="i"
          :label="found.texts.length > 1 ? `Text ${i + 1}` : 'Text'"
          :model-value="text"
          v-bind="look"
          rows="1"
          max-rows="8"
          auto-grow
          @change="(e: Event) => setText(typed(e), i)"
        />
        <v-text-field v-if="found.tag === 'input' && nameOf(found) === 'button'" label="Text" :model-value="found.attributes.value" v-bind="look" @change="(e: Event) => set('value', typed(e))" />
        <v-text-field v-if="found.tag === 'a'" label="Leads to" :model-value="found.attributes.href" v-bind="look" @change="(e: Event) => set('href', typed(e) || null)" />
        <v-btn v-if="noun !== 'page' && found.tag === 'a' && !isCampaign(found.attributes.href ?? '')" variant="outlined" size="small" class="align-self-start" @click="set('href', '{{ link }}')">Lead to the campaign</v-btn>
        <v-checkbox v-if="about && found.tag === 'a'" label="Looks like a button" :model-value="isButton(found)" density="compact" hide-details @update:model-value="(on: unknown) => act(asButton(!!on))" />
        <template v-if="found.tag === 'img'">
          <v-select label="Picture" :model-value="found.attributes.src" :items="pictures" v-bind="look" @update:model-value="(path: string) => set('src', path)" />
          <file-button label="New picture" button-text="Upload a picture" accept="image/*" size="small" :disabled="busy" @file="upload" />
          <v-text-field label="Description" :model-value="found.attributes.alt" v-bind="look" @change="(e: Event) => set('alt', typed(e))" />
          <template v-if="about">
            <v-text-field label="Leads to" :model-value="around?.attributes.href" placeholder="Nowhere" v-bind="look" @change="(e: Event) => act(leadTo(typed(e).trim() || null))" />
            <v-btn v-if="!isCampaign(around?.attributes.href ?? '')" variant="outlined" size="small" class="align-self-start" @click="act(leadTo('{{ link }}'))">Lead to the campaign</v-btn>
          </template>
        </template>
        <template v-if="isField(found)">
          <v-text-field label="Name" :model-value="found.attributes.name" v-bind="look" maxlength="100" @change="rename" />
          <v-select v-if="found.tag === 'input'" label="Kind" :model-value="kindOf(found)" :items="KINDS" v-bind="look" @update:model-value="(kind: string) => set('type', kind)" />
          <v-text-field v-if="isChoice(found)" label="Answer" :model-value="found.attributes.value" v-bind="look" @change="(e: Event) => set('value', typed(e))" />
          <v-text-field v-else-if="found.tag !== 'select'" label="Hint in the empty field" :model-value="found.attributes.placeholder" v-bind="look" @change="(e: Event) => set('placeholder', typed(e) || null)" />
          <v-select v-if="field" label="What happens with it" :model-value="field.handling" :items="handlings([field])" v-bind="look" @update:model-value="(handling: Handling) => emit('handling', handling)" />
          <v-checkbox label="Required" :model-value="'required' in found.attributes" density="compact" hide-details @update:model-value="(on: unknown) => set('required', on ? '' : null)" />
        </template>
        <v-text-field v-if="found.tag === 'option'" label="Answer" :model-value="found.attributes.value ?? found.texts[0]" v-bind="look" @change="(e: Event) => set('value', typed(e) || null)" />
      </div>
      <template v-if="about">
        <place-form v-if="stands && placesFor(found, styleIn).length" class="more" :found="found" :around="styleIn" :stands="stands" @act="act" />
        <table-form v-if="table" class="more" :table="table" @act="act" />
      </template>
      </template>
    </template>
    <template v-else>
      <p class="muted help">Click something {{ noun === 'page' ? 'on' : 'in' }} the {{ noun }} to change it. Double-click a text to type in it.</p>
      <div class="row">
        <v-btn variant="outlined" size="small" @click="emit('start')">Start with the first element</v-btn>
      </div>
    </template>
  </section>
</template>

<script setup lang="ts">
import { computed, nextTick, ref } from 'vue';
import { apiFile } from '@/api/client';
import type { Attachment, Handling, Paper, StageField, StageFile } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { asButton, leadTo, linkAround } from '@/editor/link';
import type { Changed } from '@/editor/palette';
import { isButton, placesFor, styleAround } from '@/editor/place';
import type { Act } from '@/editor/several';
import type { Files, Restyled } from '@/editor/sheets';
import type { Found, Source } from '@/editor/source';
import { tableAt } from '@/editor/table';
import { isChoice, isField, KINDS, kindOf, nameOf, type Noun } from '@/util/element';
import { forPaper, ON_PAPER } from '@/util/upload';
import { handlings, isCampaign, isLogo, isQrCode, LOGO, QR_CODE } from '@/util/scenario';
import FileButton from '@/components/FileButton.vue';
import type { Stands } from '@/components/PageFrame.vue';
import PageStyle from '@/components/PageStyle.vue';
import PaperForm from '@/components/PaperForm.vue';
import PlaceForm from '@/components/PlaceForm.vue';
import StylePanel from '@/components/StylePanel.vue';
import TableForm from '@/components/TableForm.vue';

const props = defineProps<{
  /** The selected elements, the main one first. */
  chosen: Found[];
  /** What SIPHON does with it, if it is a field. */
  field?: StageField;
  source: Source;
  /** The texts of its files with styles. */
  texts: Files;
  /** They are not all there yet. */
  waiting: boolean;
  /** Those that could not be read. */
  unreadable: string[];
  /** The company's colour. */
  company: string;
  /** Changes when somebody selects something else. */
  turn: number;
  /** How it looks now, from its own style and all others. */
  computedLook: Record<string, string>;
  files: StageFile[];
  /** That of the page. */
  url: string;
  /** Rises when a change was not possible: then the fields show again what is there. */
  refused: number;
  noun: Noun;
  /** What is known of an attachment, and where the selected element is on its page. */
  about?: Omit<Attachment, 'html'>;
  stands?: Stands | null;
}>();
const tab = defineModel<Tab>('tab', { required: true });
const emit = defineEmits<{
  restyle: [change: (html: string, texts: Files, places: number[]) => Restyled | null];
  everywhere: [change: (html: string, texts: Files) => Changed];
  pretend: [css: string];
  retry: [];
  code: [path: string | null, at: number];
  act: [act: Act];
  rename: [name: string];
  handling: [handling: Handling];
  select: [at: number];
  start: [];
  uploaded: [path: string];
  paper: [change: Partial<Paper>];
}>();

const look = { density: 'compact', hideDetails: true } as const;
/** So many of the elements around the selected one are named. */
const NEAR = 12;
const UNSEEN = ['html', 'head', 'title', 'meta', 'link', 'base', 'style', 'script', 'template', 'option', 'optgroup', 'br', 'source'];

const found = computed(() => props.chosen[0] ?? null);
const count = computed(() => props.chosen.length);
const path = computed(() => (found.value?.path ?? []).filter((x) => x.tag !== 'html' || x.at === found.value?.at));
const visible = computed(() => !UNSEEN.includes(found.value?.tag ?? ''));
const steps = computed(() => [
  { title: 'Previous', at: found.value?.before ?? null },
  { title: 'Next', at: found.value?.after ?? null },
  { title: 'Into', at: found.value?.inside ?? null },
  { title: 'Out', at: path.value.at(-2)?.at ?? null },
]);
/** Of a picture in an attachment: the link that it stands in. */
const around = computed(() => (props.about && found.value ? linkAround(props.source, found.value) : null));
const styleIn = computed(() => (found.value ? styleAround(props.source, found.value) : ''));
const table = computed(() => (props.about && found.value ? tableAt(props.source, found.value.at) : null));
const typed = (e: Event) => (e.target as HTMLInputElement).value;

/** Rises when the fields have to show again what is there. */
const reset = ref(0);
const again = computed(() => reset.value + props.refused);

function act(what: Act) {
  emit('act', what);
}
function set(name: string, value: string | null) {
  if ((found.value?.attributes[name] ?? null) !== value) act((s, at) => s.setAttribute(at, name, value));
}
function setText(text: string, part: number) {
  const plain = (t: string) => t.replace(/\s+/g, ' ').trim();
  const now = found.value?.tag === 'textarea' || found.value?.tag === 'pre' ? text : plain(text);
  if (now === found.value?.texts[part]) reset.value++;
  else act((s, at) => s.setText(at, now, part));
}
function rename(e: Event) {
  const name = typed(e).trim();
  if (name && name !== found.value?.attributes.name) emit('rename', name);
  else reset.value++;
}

const pictures = computed(() => {
  const paths = props.files.filter((f) => (props.about ? ON_PAPER.includes(f.content_type) : f.content_type.startsWith('image/'))).map((f) => f.path);
  const src = found.value?.attributes.src;
  const items = paths.map((p) => ({ value: p, title: p }));
  const [isCode, isOfCompany] = [isQrCode(src ?? ''), isLogo(src ?? '')];
  if (props.noun !== 'page') items.push({ value: isCode ? src! : QR_CODE, title: 'A QR code with the link' });
  if (props.about) items.push({ value: isOfCompany ? src! : LOGO, title: 'The logo of the company' });
  if (src && !isCode && !(props.about && isOfCompany) && !paths.includes(src)) items.unshift({ value: src, title: src.startsWith('data:') ? 'A picture in the page itself' : src });
  return items;
});
const panel = ref<HTMLElement>();
defineExpose({
  async focus() {
    tab.value = 'element';
    await nextTick();
    panel.value?.querySelector<HTMLElement>('.fields input, .fields textarea')?.focus();
  },
});

const { busy, submit } = useSubmit();
async function upload(chosen: File) {
  const at = found.value?.at;
  const file = props.about ? await submit(() => forPaper(chosen)) : chosen;
  if (!file) return;
  const [, name, ending] = /^(.*?)(\.[a-z0-9]+)?$/i.exec(file.name.normalize('NFKD').replace(/[^\w.-]+/g, '-')) ?? ['', 'picture', ''];
  let path = `images/${name}${ending ?? ''}`;
  for (let n = 2; props.files.some((f) => f.path === path); n++) path = `images/${name}-${n}${ending ?? ''}`;
  if (!(await submit(() => apiFile('POST', `${props.url}/files?path=${encodeURIComponent(path)}`, file)))) return;
  emit('uploaded', path);
  // Somebody may have selected something else meanwhile.
  if (found.value?.at === at && found.value?.tag === 'img') set('src', path);
}
</script>

<script lang="ts">
export type Tab = 'element' | 'style' | 'page';
</script>

<style scoped>
.path { font-size: 13px; margin-bottom: 10px; overflow-wrap: anywhere; }
.path b { font-weight: 600; }
.row { display: flex; flex-wrap: wrap; gap: 6px; }
.fields { display: grid; gap: 12px; margin: 14px 0 0; }
.fields:empty { display: none; }
.v-tabs { margin-bottom: 12px; }
.help { margin: 0 0 10px; }
.more { margin-top: 16px; }
</style>
