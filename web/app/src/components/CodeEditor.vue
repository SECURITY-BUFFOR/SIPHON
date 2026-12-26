<template>
  <div ref="host" class="code-editor-cm" />
</template>

<script setup lang="ts">
// CodeMirror for the text of a page and its files. What belongs to the text, such as its fields,
// can be kept beside it in `extra`: then Undo goes back over both.
import { onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { Compartment, EditorSelection, EditorState, MapMode, StateEffect, StateField, Transaction, type Extension } from '@codemirror/state';
import { EditorView, keymap, lineNumbers, highlightActiveLine, highlightActiveLineGutter, drawSelection, dropCursor, highlightSpecialChars } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, indentWithTab, invertedEffects, isolateHistory, redo, redoDepth, undo, undoDepth } from '@codemirror/commands';
import { bracketMatching, foldGutter, foldKeymap, indentOnInput, syntaxHighlighting, HighlightStyle } from '@codemirror/language';
import { closeBrackets, closeBracketsKeymap, autocompletion, completionKeymap } from '@codemirror/autocomplete';
import { searchKeymap, highlightSelectionMatches } from '@codemirror/search';
import { lintGutter, lintKeymap, setDiagnostics } from '@codemirror/lint';
import { html } from '@codemirror/lang-html';
import { css } from '@codemirror/lang-css';
import { javascript } from '@codemirror/lang-javascript';
import { tags as t } from '@lezer/highlight';
import { difference, type Edit } from '@/editor/edits';
import type { Language } from '@/util/files';

const props = defineProps<{
  modelValue: string;
  language: Language;
  /** What it is, for people who hear it. */
  label: string;
  readonly?: boolean;
  extra?: unknown;
  /**
   * For a step that Undo takes back after `extra` was changed by something that is no step: returns
   * what stands there then. It led from `before` to `now`.
   */
  merge?: (current: unknown, before: unknown, now: unknown) => unknown;
  /** Marked in their lines. */
  problems?: { line: number; text: string }[];
}>();
const emit = defineEmits<{
  'update:modelValue': [text: string];
  'update:extra': [extra: unknown];
  history: [steps: { undo: boolean; redo: boolean }];
  /** The places of all cursors, the main one first. */
  cursors: [positions: number[]];
  /** The text changed: tells where a place in the text before is now, and whether what stood there is gone. */
  moved: [where: (at: number) => number, gone: (at: number) => boolean];
}>();

const host = ref<HTMLElement>();
let view: EditorView | null = null;
const editable = new Compartment();
/** `before`: what stood beside the text when this step began. */
type Beside = { now: unknown; before: unknown };
const setExtra = StateEffect.define<Beside>();
const after = (value: unknown, tr: Transaction) => tr.effects.reduce((v, e) => (e.is(setExtra) ? (v === e.value.before || !props.merge ? e.value.now : props.merge(v, e.value.before, e.value.now)) : v), value);
const extraField = StateField.define<unknown>({
  create: () => props.extra,
  update: after,
});

