<template>
  <div v-if="s && p" class="editor">
    <div class="bar">
      <h1 class="ax-h3 name">{{ extra.about?.name ?? p.name }}</h1>
      <v-btn-toggle :model-value="view" mandatory density="compact" variant="outlined" divided role="group" aria-label="View" @update:model-value="show">
        <v-btn value="design" size="small">Design</v-btn>
        <v-btn value="code" size="small">Code</v-btn>
        <v-btn value="preview" size="small" :loading="saving">Preview</v-btn>
      </v-btn-toggle>
      <width-choice v-if="view !== 'code' && !isFile" />
      <v-spacer />
      <template v-if="canChange && view !== 'preview'">
        <v-btn variant="outlined" :disabled="!steps[current]?.undo && !design.onPage.value" @click="step('undo')">Undo</v-btn>
        <v-btn variant="outlined" :disabled="!steps[current]?.redo" @click="step('redo')">Redo</v-btn>
        <v-btn color="primary" :disabled="!dirty && !typing" :loading="saving" @click="save">Save</v-btn>
      </template>
    </div>
    <section v-if="newer" class="ax-notice ma-4" aria-labelledby="newer">
      <h2 id="newer">There is a newer version of this {{ noun }}</h2>
      <ul>
        <li>
          <span class="wrap">Somebody saved it after you opened it. Your changes are not saved. When you load the newer version, Undo brings your text back.</span>
          <v-btn variant="outlined" size="small" @click="takeNewer">Load the newer version</v-btn>
        </li>
      </ul>
    </section>
    <section v-for="(x, i) in newerFiles" :key="x.path" class="ax-notice ma-4" :aria-labelledby="`newer-file-${i}`">
      <h2 :id="`newer-file-${i}`">There is a newer version of {{ x.path }}</h2>
      <ul>
        <li>
          <span class="wrap">Somebody saved this file after you opened it. Your changes to it are not saved. When you load the newer version, Undo brings your text back.</span>
          <v-btn variant="outlined" size="small" @click="takeNewerFile(x)">Load the newer version</v-btn>
        </li>
      </ul>
    </section>
    <p v-if="pulled.on" class="pulled" data-testid="pulled" aria-hidden="true" :style="{ left: `${pulled.x + 14}px`, top: `${pulled.y + 14}px` }">{{ pulled.title }}</p>
    <look-only v-if="!canChange && view !== 'preview'" :scenario="s" :noun="noun" />
    <email-preview v-if="view === 'preview' && isEmail" :url="url" :width="width" />
    <attachment-preview v-else-if="view === 'preview' && isFile" :url="url" :attachment="whole()" :least="least!" />
    <page-walk v-else-if="view === 'preview'" :scenario="s" :start="p.id" :width="width" :can-change="canChange" />
    <div v-show="view !== 'preview'" class="work" :class="{ tools: tools.length }">
      <section v-if="tools.length" class="tool" :class="{ first: view === 'code' }" :aria-label="toolsName">
        <v-tabs v-if="tools.length > 1" v-model="tool" grow :aria-label="toolsName">
          <v-tab v-for="t in tools" :key="t" :value="t">{{ TOOLS[t] }}</v-tab>
        </v-tabs>
        <div v-if="tool === 'files'" class="inside">
          <new-file v-if="canChange && isPage" :url="url" @made="made" />
          <file-list :files="listed" :page="PAGE" :places="written(html)" :shown="shown" :changed="changedFiles.map((x) => x.path)" @open="(path) => (shown = path)" @go="(at) => goTo(null, at)" />
        </div>
        <div v-else-if="tool === 'blocks'" class="inside">
          <block-list :noun="noun" :pull="design.pull" @insert="insert">
            <own-blocks :list="own.list.value" :coming="own.coming.value" :scenario-url="scenarioUrl" :noun="noun" :pull="own.pull" @use="own.use" @changed="own.load" />
          </block-list>
        </div>
        <layer-list v-else ref="layerList" class="inside" :layers="layers" :chosen="places" :noun="noun" :places="rules" @select="design.choose" @extend="design.extend" @move="(at, to) => design.move([at], to)" @key="press" />
      </section>
      <div v-if="view === 'design'" class="canvas">
        <page-frame
          v-if="design.page.value !== null"
          :ref="(e) => (design.frame.value = e as Frame | null)"
          v-slot="{ scale, width: wide, height }"
          :html="design.page.value"
          :title="`The ${noun} as people see it`"
          :width="isFile ? undefined : width"
          :least="least"
          :places="rules"
          :paper="isFile"
          :pick="canChange ? design.pick.value : undefined"
          :state="pretended"
          :still="!canChange"
          v-on="{ ...design.heard, look: (now: Record<string, string>) => (computedLook = now), key: press }"
        >
          <element-bar
            v-if="found"
            ref="bar"
            @under="design.click"
            :box="design.box.value"
            :scale="scale"
            :width="wide"
            :height="height"
            :name="chosen.length > 1 ? `${chosen.length} elements` : nameOf(found, noun)"
            :actions="actions"
            :pull="design.pull()"
            :typing="design.writes.value"
            :marks="design.marks.value"
            :noun="noun"
            @mark="(mark, href) => design.frame.value?.send({ mark, href })"
            @done="design.take()"
            @back="design.frame.value?.send({ goOn: true })"
          />
        </page-frame>
      </div>
      <div v-show="view === 'code'" class="text">
        <p v-if="unused" class="unused">
          <span>The page does not use this file.</span>
          <v-btn v-if="canChange" variant="outlined" size="small" @click="use(shown)">Use it on the page</v-btn>
        </p>
        <code-editor
          v-show="shown === PAGE"
          ref="main"
          v-model="html"
          v-model:extra="extra"
          :merge="merge"
          language="html"
          :label="PAGE"
          :readonly="!canChange"
          :problems="problems"
          @history="(now) => (steps[PAGE] = now)"
          @cursors="(now) => (cursors = now)"
          @moved="moved"
        />
        <code-editor
          v-for="x in Object.values(opened)"
          v-show="shown === x.path"
          :key="x.path"
          :ref="(e) => (editors[x.path] = e as Editor | null)"
          :model-value="extra.texts[x.path] ?? x.saved"
          :language="languageOf(x.path)"
          :label="x.path"
          :readonly="!canChange"
          @update:model-value="(text) => tellText(x.path, text)"
          @history="(now) => (steps[x.path] = now)"
        />
        <file-view v-if="shownFile && !isText(shownFile)" :url="url" :file="shownFile" :noun="noun" />
        <v-progress-linear v-else-if="shownFile && !opened[shown]" indeterminate />
      </div>
      <!-- What is beside the page is about the text with everything that was typed until then. -->
      <div class="side" @pointerdown.capture="design.take()" @focusin="design.take()">
        <attachment-about v-if="extra.about" :url="url" :about="extra.about" :html="html" :tells="tells[extra.about.id]" :readonly="!canChange" @typing="typing = true" @change="(about) => tell({ about })" />
        <section v-if="isEmail" class="part" aria-labelledby="subject">
          <h2 id="subject" class="ax-h3">Subject</h2>
          <v-text-field :model-value="extra.subject" aria-label="Subject" :readonly="!canChange" maxlength="200" density="compact" hide-details @input="typing = true" @change="(e: Event) => tell({ subject: (e.target as HTMLInputElement).value.trim() })" />
        </section>
        <section v-if="wrong.length" class="part" aria-labelledby="wrong">
          <h2 id="wrong" class="ax-h3">To correct</h2>
          <ul class="plain">
            <li v-for="(x, i) in wrong" :key="i" class="wrap">
              <template v-if="x.attachment && x.attachment !== extra.about?.id">
                <button v-if="canChange && isEmail" type="button" class="link" @click="files?.show(x.attachment)">{{ fileName(x.attachment) }}</button><b v-else>{{ fileName(x.attachment) }}</b>:
              </template>
              <b v-else-if="isFile && x.part && !x.attachment">The email:</b>
              <button v-else-if="x.line" type="button" class="link" @click="go(x.line)">Line {{ x.line }}</button>
              <b v-else-if="x.part === 'subject' || x.part === 'text'">{{ x.part === 'subject' ? 'Subject:' : 'Without HTML:' }}</b>
              {{ x.text }}
            </li>
          </ul>
        </section>
        <element-panel
          v-if="canChange && (found || view === 'design')"
          ref="panel"
          v-model:tab="tab"
          :chosen="chosen"
          :source="source"
          :texts="styles"
          :waiting="wanted.length > unknown.length"
          :unreadable="unknown"
          :company="company"
          :turn="turn"
          :field="field"
          :computed-look="computedLook"
          :files="listed"
          :url="url"
          :refused="refused"
          :noun="noun"
          :about="extra.about ?? undefined"
          :stands="design.stands.value"
          @act="(what) => act(what)"
          @restyle="restyled"
          @everywhere="everywhere"
          @pretend="(css) => (pretended = css)"
          @code="goTo"
          @retry="retry"
          @input="typing = true"
          @change="typing = false"
          @focusout="typing = false"
          @rename="rename"
          @handling="(handling) => set({ fields: extra.fields.map((f) => (f === field ? { ...f, handling } : f)) })"
          @select="(at) => design.choose(at)"
          @start="start"
          @uploaded="filesChanged"
          @paper="(paper) => extra.about && tell({ about: { ...extra.about, paper: { ...extra.about.paper, ...paper } } })"
        />
        <email-parts v-if="isEmail" :url="url" :html="html" :text="extra.text" :plain="plain" :links="links" :readonly="!canChange" @typing="typing = true" @change="(text) => tell({ text })" @point="point" />
        <email-attachments v-if="isEmail" ref="files" :url="url" :list="extra.attachments" :tells="tells" :readonly="!canChange" @change="(attachments) => tell({ attachments })" @files="filesChanged(null)" @design="openAttachment" />
        <stage-fields v-if="isPage" :fields="extra.fields" :script="withScript" :busy="settingPasswords" :readonly="!canChange" @change="(fields) => set({ fields })" @reveal="goToInput" @leave-out="leaveOut" @open-script="goTo(SCRIPT, 0)" />
        <stage-rules v-if="isPage" :rules="extra.rules" :fields="extra.fields" :stages="s.stages" :here="p.id" :redirect="s.redirect_url" :has-form="inspection.has_form" :problems="problems" :readonly="!canChange" :open="rule" :company="s.company?.id" @change="(rules) => set({ rules })" />
        <stage-files v-if="!isFile" :url="url" :files="listed" :missing="missing" :elsewhere="elsewhere" :email="isEmail" :readonly="!canChange" @changed="filesChanged" />
      </div>
    </div>
    <keep-block v-model="keeping" :url="url" :kind="isFile ? KIND.attachment : undefined" :where="s.company ? `all ${noun}s of ${s.company.name}` : `the ${noun}s of all companies`" :take="own.take" @kept="own.load" />
    <v-dialog v-model="leaving" max-width="440" persistent>
      <v-card>
        <v-card-title>Leave this {{ noun }}?</v-card-title>
        <v-card-text>Your changes are not saved.</v-card-text>
        <v-card-actions class="flex-wrap justify-end">
          <v-btn variant="text" @click="answer('stay')">Stay</v-btn>
          <v-btn variant="text" @click="answer('leave')">Leave without saving</v-btn>
          <v-btn variant="flat" color="primary" @click="answer('save')">Save</v-btn>
        </v-card-actions>
      </v-card>
    </v-dialog>
  </div>
  <v-progress-linear v-else indeterminate />
