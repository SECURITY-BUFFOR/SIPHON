/** How elements look, changed in the page and in its files with styles, as text. */
import { fileAt, folderOf, moveAddresses } from './addresses';
import { apply, type Edit } from './edits';
import { Steps, type Several } from './several';
import { alike, shownAt, stateOf, withState, type State } from './selectors';
import { addRule, both, covers, fits, imports, rules, sameMedia, setIn, written, type Import, type Rule, type Without } from './styles';
import { Source } from './source';

/** The texts of files with styles, by their paths. */
export type Files = Record<string, string>;
export type Sheet = {
  /** The file; `null` when it stands in the page. */
  path: string | null;
  /** Where its text begins in the page. */
  from: number;
  text: string;
  rules: Rule[];
} & How;
/** Under which conditions it counts. */
type How = Omit<Import, 'address'>;
/** Styles may bring in others, but not themselves. */
const DEEP = 5;

/** The styles of a page, in the order in which they count. `wanted`: files that it needs and that are not among these. `drawn`: also those in drawings. */
export function sheetsOf(source: Source, files: Files, drawn = false): { sheets: Sheet[]; wanted: string[] } {
  const sheets: Sheet[] = [];
  const wanted = new Set<string>();
  const add = (sheet: Omit<Sheet, 'rules'>, folder: string, above: string[]) => {
    const { media, layered, supports } = sheet;
    for (const i of imports(sheet.text)) bring(fileAt(i.address, folder), { media: both(media, i.media), layered: layered || i.layered, supports: [...supports, ...i.supports] }, above);
    sheets.push({ ...sheet, rules: rules(sheet.text) });
  };
  const bring = (path: string | null, how: How, above: string[]) => {
    if (!path || above.includes(path) || above.length >= DEEP) return;
    if (!Object.hasOwn(files, path)) wanted.add(path);
    else add({ path, from: 0, text: files[path], ...how }, folderOf(path), [...above, path]);
  };
  for (const { from, text, href, media } of source.styles(drawn)) {
    const how = { media, layered: false, supports: [] };
    if (text === null) bring(fileAt(href ?? ''), how, []);
    else add({ path: null, from, text, ...how }, '', []);
  }
  return { sheets, wanted: [...wanted] };
}

/** What a look is for: only the selected elements (`null`), or all that this selector is about. `media`: where a rule stands that is changed itself. */
export type Scope = { selector: string | null; media: string | null };
export type When = { state: State; phone: boolean };
export const PHONES = '(max-width: 600px)';
/** `TABLET`: what counts there is not only for phones. */
export const [WIDE, TABLET, SMALL] = [1280, 820, 390];

const asked = new Map<string, boolean>();
function supported(what: string): boolean {
  const known = asked.get(what) ?? (typeof CSS !== 'undefined' && CSS.supports(what));
  asked.set(what, known);
  return known;
}
/** Whether a rule counts on any screen, as far as anybody can say here. */
export const possible = (sheet: Sheet, rule: Rule) => !rule.unsure && [...sheet.supports, ...rule.supports].every(supported);
export const shows = (sheet: Sheet, rule: Rule, width: number) => possible(sheet, rule) && shownAt(sheet.media, width) && shownAt(rule.media, width);
export const onPhones = (sheet: Sheet, rule: Rule) => shows(sheet, rule, SMALL) && !shows(sheet, rule, TABLET) && !shows(sheet, rule, WIDE);
export type Target = { sheet: Sheet; rule: Rule };
/** The rules in which the look of these elements stands. */
export function targets(sheets: Sheet[], { selector, media }: Scope, { state, phone }: When): Target[] {
  if (selector === null) return [];
  const about = withState(selector, state);
  const meant = (sheet: Sheet, rule: Rule) => {
    if (phone) return onPhones(sheet, rule);
    return shows(sheet, rule, WIDE) && (media === null ? shows(sheet, rule, SMALL) : sameMedia(rule.media, media));
  };
  return sheets.flatMap((sheet) => sheet.rules.filter((rule) => alike(rule.selector, about) && meant(sheet, rule)).map((rule) => ({ sheet, rule })));
}