const theme = EditorView.theme({
  '&': { height: '100%', fontSize: '13px', color: 'rgb(var(--v-theme-on-surface))', backgroundColor: 'rgb(var(--v-theme-surface))' },
  '.cm-scroller': { fontFamily: 'var(--ax-mono)', lineHeight: '1.6' },
  '.cm-content': { caretColor: 'rgb(var(--v-theme-on-surface))', padding: '8px 0' },
  '.cm-cursor, .cm-dropCursor': { borderLeft: '2px solid rgb(var(--v-theme-on-surface))' },
  '&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection': { backgroundColor: 'rgba(var(--v-theme-primary), 0.45) !important' },
  // Not see-through: text that is scrolled to the side passes below it.
  '.cm-gutters': { background: 'linear-gradient(rgba(var(--v-theme-on-surface), 0.03) 0 0), rgb(var(--v-theme-surface))', color: 'rgba(var(--v-theme-on-surface), 0.62)', borderRight: '1px solid var(--ax-line)' },
  '.cm-activeLine': { backgroundColor: 'rgba(var(--v-theme-on-surface), 0.035)' },
  '.cm-activeLineGutter': { backgroundColor: 'rgba(var(--v-theme-on-surface), 0.06)', color: 'rgb(var(--v-theme-on-surface))' },
  '.cm-matchingBracket': { backgroundColor: 'rgba(var(--v-theme-primary), 0.2)', outline: 'none' },
  '.cm-selectionMatch': { backgroundColor: 'rgba(var(--v-theme-primary), 0.12)' },
  '.cm-tooltip': { backgroundColor: 'rgb(var(--v-theme-surface))', border: '1px solid var(--ax-line)', fontFamily: 'var(--ax-font)' },
  '.cm-tooltip-autocomplete > ul > li[aria-selected]': { backgroundColor: 'rgb(var(--v-theme-primary))', color: 'rgb(var(--v-theme-on-primary))' },
  '.cm-diagnostic': { fontFamily: 'var(--ax-font)', fontSize: '13px' },
  '.cm-panels': { backgroundColor: 'rgb(var(--v-theme-surface))', color: 'rgb(var(--v-theme-on-surface))' },
  '.cm-foldPlaceholder': { backgroundColor: 'rgba(var(--v-theme-on-surface), 0.1)', border: 'none', color: 'inherit' },
});

// Colours chosen to read in both themes; tags dimmed, values and attributes distinct.
const highlight = HighlightStyle.define([
  { tag: [t.tagName, t.angleBracket], color: 'rgb(var(--v-theme-code-tag))' },
  { tag: t.attributeName, color: 'rgb(var(--v-theme-info))' },
  { tag: [t.attributeValue, t.string], color: 'rgb(var(--v-theme-success))' },
  { tag: [t.comment, t.meta], color: 'rgba(var(--v-theme-on-surface), 0.65)', fontStyle: 'italic' },
  { tag: [t.propertyName], color: 'rgb(var(--v-theme-info))' },
  { tag: [t.number, t.unit, t.bool, t.null, t.atom], color: 'rgb(var(--v-theme-warning))' },
  { tag: [t.keyword, t.definitionKeyword, t.modifier, t.operatorKeyword], color: 'rgb(var(--v-theme-code-keyword))' },
  { tag: [t.className, t.labelName], color: 'rgb(var(--v-theme-warning))' },
  { tag: [t.variableName, t.definition(t.variableName)], color: 'rgb(var(--v-theme-on-surface))' },
  { tag: t.invalid, color: 'rgb(var(--v-theme-error))' },
]);

// The usual ones without CR.
const SPECIAL = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\u00ad\u061c\u200b\u200e\u200f\u2028\u2029\u202d\u202e\u2066\u2067\u2069\ufeff\ufff9-\ufffc]/g;

const LANGUAGES: Record<Language, () => Extension> = { html, css, js: javascript, text: () => [] };

/** The text as this editor told it. Another one comes from elsewhere. */
let told = props.modelValue ?? '';
watch(
  () => props.modelValue ?? '',
  (now) => {
    if (view && now !== told) view.dispatch({ changes: difference(0, told, now), annotations: isolateHistory.of('full') });
  },
);