</template>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from 'vue';
import { onBeforeRouteLeave, onBeforeRouteUpdate, useRoute, useRouter } from 'vue-router';
import { isEqual } from 'lodash-es';
import { api, apiBlob, apiFile, ApiError, qs } from '@/api/client';
import type { Attachment, AttachmentSeen, Email, EmailLink, EmailSeen, Inspection, PageProblem, Rule, Scenario, Stage, StageField, StageFile, Tells } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useBreadcrumbs } from '@/stores/appbar';
import { canChangeScenario, nameOfScenario, pathToScenario } from '@/util/campaign';
import { useToastStore } from '@/stores/toast';
import { KIND, useBlocks } from '@/composables/blocks';
import { useDesign } from '@/composables/design';
import { usePageWidth } from '@/composables/width';
import { without } from '@/editor/cascade';
import { apply, difference, type Moved } from '@/editor/edits';
import { PAPER, WEB } from '@/editor/html';
import type { Changed } from '@/editor/palette';
import { nudge, placeOf, placesFor, styleAround, toPlace } from '@/editor/place';
import { sheetsOf, type Files, type Restyled } from '@/editor/sheets';
import { pulled } from '@/composables/pull';
import { chain, several, type Act, type Several } from '@/editor/several';
import { Source, type Change, type Found, type New } from '@/editor/source';
import { useAuthStore } from '@/stores/auth';
import { isField, nameOf, type Noun } from '@/util/element';
import { SCRIPT, SCRIPT_TEXT } from '@/util/passwords';
import { named, roomFor } from '@/util/attachments';
import { isPassword } from '@/util/scenario';
import { isDrawing, isScript, isStyles, languageOf, mayBeText, nameIn, textIn, written } from '@/util/files';
import AttachmentAbout from '@/components/AttachmentAbout.vue';
import AttachmentPreview from '@/components/AttachmentPreview.vue';
import BlockList from '@/components/BlockList.vue';
import CodeEditor from '@/components/CodeEditor.vue';
import EmailAttachments from '@/components/EmailAttachments.vue';
import EmailParts from '@/components/EmailParts.vue';
import EmailPreview from '@/components/EmailPreview.vue';
import ElementBar, { type BarAction } from '@/components/ElementBar.vue';
import ElementPanel, { type Tab } from '@/components/ElementPanel.vue';
import FileList from '@/components/FileList.vue';
import FileView from '@/components/FileView.vue';
import KeepBlock from '@/components/KeepBlock.vue';
import LayerList from '@/components/LayerList.vue';
import LookOnly from '@/components/LookOnly.vue';
import NewFile from '@/components/NewFile.vue';
import OwnBlocks from '@/components/OwnBlocks.vue';
import PageFrame, { type Key } from '@/components/PageFrame.vue';
import PageWalk from '@/components/PageWalk.vue';
import StageFields from '@/components/StageFields.vue';
import StageFiles from '@/components/StageFiles.vue';
import StageRules from '@/components/StageRules.vue';
import WidthChoice from '@/components/WidthChoice.vue';