type Styles = Record<string, string | null>;
/** The company's colour and the like are only known in the page. */
const inPageOnly = (styles: Styles) => Object.values(styles).some((v) => v?.includes('{{'));

/** A page and its files while they are changed. */
class Work {
  readonly steps: Steps;
  private readonly before: Files;
  constructor(html: string, public files: Files, readonly without?: Without) {
    this.steps = new Steps(new Source(html));
    this.before = files;
  }
  sheets = () => sheetsOf(this.steps.source, this.files).sheets;
  html(edits: Edit[]) {
    this.steps.next(() => ({ edits, at: null }));
  }
  changed(): Files {
    return Object.fromEntries(Object.entries(this.files).filter(([path, text]) => text !== this.before[path]));
  }

  add(selector: string, media: string | null, styles: Record<string, string>, important: boolean): boolean {
    const last = this.steps.source.styles().at(-1);
    const edits = last && last.text !== null && !last.media ? addRule(last.text, selector, media, styles, important) : null;
    if (edits) {
      this.html(edits.map((e) => ({ ...e, from: e.from + last!.from, to: e.to + last!.from })));
      return true;
    }
    const rule = written(selector, styles, important);
    return !!this.steps.next((source) => source.addStyles(media === null ? rule : `@media ${media} {\n  ${rule}\n}`));
  }

  /** Changes the look of all that a selector is about. */
  set(scope: Scope, when: When, styles: Styles, important = false): boolean {
    const found = targets(this.sheets(), scope, when).filter((t, i, all) => t.sheet.path === null || all.findIndex((o) => o.sheet.path === t.sheet.path && o.rule.from === t.rule.from) === i);
    const more: Record<string, string> = {};
    const plan = new Map<Target, Styles>();
    for (const [name, value] of Object.entries(styles)) {
      const having = found.filter(({ rule }) => rule.list.some((d) => d.name === name || covers(d.name, name) || covers(name, d.name)));
      const there = value === null ? having : [having.at(-1) ?? found.at(-1)].filter((t) => t !== undefined);
      for (const target of there) plan.set(target, { ...plan.get(target), [name]: value });
      // What another rule about the same insists on would still count more.
      if (value !== null) {
        for (const target of having) {
          const more = there.includes(target) ? [] : target.rule.list.filter((d) => d.important && (d.name === name || covers(name, d.name)));
          for (const d of more) plan.set(target, { ...plan.get(target), [d.name]: null });
        }
      }
      if (value !== null && !there.length) more[name] = value;
    }
    const edits: Edit[] = [];
    const inFiles: Record<string, Edit[]> = {};
    for (const [{ sheet, rule }, now] of plan) {
      // Addresses in a file begin at that file.
      const said = Object.entries(now).map(([name, value]) => [name, value && moveAddresses(value, '', folderOf(sheet.path ?? ''))]);
      const own = setIn(sheet.text, rule, Object.fromEntries(said), important, this.without);
      if (sheet.path !== null && inPageOnly(now)) return false;
      if (!own) {
        if (Object.values(now).includes(null)) return false;
        // Something in this rule has no end, so nothing can be added to it.
        for (const [name, value] of Object.entries(now)) if (value !== null) more[name] = value;
      } else if (sheet.path === null) edits.push(...own.map((e) => ({ ...e, from: e.from + sheet.from, to: e.to + sheet.from })));
      else (inFiles[sheet.path] ??= []).push(...own);
    }
    const empty = () => this.steps.source.styles().map((s) => s.text !== null && !s.text.trim());
    const before = empty();
    this.html(edits);
    this.files = { ...this.files, ...Object.fromEntries(Object.entries(inFiles).map(([path, own]) => [path, apply(this.files[path], own)])) };
    if (Object.keys(more).length) return this.add(withState(scope.selector!, when.state), when.phone ? PHONES : scope.media, more, important);
    // Styles that say nothing any more go.
    const gone = empty().flatMap((now, i) => (now && !before[i] ? [i] : []));
    for (const i of gone.reverse()) this.steps.next((source) => source.remove(source.styles()[i].at));
    return true;
  }
}