onMounted(() => {
  told = props.modelValue ?? '';
  const extensions: Extension[] = [
    lineNumbers(),
    highlightActiveLineGutter(),
    // Positions are those of the text, so CR stays a character of its line. It is not shown.
    EditorState.lineSeparator.of('\n'),
    highlightSpecialChars({ specialChars: SPECIAL }),
    history(),
    EditorState.allowMultipleSelections.of(true),
    extraField,
    invertedEffects.of((tr) => {
      if (!tr.effects.some((e) => e.is(setExtra))) return [];
      const now = tr.startState.field(extraField);
      return [setExtra.of({ now, before: after(now, tr) })];
    }),
    foldGutter(),
    drawSelection(),
    dropCursor(),
    indentOnInput(),
    bracketMatching(),
    closeBrackets(),
    autocompletion(),
    highlightActiveLine(),
    highlightSelectionMatches(),
    keymap.of([...closeBracketsKeymap, ...defaultKeymap, ...searchKeymap, ...historyKeymap, ...foldKeymap, ...completionKeymap, ...lintKeymap, indentWithTab]),
    LANGUAGES[props.language](),
    syntaxHighlighting(highlight),
    theme,
    editable.of([EditorState.readOnly.of(!!props.readonly)]),
    EditorView.contentAttributes.of({ 'aria-label': props.label }),
    lintGutter(),
    EditorView.updateListener.of((u) => {
      if (u.docChanged) emit('update:modelValue', (told = u.state.doc.toString()));
      const [before, now] = [u.startState.field(extraField), u.state.field(extraField)];
      if (before !== now) emit('update:extra', now);
      emit('history', { undo: undoDepth(u.state) > 0, redo: redoDepth(u.state) > 0 });
      if (u.docChanged) {
        const place = (at: number) => Math.min(at, u.changes.length);
        emit('moved', (at) => u.changes.mapPos(place(at), 1), (at) => u.changes.mapPos(place(at), 1, MapMode.TrackAfter) === null);
      }
      if (!u.docChanged && !u.selectionSet) return;
      const { ranges, main } = u.state.selection;
      emit('cursors', [main.head, ...ranges.filter((r) => r !== main).map((r) => r.head)]);
    }),
  ];
  view = new EditorView({ parent: host.value!, state: EditorState.create({ doc: props.modelValue ?? '', extensions }) });
});
onBeforeUnmount(() => {
  view?.destroy();
  view = null;
});

watch(
  () => props.problems,
  (list) => {
    if (!view) return;
    const { doc } = view.state;
    const marks = (list ?? []).filter((p) => p.line > 0).map((p) => {
      const l = doc.line(Math.min(p.line, doc.lines));
      const from = l.from + l.text.search(/\S|$/);
      return { from, to: l.to, severity: 'error' as const, message: p.text };
    });
    view.dispatch(setDiagnostics(view.state, marks.sort((a, b) => a.from - b.from)));
  },
);
watch(
  () => props.readonly,
  (ro) => view?.dispatch({ effects: editable.reconfigure([EditorState.readOnly.of(!!ro)]) }),
);

const cursorsAt = (places: number[]) => EditorSelection.create(places.map((at) => EditorSelection.cursor(at)));
/** Changes the text, what is beside it, or both, as one step for Undo. The cursors go to `places`, the main one to the first. */
function change(edits: Edit[], extra?: unknown, places: number[] = []) {
  const before = view?.state.field(extraField);
  view?.dispatch({
    changes: edits,
    effects: extra === undefined ? [] : setExtra.of({ now: extra, before }),
    selection: places.length ? cursorsAt(places) : undefined,
    annotations: isolateHistory.of('full'),
  });
}
/** Changes what is beside the text because the text changed: that is no step of its own. */
function follow(extra: unknown) {
  view?.dispatch({ effects: setExtra.of({ now: extra, before: view.state.field(extraField) }), annotations: Transaction.addToHistory.of(false) });
}
/** Selects a part of the text and shows it. */
function reveal(from: number, to = from) {
  view?.dispatch({ selection: EditorSelection.single(from, to), effects: EditorView.scrollIntoView(from, { y: 'center' }) });
}
/** Puts a cursor at each place and shows the first. */
function choose(places: number[]) {
  view?.dispatch({ selection: cursorsAt(places), effects: EditorView.scrollIntoView(places[0], { y: 'center' }) });
}
function revealLine(line: number) {
  if (view) reveal(view.state.doc.line(Math.max(1, Math.min(line, view.state.doc.lines))).from);
  view?.focus();
}
defineExpose({ change, choose, follow, reveal, revealLine, undo: () => view && undo(view), redo: () => view && redo(view), focus: () => view?.focus() });
</script>

<style scoped>
.code-editor-cm { height: 100%; min-height: 0; overflow: hidden; }
.code-editor-cm :deep(.cm-editor) { height: 100%; outline: none; }
</style>