type Editor = InstanceType<typeof CodeEditor>;
type Frame = InstanceType<typeof PageFrame>;
/** What is saved together with the HTML: fields and rules of a page, subject, text and attachments of an email, and name, kind and paper of an attachment. */
type Beside = { fields: StageField[]; rules: Rule[]; subject: string; text: string; attachments: Attachment[]; about: Omit<Attachment, 'html'> | null };
const NOTHING: Beside = { fields: [], rules: [], subject: '', text: '', attachments: [], about: null };
/** All that one step can change. `texts`: those of files that were opened, `since`: which time each was. */
type Extra = Beside & { texts: Files; since: Record<string, number> };
/** A page, an email or an attachment. `all`: the attachments of the same email. */
type Edited = { id: string; name: string; version: number; html: string; extra: Extra; files: StageFile[]; all: Attachment[] };
type Seen = { html: string | null; inspection: Inspection; fields: StageField[]; problems: PageProblem[]; missing: string[]; elsewhere: string[]; used: string[]; colour: string };
const PAUSE = 300;

const route = useRoute();
/** An email is a page with a subject, without fields and rules. An attachment belongs to its email, and has pages of paper. */
const noun: Noun = route.name === 'email' || route.name === 'attachment' ? route.name : 'page';
const [isPage, isEmail, isFile] = [noun === 'page', noun === 'email', noun === 'attachment'];
const rules = isFile ? PAPER : WEB;
const attachmentId = String(route.params.attachmentId ?? '');
const PAGE = `The ${noun}`;
const router = useRouter();
const toast = useToastStore();
const loadError = useLoadError();
const scenarioUrl = `/api/v1/scenarios/${encodeURIComponent(String(route.params.scenarioId))}`;
const url = !isPage ? `${scenarioUrl}/email` : `${scenarioUrl}/stages/${encodeURIComponent(String(route.params.stageId))}`;

const s = ref<Scenario | null>(null);
const p = shallowRef<Edited | null>(null);
const html = ref('');
const extra = shallowRef<Extra>({ ...NOTHING, texts: {}, since: {} });
/** The page as the server has it. */
const saved = shallowRef({ html: '', extra: extra.value });
const saving = ref(false);
/** What somebody else saved meanwhile. */
const newer = shallowRef<Edited | null>(null);
/** Somebody types in a field that tells only when it is left. */
const typing = ref(false);
const canChange = computed(() => canChangeScenario(s.value));
useBreadcrumbs(() =>
  s.value && p.value
    ? [
        ...pathToScenario(s.value),
        { title: nameOfScenario(s.value), to: { name: 'scenario', params: { scenarioId: s.value.id } } },
        ...(isFile ? [{ title: 'Email', to: { name: 'email', params: { scenarioId: s.value.id } } }] : []),
        { title: extra.value.about?.name ?? p.value.name },
      ]
    : null,
);

// ---- Design, Code and Preview ----

type View = 'design' | 'code' | 'preview';
const view = computed<View>(() => (route.query.view === 'code' || route.query.view === 'preview' ? route.query.view : 'design'));
/** The rule that somebody opened in the drawing of the scenario. */
const rule = typeof route.query.rule === 'string' ? Number(route.query.rule) : undefined;
async function show(now: View) {
  design.take();
  // Preview, the agent and a campaign always show the same: what is saved.
  // An attachment is shown as it is here.
  while (now === 'preview' && !isFile && canChange.value && dirty.value) if (!(await save())) return;
  await router.replace({ query: now === 'design' ? {} : { view: now } });
}
const width = usePageWidth();
/** So much room a page of an attachment needs. */
const least = computed(() => (extra.value.about ? roomFor(extra.value.about.paper) : undefined));
/** The attachment as it is now. */
const whole = (): Attachment => ({ ...extra.value.about!, html: html.value });
/** What is beside the page: in Code its files, and in both what can be put on it. */
const TOOLS = { files: 'Files', blocks: 'Blocks', layers: 'Layers' };
type Tool = keyof typeof TOOLS;
const tools = computed<Tool[]>(() => {
  const changes: Tool[] = canChange.value && current.value === PAGE ? ['blocks', 'layers'] : [];
  return { design: changes, code: isFile ? changes : ['files' as const, ...changes], preview: [] }[view.value];
});
const toolsName = computed(() => (tools.value.length > 1 ? `${tools.value.includes('files') ? 'Files, blocks' : 'Blocks'} and layers` : 'All files'));
const picked = reactive<{ design: Tool; code: Tool }>({ design: 'blocks', code: 'files' });
const tool = computed<Tool>({
  get: () => tools.value.find((t) => t === picked[view.value === 'code' ? 'code' : 'design']) ?? tools.value[0],
  set: (now) => (picked[view.value === 'code' ? 'code' : 'design'] = now),
});

// Selected in Design is what stands at the cursors in Code. So Undo knows it, too.
const cursors = ref<number[]>([]);
const source = shallowRef(new Source('', rules));
/** The selected elements, the main one first. */
const chosen = shallowRef<Found[]>([]);
const found = computed<Found | null>(() => chosen.value[0] ?? null);
const places = computed(() => chosen.value.map((f) => f.at));
let selecting: ReturnType<typeof setTimeout> | undefined;
function read() {
  if (source.value.html !== html.value) source.value = source.value.with(html.value);
  return source.value;
}
function select() {
  const all = cursors.value.map((at) => read().around(at)).filter((f) => f !== null);
  chosen.value = all.filter((f, i) => all.findIndex((x) => x.at === f.at) === i);
}
/** Rises when somebody selects something else. */
const turn = ref(0);
const field = computed(() => {
  const input = found.value;
  return input && isField(input) ? extra.value.fields.find((f) => f.name === input.attributes.name) : undefined;
});

const computedLook = shallowRef<Record<string, string>>({});
const refused = ref(0);
function refuse(why = 'This cannot be changed here. Change it in Code.') {
  refused.value++;
  toast.push(why);
}
/** Elements that are at another place after the change that is being made. */
let moves: Moved[] = [];
/** Makes a change, after which these elements are selected. */
function change({ edits, from, all, other }: Change & Partial<Several>, places?: number[], beside?: Extra) {
  const own = from && all?.length === from.length ? from.map((at, i) => ({ from: at, to: all[i] })) : [];
  moves = [...own, ...(other ? [other] : [])].map((m) => ({ ...m, length: read().lengthOf(m.from) }));
  main.value?.change(edits, beside, places);
  moves = [];
  select();
}
const panel = ref<InstanceType<typeof ElementPanel> | null>(null);
const bar = ref<InstanceType<typeof ElementBar> | null>(null);
const layerList = ref<InstanceType<typeof LayerList> | null>(null);
const design = useDesign({
  html,
  source: read,
  chosen,
  noun,
  leaveField,
  select(places) {
    if (!isEqual(places, chosen.value.map((f) => f.at))) turn.value++;
    main.value?.choose(places);
    select();
  },
  change,
  refuse,
  noText: () => void nextTick(() => panel.value?.focus()),
});
const layers = computed(() => (tool.value === 'layers' ? read().layers() : []));
function moved(where: (at: number) => number, gone: (at: number) => boolean) {
  design.moved(where, gone, moves);
  layerList.value?.moved(where, gone, moves);
}