const LOOK = /^look-\d+$/;
/**
 * The names of the looks of these elements. No others have them, and each element has only one: with
 * two of them, one would count more whatever is changed in the other. `empty`: also those that have none get one.
 */
function looksOf(work: Work, places: number[], empty: boolean): string[] | null {
  const { steps } = work;
  const looks = (place: number) => [...new Set(steps.source.classes(steps.where(place)).filter((c) => LOOK.test(c)))];
  const alikes = new Map<string, number[]>();
  for (const place of places) {
    const key = looks(place).join(' ');
    alikes.set(key, [...(alikes.get(key) ?? []), place]);
  }
  const names: string[] = [];
  for (const [key, own] of alikes) {
    const old = key.split(' ').filter(Boolean);
    if (!old.length && !empty) continue;
    const now = new Set(own.map(steps.where));
    if (old.length === 1 && steps.source.withClass(old[0]).every((at) => now.has(at))) {
      names.push(old[0]);
      continue;
    }
    const used = [steps.source.html, ...Object.values(work.files)].flatMap((text) => [...text.matchAll(/look-(\d{1,6})\b/g)].map((m) => Number(m[1])));
    const name = `look-${1 + used.reduce((most, n) => Math.max(most, n), 0)}`;
    // Copies of an element share its look until one of them is changed.
    for (const { rule, sheet } of work.sheets().flatMap((sheet) => sheet.rules.map((rule) => ({ rule, sheet })))) {
      const { base, state } = stateOf(rule.selector);
      if (!state || !old.some((c) => base === `.${c}`) || !rule.list.length) continue;
      if (!work.add(withState(`.${name}`, state), both(sheet.media, rule.media), Object.fromEntries(rule.list.map((d) => [d.name, d.value])), true)) return null;
    }
    for (const place of own) steps.next((s) => s.setAttribute(steps.where(place), 'class', [...s.classes(steps.where(place)).filter((c) => !old.includes(c)), name].join(' ')));
    names.push(name);
  }
  return names;
}

/** Changes the look of these elements themselves, or of all that they stand for. */
function change(work: Work, places: number[], scope: Scope, when: When, styles: Styles): boolean {
  if (!Object.values(styles).every((v) => v === null || fits(v))) return false;
  if (scope.selector !== null) return work.set(scope, when, styles);
  const { steps } = work;
  if (when.state === 'normal' && !when.phone) return places.every((place) => steps.next((s) => s.setStyles(steps.where(place), styles, work.without)));
  const names = looksOf(work, places, Object.values(styles).some((v) => v !== null));
  if (!names) return false;
  for (const name of names) {
    // It has to count more than the style of the element itself.
    if (!work.set({ selector: `.${name}`, media: null }, when, styles, true)) return false;
    if (work.sheets().some((s) => s.rules.some((r) => stateOf(r.selector).base === `.${name}`))) continue;
    for (const at of steps.source.withClass(name).reverse()) steps.next((s) => s.setAttribute(at, 'class', s.classes(at).filter((c) => c !== name).join(' ') || null));
  }
  return true;
}

export type Restyled = Several & { files: Files };
export type Look = { when: When; styles: Styles };
/**
 * Changes how elements look, in several states if need be. The texts of files that change are in
 * `files`. Returns `null` when it is not possible.
 */
export function restyle(html: string, files: Files, places: number[], scope: Scope, looks: Look[], without?: Without): Restyled | null {
  const work = new Work(html, files, without);
  if (!places.length || !looks.every(({ when, styles }) => change(work, places, scope, when, styles))) return null;
  const all = places.map(work.steps.where);
  return { edits: work.steps.edits(), at: all[0], from: places, all, files: work.changed() };
}