const own = useBlocks({
  scenarioUrl,
  url,
  noun,
  html,
  source: read,
  chosen,
  canChange,
  inCode: () => view.value === 'code',
  design,
  styles: allStyles,
  select,
  change,
  files: tellFiles,
});
const keeping = ref(false);
function keep() {
  design.take();
  select();
  own.mark();
  keeping.value = true;
}
watch(keeping, (on) => on || own.unmark());

/** A field tells what was typed when it is left. */
function leaveField(): HTMLElement | null {
  const typing = document.activeElement;
  if (!(typing instanceof HTMLInputElement || typing instanceof HTMLTextAreaElement)) return null;
  typing.blur();
  return typing;
}
function start() {
  const first = read().first();
  if (first) design.choose(first.at);
}
/** Does it with every selected element. `last`: the last one comes first. */
function act(what: Act, beside?: Extra, last = false) {
  design.take();
  select();
  const at = found.value?.at ?? -1;
  if (chosen.value.length > 1) {
    const done = several(read(), places.value, what, last);
    if (!done) refuse();
    else if (done.edits.length || beside) change(done, done.all.length ? done.all : [found.value?.path.at(-2)?.at ?? 0], beside);
    return;
  }
  const done = what(read(), at);
  // Without the element, the one around it is selected.
  if (done) change({ ...done, from: [at], all: done.at === null ? [] : [done.at] }, [done.at ?? found.value?.path.at(-2)?.at ?? done.edits[0].from], beside);
  else refuse();
}
/** Changes how elements look, perhaps also in files with styles. */
function restyled(work: (html: string, texts: Files, places: number[]) => Restyled | null) {
  design.take();
  select();
  const done = work(html.value, styles.value, places.value);
  if (!done) refuse();
  else if (done.edits.length || Object.keys(done.files).length) change(done, done.all, withTexts(done.files));
  else refused.value++;
}
function everywhere(work: (html: string, texts: Files) => Changed) {
  design.take();
  const { edits, files, left } = work(html.value, styles.value);
  const moved = (at: number) => at + edits.filter((e) => e.to <= at).reduce((sum, e) => sum + e.insert.length - (e.to - e.from), 0);
  if (edits.length || Object.keys(files).length) change({ edits, at: null }, places.value.map(moved), withTexts(files));
  if (left) toast.push(`It stays in ${left} ${left === 1 ? 'place' : 'places'}: files do not know the company, and its colour is never see-through.`);
}
const withTexts = (files: Files): Extra | undefined => (Object.keys(files).length ? { ...extra.value, texts: { ...extra.value.texts, ...files } } : undefined);
function insert(what: New) {
  leaveField();
  if (view.value === 'design') return design.insert(what);
  select();
  const done = read().insert(found.value?.at ?? -1, what);
  if (done) change(done, [done.at!]);
  else refuse();
}

/** A file has at least one page. */
const fixed = computed(() => !found.value || ['html', 'head', 'body'].includes(found.value.tag) || (isFile && chosen.value.some((f) => f.tag === 'section' && f.before === null && f.after === null)));
const BOXES = ['div', ...(isFile ? [] : ['section']), 'article', 'main', 'header', 'footer', 'aside', 'nav', 'center'];
const remove = () => act((s, at) => s.remove(at));
const up = () => act((s, at) => s.move(at, -1));
const down = () => act((s, at) => s.move(at, 1), undefined, true);
function around() {
  const out = found.value?.path.at(-2);
  if (out) design.choose(out.at);
}
/** Puts a box around all that are selected. */
function wrap() {
  design.take();
  select();
  const done = read().wrap(places.value);
  if (done) change(done, [done.at!]);
  else if (chosen.value.length > 1) refuse('Only elements that stand side by side can go into one box.');
  else refuse('There can be no box at this place.');
}
const first = computed(() => fixed.value || chosen.value.some((f) => f.before === null));
const last = computed(() => fixed.value || chosen.value.some((f) => f.after === null));
/** Whether all that are selected stand anywhere on their page, and not in the text. */
const isFree = computed(() => isFile && !!chosen.value.length && chosen.value.every((f) => placeOf(f) === 'free'));
/** Lets something stand anywhere on its page, or takes it back into the text. */
const freely = computed<BarAction[]>(() => {
  const [one, stands] = [found.value, design.stands.value];
  if (!isFile || !one || !stands || !placesFor(one, styleAround(read(), one)).includes('free')) return [];
  if (isFree.value) return [{ title: 'Put it back into the text', icon: 'mdi-text-box-outline', run: () => act(toPlace(one, 'text', stands, without)) }];
  return [{ title: 'Place it anywhere on the page', icon: 'mdi-cursor-move', run: () => act(toPlace(one, 'free', stands, without)) }];
});
const actions = computed<BarAction[]>(() => {
  const one = chosen.value.length === 1;
  return [
    ...(one ? [{ title: 'Select what is around it', icon: 'mdi-arrow-top-left', key: 'Esc', disabled: (found.value?.path.length ?? 0) < 2, run: around }] : []),
    { title: 'Move up', icon: 'mdi-arrow-up', key: 'Alt+↑', disabled: first.value, run: up },
    { title: 'Move down', icon: 'mdi-arrow-down', key: 'Alt+↓', disabled: last.value, run: down },
    { title: 'Copy', icon: 'mdi-content-copy', key: 'Ctrl+D', disabled: fixed.value, run: double },
    ...(one ? freely.value : []),
    ...(isEmail ? [] : [{ title: 'Put into a box', icon: 'mdi-select-group', disabled: fixed.value, run: wrap }]),
    ...(one && BOXES.includes(found.value?.tag ?? '') ? [{ title: 'Take the box away', icon: 'mdi-select-off', run: () => act((s, at) => s.unwrap(at)) }] : []),
    ...(one ? [{ title: 'Keep as a block', icon: 'mdi-bookmark-plus-outline', disabled: fixed.value, run: keep }] : []),
    { title: 'Remove', icon: 'mdi-delete-outline', key: 'Del', disabled: fixed.value, run: remove },
  ];
});
function double() {
  if (chosen.value.length < 2) return act((s, at) => s.copy(at));
  // All of them together, behind the last one.
  const all = texts();
  if (all) paste(Math.max(...places.value), all);
  else refuse();
}
/** The selected elements as they are written, with their kinds. */
function texts(): Copied[] | null {
  design.take();
  select();
  const all = [...chosen.value].sort((a, b) => a.at - b.at).map((f) => ({ tag: f.tag, html: fixed.value ? null : read().textOf(f.at) }));
  return all.length && all.every((x): x is Copied => x.html !== null) ? all : null;
}
/** What was copied stays for the next page that is opened, but not for somebody else who signs in. */
function remember(): boolean {
  const all = texts();
  if (all) copied = { by: auth.user?.id, all };
  return !!all;
}
function paste(after?: number, all = copied.by === auth.user?.id ? copied.all : []) {
  design.take();
  select();
  if (!all.length) return;
  const steps = all.flatMap(({ tag, html }): Act[] => [(s, at) => s.paste(at, tag, html), (s, at) => s.ownNames(at)]);
  const done = chain(read(), after ?? found.value?.at ?? -1, steps);
  if (done) change(done, [done.at!]);
  else refuse('It cannot stand there.');
}
function step(which: 'undo' | 'redo') {
  design.take();
  editor()?.[which]();
}
function rename(name: string) {
  const old = field.value?.name;
  const fields = extra.value.fields.filter((f) => f.name !== name || f.name === old).map((f) => (f.name === old ? { ...f, name } : f));
  const rules = extra.value.rules.map((r) => ('field' in r && r.field === old ? { ...r, field: name } : r));
  act((s, at) => s.rename(at, name), old ? { ...extra.value, fields, rules } : undefined);
}

// ---- texts: the page, and files that were opened ----

const main = ref<Editor | null>(null);
const editors: Record<string, Editor | null> = {};
const steps = reactive<Record<string, { undo: boolean; redo: boolean }>>({});
const shown = ref(PAGE);
/** Files whose text is here. It stands in `extra`, so that Undo knows it. */
const opened = reactive<Record<string, { id: string; path: string; saved: string }>>({});
/** Those that say how the page looks. */
const styles = computed<Files>(() => Object.fromEntries(Object.entries(extra.value.texts).filter(([path]) => isStyles(path))));
const isWithStyles = (path: string) => isStyles(path) && !!fileOf(path);
/** Files that turned out to be no text. */
const noText = reactive(new Set<string>());
const isText = (file: StageFile) => mayBeText(file) && !noText.has(file.id);
const shownFile = computed(() => fileOf(shown.value));
/** The text that Undo is about. */
const current = computed(() => (view.value === 'design' ? PAGE : shown.value));
const editor = () => (current.value === PAGE ? main.value : editors[current.value]);
const changedFiles = computed(() => Object.values(opened).filter((x) => extra.value.texts[x.path] !== x.saved));
const beside = ({ fields, rules, subject, text, attachments, about }: Extra): Beside => ({ fields, rules, subject, text, attachments, about });
const pageChanged = computed(() => html.value !== saved.value.html || !isEqual(beside(extra.value), beside(saved.value.extra)));
const dirty = computed(() => pageChanged.value || changedFiles.value.length > 0 || design.onPage.value !== null);

const textOf = async ({ id, path }: StageFile) => textIn(path, (await apiBlob('GET', `${url}/files/${id}`)).blob);
const opening = new Map<string, Promise<void>>();
/** Files that cannot be read. They are tried again only when somebody wants that, or opens one in Code. */
const unreadable = reactive(new Set<string>());
let times = 0;
function open(path: string): Promise<void> {
  const now = opening.get(path) ?? openNow(path).finally(() => opening.delete(path));
  if (fileOf(path)) opening.set(path, now);
  return now;
}
async function openNow(path: string): Promise<void> {
  const file = fileOf(path);
  if (!file || opened[path] || unreadable.has(file.id) || !isText(file)) return;
  try {
    const text = await textOf(file);
    // It was replaced meanwhile.
    if (!isThere(file.id)) return openNow(path);
    if (text === null) return void noText.add(file.id);
    follow({ texts: { ...extra.value.texts, [path]: text }, since: { ...extra.value.since, [path]: ++times } });
    opened[path] = { id: file.id, path, saved: text };
  } catch (e) {
    if (!isThere(file.id)) return openNow(path);
    unreadable.add(file.id);
    if (shown.value === path) shown.value = PAGE;
    toast.error(e);
  }
}
const isThere = (id: string) => !!p.value?.files.some((f) => f.id === id);
watch(shown, (path) => {
  const file = fileOf(path);
  if (file) unreadable.delete(file.id);
  void open(path);
});
/** The styles say how elements look, so they are needed before that can be changed. */
const tab = ref<Tab>('element');
const wanted = computed(() => (!isPage || !canChange.value || view.value !== 'design' || tab.value === 'element' ? [] : sheetsOf(read(), styles.value).wanted.filter(isWithStyles)));
const fileOf = (path: string) => p.value?.files.find((f) => f.path === path);
const unknown = computed(() => wanted.value.filter((path) => unreadable.has(fileOf(path)?.id ?? '')));
/** The texts of all files that say how the page looks. `whole`: only with every one of them. */
async function allStyles(whole = false): Promise<Files> {
  if (!isPage) return {};
  if (whole) unreadable.clear();
  const needed = () => sheetsOf(read(), styles.value).wanted.filter(isWithStyles);
  const left = () => needed().filter((path) => !unreadable.has(fileOf(path)?.id ?? ''));
  // Files may bring in others, but not without end.
  for (let round = 0; round < 10 && left().length; round++) await Promise.all(left().map(open));
  if (whole && needed().length) throw new Error(`The file ${needed()[0]} says how this part looks, and it cannot be read. Upload it again.`);
  return styles.value;
}
function retry() {
  unreadable.clear();
  wanted.value.forEach(open);
}
watch([wanted, () => p.value?.files], ([paths]) => {
  // Somebody else may have saved another text. It is loaded again unless it was changed here.
  for (const x of Object.values(opened)) if (extra.value.texts[x.path] === x.saved && !isThere(x.id)) forget(x.path);
  if (shown.value !== PAGE && !fileOf(shown.value) && !opened[shown.value]) shown.value = PAGE;
  paths.forEach(open);
  void open(shown.value);
});
function forget(path: string) {
  newerFiles.value = newerFiles.value.filter((x) => x.path !== path);
  delete opened[path];
  delete steps[path];
  follow({ texts: Object.fromEntries(Object.entries(extra.value.texts).filter(([other]) => other !== path)) });
}
/** Something beside the text changed, but that is no step of its own. */
function follow(change: Partial<Extra>) {
  main.value?.follow({ ...extra.value, ...change });
}
function tellText(path: string, text: string) {
  if (extra.value.texts[path] !== text) follow({ texts: { ...extra.value.texts, [path]: text } });
}
/** The files that the page needs, as the server sees it. */
const used = shallowRef<Set<string> | null>(null);
const unused = computed(() => isPage && !!shownFile.value && !!used.value && (isStyles(shown.value) || isScript(shown.value)) && !used.value.has(shown.value));
function use(path: string) {
  const done = read().load(path);
  if (!done) return refuse('This page has no clear end in the text, so the file cannot be added. Write it in the HTML.');
  change(done);
  used.value = new Set([...(used.value ?? []), path]);
}
async function made(file: StageFile) {
  if (!p.value) return;
  tellFiles([...p.value.files.filter((f) => f.path !== file.path), file]);
  use(file.path);
  shown.value = file.path;
  await open(file.path);
  await nextTick();
  editor()?.focus();
}
// ---- passwords that nobody wants ----

/** Whether the page uses the script that leaves them out. */
const withScript = computed(() => isPage && !!fileOf(SCRIPT) && read().scripts(SCRIPT).length > 0);
const settingPasswords = ref(false);
/** All passwords of the page, and a script that does it in the browser. */
async function leaveOut(on: boolean) {
  const handled = (f: StageField): StageField => (isPassword(f.handling) ? { ...f, handling: on ? 'masked_password' : 'password' } : f);
  const had = !!fileOf(SCRIPT);
  settingPasswords.value = true;
  try {
    // One that is there may have been changed.
    if (on && !had) {
      const query = qs({ path: SCRIPT, new: true });
      const file = await apiFile<StageFile>('POST', `${url}/files${query}`, new File([SCRIPT_TEXT], 'form.js'));
      tellFiles([...p.value!.files.filter((f) => f.path !== file.path), file]);
    }
  } catch (e) {
    return void toast.error(e);
  } finally {
    settingPasswords.value = false;
  }
  design.take();
  for (const [name, f] of known) known.set(name, handled(f));
  const now = { ...extra.value, fields: extra.value.fields.map(handled) };
  const there = read().scripts(SCRIPT).length > 0;
  const done = on === there ? null : on ? read().load(SCRIPT) : read().unload(SCRIPT);
  if (done) {
    if (on && had) toast.push(`This page already had ${SCRIPT}, and uses it as it is. Look at what it does.`);
    return change(done, undefined, now);
  }
  set({ fields: now.fields });
  if (on !== there) refuse(on ? 'This page has no clear end in the text, so the script cannot be added. Write it in the HTML.' : `The page still uses ${SCRIPT}. Take it out in Code.`);
}
/** What a step changed in a file goes, and what was typed there since then stays. */
function merge(current: unknown, before: unknown, now: unknown): Extra {
  const [here, from, to] = [current, before, now] as Extra[];
  const texts = { ...here.texts };
  for (const [path, text] of Object.entries(texts)) {
    const [was, is] = [from.texts[path], to.texts[path]];
    // The file may be another one since then.
    if (was === undefined || is === undefined || was === is || from.since[path] !== here.since[path] || to.since[path] !== here.since[path]) continue;
    const [[step], [since]] = [difference(0, was, is), difference(0, was, text)];
    if (!since) texts[path] = is;
    else if (since.to < step.from || since.from > step.to) texts[path] = apply(was, [step, since]);
    // Both changed the same place. Undo in Code brings back what was typed there.
    else texts[path] = is;
  }
  return { ...to, texts, since: here.since };
}
/** How the selected elements are shown while a look for one of their states is changed. */
const pretended = ref('');
const company = ref('#000000');
function tell(change: Partial<Beside>) {
  typing.value = false;
  set(change);
}
function point(to: { html: string; text: string }, sent: { html: string; text: string }) {
  design.take();
  if (html.value !== sent.html || extra.value.text !== sent.text) return refuse('The email was changed meanwhile. Point its links at the campaign again.');
  main.value?.change([{ from: 0, to: html.value.length, insert: to.html }], { ...extra.value, text: to.text });
}
function set(change: Partial<Beside>) {
  const now = { ...extra.value, ...change };
  if (!isEqual(now, extra.value)) main.value?.change([], now);
}
async function go(line: number) {
  shown.value = PAGE;
  await show('code');
  await nextTick();
  main.value?.revealLine(line);
}
/** Shows a place in Code. */
async function goTo(path: string | null, at: number) {
  shown.value = path ?? PAGE;
  await show('code');
  await nextTick();
  editor()?.reveal(at);
  editor()?.focus();
}
function goToInput(name: string) {
  if (view.value === 'design') {
    const input = read().control(name);
    if (input) design.choose(input.at);
    return;
  }
  const input = inspection.value.inputs.find((i) => i.name === name);
  if (input) go(input.line);
}

// ---- a look at the page shortly after each change ----

const inspection = shallowRef<Inspection>({ inputs: [], problems: [], has_form: false, elsewhere: [], files: [] });
const problems = shallowRef<PageProblem[]>([]);
const wrong = computed(() => problems.value.filter((x) => x.rule === undefined || x.rule === null));
const missing = shallowRef<string[]>([]);
const elsewhere = shallowRef<string[]>([]);
/** Of an email: where its links lead, and the text made from its HTML. */
const links = shallowRef<EmailLink[]>([]);
const plain = ref('');
/** What SIPHON sees of the files that come with it. */
const tells = shallowRef<Record<string, Tells>>({});
const files = ref<InstanceType<typeof EmailAttachments> | null>(null);
const fileName = (id: string) => {
  const a = [...extra.value.attachments, ...(p.value?.all ?? [])].find((a) => a.id === id);
  return (a && named(a)) || 'An attachment';
};
/** Files of the page or the email itself. One that comes with an email stands among its attachments. */
const listed = computed(() => (p.value?.files ?? []).filter((f) => ![...extra.value.attachments, ...(p.value?.all ?? [])].some((a) => a.file === f.path)));
/** Every field that was there once: an input that comes back has what was decided about it. */
const known = new Map<string, StageField>();
const suggested = new Map<string, StageField>();
let timer: ReturnType<typeof setTimeout> | undefined;
let looking = false;
let again = false;

/** Fields that somebody decided about. The others follow the suggestions of the server. */
function decided(): StageField[] {
  const now = extra.value.fields;
  const gone = [...known.values()].filter((k) => !now.some((f) => f.name === k.name));
  return [...now, ...gone].filter((f) => !isEqual(f, suggested.get(f.name)));
}
/**
 * What is suggested for an input also depends on those around it. A field that is there already does
 * not become a username, or stop being one, because of them; and a page needs only one.
 */
function settled(seen: StageField[], before: StageField[]): StageField[] {
  const plain = (f: StageField) => f.handling === 'keep' || f.handling === 'username';
  const old = (f: StageField) => before.find((b) => b.name === f.name);
  const named = before.some((b) => b.handling === 'username' && seen.some((f) => f.name === b.name));
  return seen.map((f) => {
    const was = old(f);
    if (was) return plain(was) && plain(f) ? { ...f, handling: was.handling } : f;
    return named && f.handling === 'username' && !known.has(f.name) ? { ...f, handling: 'keep' } : f;
  });
}
function showPage(seen: string | null, text: string) {
  if (text === html.value && seen !== null) design.show(seen, text);
}
async function lookAtEmail(text: string, beside: Extra, view: string) {
  const { subject, attachments } = beside;
  const seen = await api<EmailSeen>('POST', `${url}/view`, { subject, html: text, text: beside.text, attachments, view });
  showPage(seen.html, text);
  if (text !== html.value || beside !== extra.value) return;
  problems.value = seen.problems;
  company.value = seen.colour;
  [links.value, plain.value, tells.value] = [seen.links, seen.plain, seen.tells];
  [missing.value, elsewhere.value] = [seen.missing, seen.elsewhere];
}
async function lookAtAttachment() {
  const now = whole();
  const about = extra.value;
  const seen = await api<AttachmentSeen>('POST', `${url}/attachment/view`, { attachment: now });
  showPage(seen.html, now.html);
  if (now.html !== html.value || about !== extra.value) return;
  [problems.value, company.value, tells.value] = [seen.problems, seen.colour, { [now.id]: seen.tells }];
}
async function look() {
  if (looking) {
    again = true;
    return;
  }
  looking = true;
  const [text, now, chosen, wanted] = [html.value, extra.value, decided(), view.value === 'design' ? 'design' : 'none'];
  const looks = (seenLooks = unsaved());
  try {
    if (isEmail) return await lookAtEmail(text, now, wanted);
    if (isFile) return await lookAtAttachment();
    const seen = await api<Seen>('POST', `${url}/view`, { html: text, fields: chosen, rules: now.rules, styles: looks, view: wanted });
    showPage(seen.html, text);
    // A file that was only opened meanwhile changes nothing.
    if (text === html.value && isEqual(beside(now), beside(extra.value)) && isEqual(looks, unsaved())) {
      for (const { name, label, handling } of seen.inspection.inputs) suggested.set(name, { name, label, handling });
      const fields = settled(seen.fields, now.fields);
      for (const f of fields) if (!chosen.some((c) => c.name === f.name)) suggested.set(f.name, f);
      if (!isEqual(fields, now.fields)) follow({ fields });
      inspection.value = seen.inspection;
      problems.value = seen.problems;
      company.value = seen.colour;
      [missing.value, elsewhere.value, used.value] = [seen.missing, seen.elsewhere, new Set(seen.used)];
    }
  } catch (e) {
    problems.value = (e instanceof ApiError ? e.messages : [String(e)]).map((message) => ({ line: 0, text: message }));
  } finally {
    looking = false;
    if (again) {
      again = false;
      void look();
    }
  }
}
/** Changed files that say how the page looks. */
const unsaved = (): Files => Object.fromEntries(changedFiles.value.filter(({ path }) => isStyles(path) || isDrawing(path)).map(({ path }) => [path, extra.value.texts[path]]));
/** Those of the last look. */
let seenLooks: Files = {};
watch([html, extra], ([text, now], [before, old]) => {
  // A file was only opened.
  if (text === before && isEqual(beside(now), beside(old)) && isEqual(unsaved(), seenLooks)) return;
  for (const f of extra.value.fields) known.set(f.name, f);
  clearTimeout(timer);
  // In Design every change is a whole one.
  timer = setTimeout(look, view.value === 'design' ? 0 : PAUSE);
});
watch([html, cursors], () => {
  clearTimeout(selecting);
  if (view.value === 'design') select();
  else selecting = setTimeout(select, PAUSE);
});
watch(view, async (now, before) => {
  if (before === 'design') design.leave();
  if (now === 'design') {
    if (design.shownText.value !== html.value) design.page.value = null;
    select();
    void look();
  }
  if (now !== 'code') return;
  await nextTick();
  if (cursors.value.length) main.value?.choose(cursors.value);
});

// ---- load and save ----

const contentOf = ({ html, extra }: Edited) => ({ html, extra });
function edited(x: Stage | Email): Edited {
  const { id, version, html, files } = x;
  const none = { ...NOTHING, texts: {}, since: {} };
  if (!('subject' in x)) return { id, version, html, files, name: x.name, all: [], extra: { ...none, fields: x.fields, rules: x.rules } };
  if (isEmail) return { id, version, html, files, name: 'Email', all: [], extra: { ...none, subject: x.subject, text: x.text, attachments: x.attachments } };
  const own = x.attachments.find((a) => a.id === attachmentId);
  if (!own) throw new ApiError(404, { detail: 'Somebody removed this attachment from the email.' });
  const { html: design, ...about } = own;
  // One that somebody wrote without pages has one.
  const pages = /<section[\s>]/i.test(design) ? design : `<section>\n${design.trim()}\n</section>\n`;
  return { id, version, html: pages, files, name: about.name, all: x.attachments, extra: { ...none, about } };
}
const fetchIt = async () => edited(await api<Stage | Email>('GET', url));
const auth = useAuthStore();
// Administrator mode was switched on or off.
watch(() => auth.can.changeLibrary, async () => {
  try {
    s.value = await api<Scenario>('GET', scenarioUrl);
  } catch (e) {
    loadError(e);
  }
});
onMounted(async () => {
  try {
    const [scenario, stage] = await Promise.all([api<Scenario>('GET', scenarioUrl), fetchIt()]);
    saved.value = contentOf(stage);
    ({ html: html.value, extra: extra.value } = saved.value);
    [s.value, p.value] = [scenario, stage];
  } catch (e) {
    loadError(e);
  }
});

/** Rises when the list of files is a newer one. An answer to something older does not bring the old one back. */
let filesTurn = 0;
function tellFiles(files: StageFile[]) {
  filesTurn++;
  if (p.value) p.value = { ...p.value, files };
}
async function savePage(): Promise<boolean> {
  const sent = { html: html.value, extra: extra.value };
  const turn = filesTurn;
  const send = async (version?: number, all = p.value?.all) => {
    const { fields, rules, subject, text, attachments, about } = sent.extra;
    if (about) return edited(await api<Email>('PUT', url, { version, attachments: all!.map((a) => (a.id === about.id ? { ...about, html: sent.html } : a)) }));
    const body = isEmail ? { subject, text, attachments } : { fields, rules };
    return edited(await api<Stage | Email>(isEmail ? 'PUT' : 'PATCH', url, { version, html: sent.html, ...body }));
  };
  let now: Edited;
  try {
    now = await send(p.value?.version);
  } catch (e) {
    if (!(e instanceof ApiError) || e.status !== 409) throw e;
    const theirs = await fetchIt();
    if (!isEqual(contentOf(theirs), saved.value)) {
      newer.value = theirs;
      return false;
    }
    // Only its name, address or service are different, or another part of the same email.
    now = await send(theirs.version, theirs.all);
  }
  p.value = turn === filesTurn || !p.value ? now : { ...now, files: p.value.files };
  saved.value = contentOf(now);
  newer.value = null;
  if (extra.value === sent.extra && !isEqual(beside(sent.extra), beside(saved.value.extra))) follow(beside(saved.value.extra));
  return true;
}
/** Goes to the editor of an attachment. Somebody changes one thing at a time, so the email is saved before. */
async function openAttachment(id: string) {
  design.take();
  if (canChange.value && dirty.value && !(await save())) return;
  await router.push({ name: 'attachment', params: { scenarioId: route.params.scenarioId, attachmentId: id } });
}
/** What somebody else saved in files meanwhile. */
const newerFiles = ref<{ path: string; id: string; text: string }[]>([]);
/** Stores the files that were changed. One that cannot be stored does not hold up the others, or the page. */
async function storeFiles(): Promise<boolean> {
  const changed = changedFiles.value;
  let all = true;
  for (const x of changed) {
    const text = extra.value.texts[x.path];
    const send = (replaces: string | null) => {
      const query = `path=${encodeURIComponent(x.path)}${replaces ? `&replaces=${replaces}` : ''}`;
      return apiFile<StageFile>('POST', `${url}/files?${query}`, new File([text], nameIn(x.path)));
    };
    try {
      let file: StageFile;
      try {
        file = await send(x.id);
      } catch (e) {
        if (!(e instanceof ApiError) || e.status !== 409) throw e;
        const theirs = (await api<StageFile[]>('GET', `${url}/files`)).find((f) => f.path === x.path);
        if (theirs?.id === x.id) throw e;
        if (theirs) {
          const text = await textOf(theirs);
          if (text === null) throw e;
          newerFiles.value = [...newerFiles.value.filter((n) => n.path !== x.path), { path: x.path, id: theirs.id, text }];
          all = false;
          continue;
        }
        // Somebody removed it, but here it is still needed.
        file = await send(null);
      }
      if (p.value) p.value = { ...p.value, files: [...p.value.files.filter((f) => f.path !== x.path), file] };
      Object.assign(x, { id: file.id, saved: text });
      newerFiles.value = newerFiles.value.filter((n) => n.path !== x.path);
    } catch (e) {
      all = false;
      toast.error(e);
    }
  }
  if (changed.length) {
    await loadFiles();
    void look();
  }
  return all;
}
function takeNewerFile({ path, id, text }: { path: string; id: string; text: string }) {
  design.take();
  opened[path] = { id, path, saved: text };
  newerFiles.value = newerFiles.value.filter((x) => x.path !== path);
  change({ edits: [], at: null }, places.value, withTexts({ [path]: text }));
}
let storing: Promise<boolean> | null = null;
/** Whether it is saved now. */
function save(): Promise<boolean> {
  return (storing ??= store().finally(() => (storing = null)));
}
async function store(): Promise<boolean> {
  leaveField()?.focus();
  design.take(true);
  saving.value = true;
  try {
    const all = await storeFiles();
    return (!pageChanged.value || (await savePage())) && all;
  } catch (e) {
    if (e instanceof ApiError && e.code === 'page_problems') {
      problems.value = (e.data as { problems: PageProblem[] }).problems;
      toast.push((e.data as { detail: string }).detail, 'error', 6000);
    } else toast.error(e);
    return false;
  } finally {
    saving.value = false;
  }
}
function takeNewer() {
  design.take();
  if (!newer.value) return;
  p.value = newer.value;
  saved.value = contentOf(newer.value);
  newer.value = null;
  main.value?.change([{ from: 0, to: html.value.length, insert: saved.value.html }], { ...saved.value.extra, texts: extra.value.texts, since: extra.value.since });
}
async function loadFiles() {
  tellFiles(await api<StageFile[]>('GET', `${url}/files`));
}
async function filesChanged(path: string | null) {
  try {
    await loadFiles();
  } catch (e) {
    toast.error(e);
  }
  if (path !== null) {
    // Its text is another one now.
    forget(path);
    if (shown.value === path && !fileOf(path)) shown.value = PAGE;
    void open(shown.value);
  }
  void look();
}

// ---- leaving ----

const leaving = ref(false);
let answer: (choice: 'stay' | 'leave' | 'save') => void = () => {};
async function mayLeave(): Promise<boolean> {
  if (!canChange.value) return true;
  // With the keys of the browser, the cursor is still where somebody types.
  leaveField();
  design.take();
  if (!dirty.value) return true;
  leaving.value = true;
  const choice = await new Promise<'stay' | 'leave' | 'save'>((resolve) => (answer = resolve));
  leaving.value = false;
  return choice === 'leave' || (choice === 'save' && (await save()));
}
onBeforeRouteLeave(mayLeave);
// To another page of the scenario, or only to another view of this one.
onBeforeRouteUpdate((to) => (to.name === route.name && isEqual(to.params, route.params)) || mayLeave());
function unload(e: BeforeUnloadEvent) {
  if (dirty.value || typing.value) e.preventDefault();
}
/** Ctrl+S everywhere. In Design, also what can be done with the selected elements. */
function press({ key, shift, alt, ctrl }: Key): boolean {
  if (ctrl && !alt && !shift && key === 's') {
    if (canChange.value && !leaving.value && (dirty.value || typing.value)) void save();
    return true;
  }
  if (view.value !== 'design' || !canChange.value || leaving.value) return false;
  const back = key === 'z' && !shift;
  if (ctrl && !alt && ['z', 'y'].includes(key)) step(back ? 'undo' : 'redo');
  else if (ctrl && !alt && key === 'k') bar.value?.link();
  else if (ctrl && !alt && !shift && key === 'v') paste();
  else if (!found.value) return false;
  else if (ctrl && !alt && !shift && key === 'c') remember();
  else if (ctrl && !alt && !shift && key === 'x') {
    if (remember()) remove();
  } else if (ctrl && !alt && !shift && key === 'd') {
    if (!fixed.value) double();
  } else if (ctrl) return false;
  else if (alt && key === 'arrowup') {
    if (!first.value) up();
  } else if (alt && key === 'arrowdown') {
    if (!last.value) down();
  } else if (alt) return false;
  else if (key === 'escape') around();
  // Whoever just wanted to type means the text and not the element.
  else if (design.waits() && ['enter', 'delete', 'backspace'].includes(key)) return true;
  else if (key === 'enter') design.type(found.value.at);
  else if (key === 'delete' || key === 'backspace') {
    if (!fixed.value) remove();
  } else if (key.startsWith('arrow') && isFree.value) {
    const [far, up] = [shift ? 5 : 1, key === 'arrowup' || key === 'arrowleft'];
    const by = up ? -far : far;
    act(key === 'arrowup' || key === 'arrowdown' ? nudge(0, by) : nudge(by, 0));
  } else if (key.startsWith('arrow')) {
    const { before, after, inside, path } = found.value;
    const to = { arrowup: before, arrowdown: after, arrowright: inside, arrowleft: path.at(-2)?.at }[key];
    if (to != null && shift) design.extend(to);
    else if (to != null) design.choose(to);
  } else return false;
  return true;
}
function key(e: KeyboardEvent) {
  const pressed = { key: e.key.toLowerCase(), shift: e.shiftKey, alt: e.altKey, ctrl: e.ctrlKey || e.metaKey };
  const on = e.target instanceof Element ? e.target : document.body;
  // Fields have an Undo of their own, and a selected text is copied as a text.
  const typing = !!on.closest('input, textarea, [contenteditable="true"], .cm-editor');
  const free = on === document.body;
  if (pressed.ctrl ? typing && pressed.key !== 's' : !free) return;
  if (['c', 'x'].includes(pressed.key) && String(window.getSelection())) return;
  if (press(pressed)) e.preventDefault();
}
window.addEventListener('beforeunload', unload);
window.addEventListener('keydown', key);
onBeforeUnmount(() => {
  own.leave();
  clearTimeout(timer);
  clearTimeout(selecting);
  window.removeEventListener('beforeunload', unload);
  window.removeEventListener('keydown', key);
});
</script>

<script lang="ts">
type Copied = { tag: string; html: string };
let copied: { by: string | undefined; all: Copied[] } = { by: undefined, all: [] };
</script>

<style lang="scss" src="@/editor/editor.scss"></style>
