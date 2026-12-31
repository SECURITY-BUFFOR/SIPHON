/**
 * Changes to one element of a page, as edits of its text. The text is the only copy of a page, so
 * whatever is not changed stays as it was written. An element is named by `at`: where its start
 * tag begins.
 */
import { WHOLE, type Around } from './blocks';
import { fresh, type Fresh, type New } from './fresh';
import { isPrinted, printed } from './paper';
import {
  AS_WRITTEN, ATTRIBUTE, CONTROLS, DRAWN_TEXT, elements, FIXED, HTML, inQuotes, inText, isElement, isText, meaning, nameOf, read, REFERS, ROWS, SPACE, SPACES,
  PAPER, TEXTLESS, valueOf, VOID, WEB, type Child, type Element, type Parent, type Places, type TextNode,
} from './html';
import { apply, difference, type Edit } from './edits';
import { split } from './selectors';
import { inline, rules, setInline, type Without } from './styles';
import { spell, typedIn, type Typed, type Word } from './words';
import { isStyles } from '../util/files';
import { filePath } from '../util/scenario';

export type { Ready } from './blocks';
export type { New } from './fresh';
export { apply, type Edit } from './edits';

/** `at` is where the element stands afterwards; `null` when it is gone. `other`: one that changed places with it. */
export type Change = { edits: Edit[]; at: number | null; other?: { from: number; to: number } };
export type Found = {
  at: number;
  tag: string;
  attributes: Record<string, string>;
  /** What can be read in it. Several when there are other elements between them. */
  texts: string[];
  /** From the outermost element down to this one. */
  path: { at: number; tag: string }[];
  /** The elements next to it, and the first one in it. */
  before: number | null;
  after: number | null;
  inside: number | null;
};
/** A place between elements: in an element or on the page (`null`), in front of another one or at the end. */
export type Spot = {
  into: number | null;
  before: number | null;
  /** An element that stands there already, when what is around both has no tag in the text. */
  beside?: number;
};
/** An element as the list of layers shows it. */
export type Layer = { at: number; tag: string; attributes: Record<string, string>; depth: number; /** How many layers stand directly in it. */ inside: number; text: string };

/** Not worth a layer: nobody sees them, or they belong to what is around them. */
const NO_LAYER = new Set(['head', 'title', 'meta', 'link', 'base', 'style', 'script', 'template', 'noscript', 'br', 'wbr', 'option', 'optgroup', 'source', 'param', 'track', 'col', 'colgroup']);
/** They belong to what is around them, and to its beginning. */
const ONLY_THERE = new Set(['legend', 'summary', 'caption', 'figcaption']);
/** Elements that only hold others together. */
const BOXES = new Set(['div', 'section', 'article', 'main', 'header', 'footer', 'aside', 'nav', 'center']);

/** Whether a form is sent with it. */
const sends = (e: Element) => (e.tagName === 'button' ? !['button', 'reset'].includes(valueOf(e, 'type')?.toLowerCase() ?? '') : e.tagName === 'input' && ['submit', 'image'].includes(valueOf(e, 'type')?.toLowerCase() ?? ''));
/** Such a button, also in a box that has nothing else. */
function onlySends(e: Element): boolean {
  let now: Element | undefined = e;
  while (now && !sends(now)) {
    const inside: Child[] = now.childNodes.filter((n) => !(isText(n) && !n.value.replace(SPACES, '')));
    now = inside.length === 1 && isElement(inside[0]) ? inside[0] : undefined;
  }
  return !!now;
}

/** What kind of element a new part is. */
const tagOf = (what: New) => (what === 'sheet' ? 'section' : 'p');

type Place = { from: number; /** Behind the start tag. */ open: number; close: number; to: number; ended: boolean };
type Attribute = { name: string; from: number; to: number; /** It ends with `=`. */ open: boolean };

export class Source {
  readonly html: string;
  private readonly doc: Parent;
  private readonly known = new Map<number, Element>();
  /** Tags that crossed others: the browser makes several elements of one. */
  private readonly crossed = new Set<number>();
  private own: string | null = null;
  /** Where the end tags of the whole page begin. The browser counts them to a last element that has none itself. */
  private readonly end: number;

  /** `places`: what can stand in what. */
  constructor(html: string, private readonly places: Places = WEB) {
    this.html = html;
    this.end = html.length - (/(?:<\/(?:body|html)[^<>]*>\s*)+$/i.exec(html.slice(-1000))?.[0].length ?? 0);
    this.doc = read(html);
    for (const e of elements(this.doc)) {
      const at = e.sourceCodeLocation?.startTag?.startOffset;
      if (at === undefined) continue;
      if (this.known.has(at)) this.crossed.add(at);
      else this.known.set(at, e);
    }
  }

  /** Another text of the same kind. */
  with(html: string): Source {
    return new Source(html, this.places);
  }

  /** The element whose start tag begins here. */
  find(at: number): Found | null {
    const e = this.known.get(at);
    if (!e) return null;
    const path = [];
    for (let p: Parent | null = e; p && isElement(p); p = p.parentNode) {
      const from = p.sourceCodeLocation?.startTag?.startOffset;
      if (from !== undefined) path.unshift({ at: from, tag: p.tagName });
    }
    const first = [...elements(e)].find((x) => x.sourceCodeLocation?.startTag);
    return {
      at,
      tag: e.tagName,
      attributes: Object.fromEntries(e.attrs.map((a) => [nameOf(a), a.value])),
      texts: this.texts(e).map((t) => this.shown(e, t.text)),
      path,
      before: this.neighbour(e, -1)?.sourceCodeLocation?.startTag?.startOffset ?? null,
      after: this.neighbour(e, 1)?.sourceCodeLocation?.startTag?.startOffset ?? null,
      inside: first?.sourceCodeLocation?.startTag?.startOffset ?? null,
    };
  }

  /** The innermost element at this position. */
  around(position: number): Found | null {
    let inner: number | null = null;
    for (const [at, e] of this.known) {
      if (at <= position && position < this.place(e).to && (inner === null || at > inner)) inner = at;
    }
    return inner === null ? null : this.find(inner);
  }

  /** The first element that people see. */
  first(): Found | null {
    const unseen = new Set(['html', 'head', 'body', 'title', 'meta', 'link', 'base', 'style', 'script', 'template', 'noscript']);
    for (const [at, e] of this.known) if (!unseen.has(e.tagName)) return this.find(at);
    return null;
  }

  /** The first form field with this name. */
  control(name: string): Found | null {
    for (const [at, e] of this.known) if (CONTROLS.has(e.tagName) && valueOf(e, 'name') === name) return this.find(at);
    return null;
  }

  /** Gives a field another name, in all of its elements: the answers to one question share it. */
  rename(at: number, name: string): Change | null {
    const e = this.known.get(at);
    const old = e && valueOf(e, 'name');
    if (!e || !name || name === old) return null;
    const same = old ? [...this.known.values()].filter((x) => CONTROLS.has(x.tagName) && valueOf(x, 'name') === old) : [e];
    const edits = same.flatMap((x) => this.attributeEdits(x, 'name', name));
    const before = edits.filter((x) => x.from < at);
    return { edits, at: at + before.reduce((sum, x) => sum + x.insert.length - (x.to - x.from), 0) };
  }

  /** `part` counts the texts of the element. */
  setText(at: number, text: string, part = 0): Change | null {
    const e = this.known.get(at);
    const old = e && this.texts(e)[part];
    if (!e || !old || text === this.shown(e, old.text)) return null;
    const raw = this.html.slice(old.from, old.to);
    // The spaces around it keep it apart from its neighbours. The browser drops the first line end of a `pre`.
    const [before, after] = AS_WRITTEN.has(e.tagName) ? [text.startsWith('\n') ? '\n' : '', ''] : [raw.match(/^[\t\n\f\r ]*/)?.[0] ?? '', raw.trim() ? (raw.match(/[\t\n\f\r ]*$/)?.[0] ?? '') : ''];
    const edits = [{ from: old.from, to: old.to, insert: before + inText(text) + after }];
    // The browser moves some texts elsewhere, such as those between the cells of a table.
    if (text.replace(SPACES, '')) {
      const now = this.with(apply(this.html, edits)).find(at);
      if (now?.texts[part] !== this.shown(e, text) || now.texts.length !== this.texts(e).length) return null;
    }
    return { edits, at };
  }

  /** The text that people change when they type at this element. */
  typed(at: number): Typed | null {
    const e = this.known.get(at);
    const typed = e ? typedIn(e) : null;
    return typed && this.whole(this.known.get(typed.at)!) ? typed : null;
  }

  /** The same, if everything that somebody types there can be kept. */
  begins(at: number): Typed | null {
    const typed = this.typed(at);
    const words = (e: Element): Word[] =>
      e.childNodes.flatMap((n): Word[] => {
        if (isText(n)) return [n.value];
        if (!isElement(n)) return 'data' in n ? [{ note: n.data }] : [];
        const place = n.sourceCodeLocation!.startTag!.startOffset;
        return [typed!.still.includes(place) ? { at: place } : { at: place, words: words(n) }];
      });
    return typed && this.type(typed.at, [[...words(this.known.get(typed.at)!), 'x']]) ? typed : null;
  }

  /** Puts what was typed into the element. With more than one part, the others begin new elements behind it. `null`: that is not possible. */
  type(at: number, parts: Word[][]): Change | null {
    const e = this.known.get(at);
    const typed = this.typed(at);
    if (!e || typed?.at !== at || !Array.isArray(parts) || !parts.length) return null;
    const { close, to, open } = this.place(e);
    // The browser leaves out the first line end of a `pre`.
    const from = e.childNodes[0]?.sourceCodeLocation?.startOffset ?? open;
    const written = {
      slice: (a: number, b: number) => this.html.slice(a, b),
      place: (x: Element) => this.place(x),
      end: (n: Child) => this.endOf(n),
      style: (x: Element, styles: Record<string, string | null>) => {
        const before = valueOf(x, 'style') ?? '';
        const now = setInline(before, styles);
        return now === before ? undefined : now;
      },
      ending: (x: Element) => this.ending(x),
      startTag: (x: Element, attributes: Record<string, string | null>) => {
        const start = this.place(x);
        const edits = Object.entries(attributes).flatMap(([name, value]) => this.attributeEdits(x, name, value));
        return apply(this.html.slice(start.from, start.open), edits.map((y) => ({ ...y, from: y.from - start.from, to: y.to - start.from })));
      },
    };
    for (const [closed, kept] of [[false, true], [true, true], [false, false], [true, false]]) {
      const all = spell(e, typed.still, parts, closed, kept, written);
      if (!all) return null;
      const [own, ...others] = all.filter((x, i) => !i || x.html.replace(/<br>|&nbsp;/g, '').trim());
      if (others.length && !typed.next) return null;
      const [tag, attributes] = typed.next === e.tagName ? [this.tagName(e), { id: null }] : [typed.next, null];
      const start = attributes ? written.startTag(e, attributes) : `<${tag}>`;
      const lead = this.lead(at);
      const before = (closed ? this.ending(e) : '') + lead;
      const more = others.map((x, i) => (i ? lead : before) + `${start}${x.html}</${tag}>`);
      const edits = [...difference(from, this.html.slice(from, close), own.html), ...(more.length ? [{ from: to, to, insert: more.join('') }] : [])];
      if (!edits.length) return { edits, at };
      const wanted = this.meant(() => {
        const siblings = e.parentNode!.childNodes;
        const i = siblings.indexOf(e);
        const inside = e.childNodes;
        e.childNodes = own.nodes;
        const next = others.map((x) => (attributes ? { ...e, attrs: e.attrs.filter((a) => a.name !== 'id'), childNodes: x.nodes } : { ...e, nodeName: tag!, tagName: tag!, attrs: [], childNodes: x.nodes }));
        siblings.splice(i + 1, 0, ...next);
        return () => {
          siblings.splice(i + 1, next.length);
          e.childNodes = inside;
        };
      });
      const now = apply(this.html, edits);
      if (meaning(read(now)) !== wanted) continue;
      return { edits, at: others.length ? to + (now.length - this.html.length) - more.at(-1)!.length + (others.length > 1 ? lead : before).length : at };
    }
    return null;
  }

  setAttribute(at: number, name: string, value: string | null): Change | null {
    const e = this.known.get(at);
    const edits = e ? this.attributeEdits(e, name.toLowerCase(), value) : [];
    return edits.length ? { edits, at } : null;
  }

  /** Changes one property of the `style` attribute. */
  setStyle(at: number, property: string, value: string | null): Change | null {
    return this.setStyles(at, { [property]: value });
  }
  /** Without edits when it looks like that already, and `null` when it is not possible. */
  setStyles(at: number, styles: Record<string, string | null>, without?: Without): Change | null {
    const e = this.known.get(at);
    const before = e ? (valueOf(e, 'style') ?? '') : '';
    const now = e && setInline(before, styles, false, without);
    if (now === undefined) return null;
    return now === before ? { edits: [], at } : this.setAttribute(at, 'style', now);
  }

  /** What says how the page looks, in its order. `text`: it stands in the page, from there on. `drawn`: also what stands in drawings. */
  styles(drawn = false): { at: number; from: number; text: string | null; href: string | null; media: string | null }[] {
    const list = [];
    for (const [at, e] of this.known) {
      const sheet = e.tagName === 'link' && /(^|\s)stylesheet(\s|$)/i.test(valueOf(e, 'rel') ?? '') && !/(^|\s)alternate(\s|$)/i.test(valueOf(e, 'rel')!) && valueOf(e, 'disabled') === null;
      if ((!sheet && e.tagName !== 'style') || (e.namespaceURI !== HTML && !(drawn && e.tagName === 'style')) || !/^\s*(text\/css\s*)?$/i.test(valueOf(e, 'type') ?? '')) continue;
      let around: Parent | null = e.parentNode;
      while (around && isElement(around) && around.tagName !== 'noscript') around = around.parentNode;
      if (around && isElement(around)) continue;
      const { open, close } = this.place(e);
      const text = this.html.slice(open, close);
      // Drawings may put it into marks that are no part of it.
      const own = e.namespaceURI === HTML ? text : text.replace(/<!\[CDATA\[|\]\]>/g, (mark) => ' '.repeat(mark.length));
      list.push({ at, from: open, text: sheet ? null : own, href: sheet ? valueOf(e, 'href') : null, media: valueOf(e, 'media') });
    }
    return list;
  }
  /** Behind all styles, or where they would begin. */
  private behindStyles(): number {
    const last = this.styles().at(-1);
    const top = (this.doc.childNodes.find((n) => isElement(n)) as Element | undefined)?.childNodes.find((n): n is Element => isElement(n) && n.tagName === 'head');
    const inHead = top?.childNodes.filter((n) => n.sourceCodeLocation).at(-1)?.sourceCodeLocation?.endOffset;
    const behind = (n?: Child | null) => (n && isElement(n) ? n.sourceCodeLocation?.startTag?.endOffset : n?.sourceCodeLocation?.endOffset);
    return last ? this.place(this.known.get(last.at)!).to : (top?.sourceCodeLocation?.endTag?.startOffset ?? inHead ?? behind(top) ?? behind(this.doc.childNodes.find(isElement)) ?? behind(this.doc.childNodes.find((n) => n.nodeName === '#documentType')) ?? 0);
  }
  /** One more element in lines of its own, if browsers read it as `meant`. */
  private addLines(at: number, text: string, meant: (now: Source) => boolean): Change | null {
    const { html } = this;
    const insert = `${!at || html[at - 1] === '\n' ? '' : '\n'}${text}${/^\r?\n|^$/.test(html.slice(at, at + 2)) ? '' : '\n'}`;
    const edits = [{ from: at, to: at, insert }];
    const now = this.with(apply(html, edits));
    return now.known.size === this.known.size + 1 && meant(now) ? { edits, at: null } : null;
  }
  /** Adds styles behind all others, so that they count more. */
  addStyles(css: string): Change | null {
    if (/<\/style/i.test(css)) return null;
    return this.addLines(this.behindStyles(), `<style>\n${css}\n</style>`, (now) => now.styles().at(-1)?.text?.trim() === css.trim());
  }
  /** Where a file is loaded as a script. */
  scripts(path: string): number[] {
    return [...this.known].filter(([, e]) => e.tagName === 'script' && filePath(valueOf(e, 'src') ?? '') === path).map(([at]) => at);
  }
  /** Takes a script out, with the line that it had for itself. */
  unload(path: string): Change | null {
    const [at, more] = this.scripts(path);
    if (at === undefined || more !== undefined) return null;
    const done = this.remove(at);
    const [edit] = done?.edits ?? [];
    if (!done || !edit) return done;
    const own = !edit.insert && (!edit.from || this.html[edit.from - 1] === '\n');
    const line = own ? /^\r?\n/.exec(this.html.slice(edit.to, edit.to + 2))?.[0].length ?? 0 : 0;
    return { edits: [{ ...edit, to: edit.to + line }], at: null };
  }
  /** Lets the page load a file: styles behind all others, and a script when the rest of the page is there. */
  load(path: string): Change | null {
    const address = path.split('/').map(encodeURIComponent).join('/');
    if (isStyles(path)) return this.addLines(this.behindStyles(), `<link rel="stylesheet" href="${address}">`, (now) => now.styles().at(-1)?.href === address);
    return this.addLines(this.end, `<script src="${address}"></script>`, (now) => now.scripts(path).length === this.scripts(path).length + 1);
  }
  /** The text with the place of every element in it, as `data-look-at`. */
  marked(): string {
    let done = '';
    let from = 0;
    for (const at of [...this.known.keys()].sort((a, b) => a - b)) {
      const to = at + 1 + this.tagName(this.known.get(at)!).length;
      done += `${this.html.slice(from, to)} data-look-at="${at}"`;
      from = to;
    }
    return done + this.html.slice(from);
  }
  classes(at: number): string[] {
    const e = this.known.get(at);
    return e ? (valueOf(e, 'class') ?? '').split(/\s+/).filter(Boolean) : [];
  }
  withClass(name: string): number[] {
    return [...this.known.keys()].filter((at) => this.classes(at).includes(name));
  }
  /** Changes values of attributes everywhere. `change` returns `null` for those that stay. */
  setValues(change: (value: string, name: string, tag: string) => string | null): Edit[] {
    const edits: Edit[] = [];
    for (const e of this.known.values()) {
      for (const { name, value } of e.attrs) {
        const now = change(value, name, e.tagName);
        if (now !== null) edits.push(...this.attributeEdits(e, name, now));
      }
    }
    return edits;
  }

  /** Changes places with the element before or after it. */
  move(at: number, by: -1 | 1): Change | null {
    const e = this.known.get(at);
    const other = e && this.neighbour(e, by);
    if (!e || !other || !this.whole(e) || !this.whole(other)) return null;
    const [first, second] = by < 0 ? [other, e] : [e, other];
    const [a, b] = [this.place(first), this.place(second)];
    if (a.to > b.from) return null;
    const wanted = this.meant(() => {
      const list = first.parentNode!.childNodes;
      const [i, j] = [list.indexOf(first), list.indexOf(second)];
      const swap = () => ([list[i], list[j]] = [list[j], list[i]]);
      swap();
      return swap;
    });
    for (const closed of [false, true]) {
      const [one, two] = [this.text(first, closed), this.text(second, closed)];
      const edits = [{ from: a.from, to: a.to, insert: two }, { from: b.from, to: b.to, insert: one }];
      const places = [a.from, b.from + two.length - (a.to - a.from)];
      if (meaning(read(apply(this.html, edits))) === wanted) return { edits, at: by < 0 ? places[0] : places[1], other: { from: this.place(other).from, to: by < 0 ? places[1] : places[0] } };
    }
    return null;
  }

  /** Brings it to another place. */
  moveTo(at: number, to: Spot): Change | null {
    const e = this.known.get(at);
    const spot = e && this.spot(to);
    if (!e || !spot || !this.whole(e)) return null;
    const { parent, next } = spot;
    for (let p: Parent | null = parent; p && isElement(p); p = p.parentNode) if (p === e) return next === e ? { edits: [], at } : null;
    if (e.parentNode !== parent && !this.takes(parent, e.tagName)) return null;
    const own = e.parentNode!.childNodes;
    const behind = own.slice(own.indexOf(e) + 1);
    const between = next && next !== e ? behind.slice(0, Math.max(0, behind.indexOf(next))) : behind;
    const beside = next === null || behind.includes(next);
    if (next === e || (e.parentNode === parent && beside && between.every((n) => isText(n) && !n.value.replace(SPACES, '')))) return { edits: [], at };
    const { from, to: end } = this.place(e);
    const start = from - this.lead(from).length;
    const wanted = this.meant(() => {
      const i = own.indexOf(e);
      own.splice(i, 1);
      const list = parent.childNodes;
      const j = next ? list.indexOf(next) : list.length;
      list.splice(j, 0, e);
      return () => {
        list.splice(j, 1);
        own.splice(i, 0, e);
      };
    });
    const previous = this.neighbour(e, -1);
    const [left, endings] = [previous ? this.ending(previous) : '', spot.previous ? this.ending(spot.previous) : ''];
    for (const insert of new Set(['', left])) {
      for (const ending of new Set(['', endings])) {
        for (const text of new Set([this.text(e, false), this.text(e, true)])) {
          const lead = ending + (next ? '' : spot.lead);
          const edits = [{ from: spot.position, to: spot.position, insert: lead + text + (next ? spot.lead : '') }, { from: start, to: end, insert }];
          if (meaning(read(apply(this.html, edits))) !== wanted) continue;
          return { edits, at: spot.position + lead.length + (start < spot.position ? insert.length - (end - start) : 0) };
        }
      }
    }
    return null;
  }

  /** Puts a new element there. */
  insertAt(at: Spot, what: New): Change | null {
    return this.putAt(at, (parent, lead) => (this.takes(parent, tagOf(what)) ? this.fresh(what, parent, lead) : []));
  }
  /** The same with the text of an element of this kind. */
  pasteAt(at: Spot, tag: string, text: string): Change | null {
    return this.putAt(at, (parent) => (this.takes(parent, tag) ? [{ text, select: 0 }] : []));
  }
  private putAt(at: Spot, texts: (parent: Element, lead: string) => Fresh[]): Change | null {
    const spot = this.spot(at);
    if (!spot) return null;
    for (const { text, select } of texts(spot.parent, spot.lead)) {
      for (const ending of new Set(['', spot.previous ? this.ending(spot.previous) : ''])) {
        const [lead, end] = spot.next ? [ending, spot.lead] : [ending + spot.lead, ''];
        const change = this.added(spot.position, lead, text, select, end);
        if (change) return change;
      }
    }
    return null;
  }

  /** Puts a box around elements that stand side by side. */
  wrap(places: number[]): Change | null {
    const all = [...new Set(places)].sort((a, b) => a - b).map((at) => this.known.get(at));
    const [first, last] = [all[0], all.at(-1)];
    if (!first || !last || !all.every((e, i) => e && this.whole(e) && !ONLY_THERE.has(e.tagName) && (!i || this.neighbour(all[i - 1]!, 1) === e)) || !this.takes(first.parentNode as Element, 'div')) return null;
    const [{ from }, { to }] = [this.place(first), this.place(last)];
    const lead = this.lead(from);
    const wanted = this.meant(() => {
      const list = first.parentNode!.childNodes;
      const i = list.indexOf(first);
      const inside = list.slice(i, list.indexOf(last) + 1);
      list.splice(i, inside.length, { ...first, nodeName: 'div', tagName: 'div', namespaceURI: HTML, attrs: [], childNodes: inside } as Element);
      return () => list.splice(i, 1, ...inside);
    });
    for (const ending of new Set(['', this.ending(last)])) {
      const edits = [{ from, to: from, insert: `<div>${lead}` }, { from: to, to, insert: `${ending}${lead}</div>` }];
      if (meaning(read(apply(this.html, edits))) === wanted) return { edits, at: from };
    }
    return null;
  }

  /** Takes the box away and leaves what is in it. */
  unwrap(at: number): Change | null {
    const e = this.known.get(at);
    if (!e || !(BOXES.has(e.tagName) || e.tagName === 'a') || !this.whole(e)) return null;
    const { from, open, close, to } = this.place(e);
    const wanted = this.meant(() => {
      const list = e.parentNode!.childNodes;
      const i = list.indexOf(e);
      list.splice(i, 1, ...e.childNodes);
      return () => list.splice(i, e.childNodes.length, e);
    });
    const edits = [{ from, to: open, insert: '' }, { from: close, to, insert: '' }];
    const first = e.childNodes.filter(isElement)[0]?.sourceCodeLocation?.startTag?.startOffset;
    return meaning(read(apply(this.html, edits))) === wanted ? { edits, at: first === undefined ? null : first - (open - from) } : null;
  }

  /** What people see on the page, from the outside to the inside. */
  layers(): Layer[] {
    const list: Layer[] = [];
    type Next = { e: Element; depth: number; around: Layer | null };
    const body = this.body();
    const rest: Next[] = body ? body.childNodes.filter(isElement).map((e) => ({ e, depth: 0, around: null })).reverse() : [];
    for (let x = rest.pop(); x; x = rest.pop()) {
      const { e, depth, around } = x;
      if (NO_LAYER.has(e.tagName)) continue;
      const at = e.sourceCodeLocation?.startTag?.startOffset;
      let [own, deeper] = [around, depth];
      if (at !== undefined && this.known.get(at) === e) {
        const attributes = Object.fromEntries(e.attrs.map((a) => [nameOf(a), a.value]));
        const says = this.texts(e).map((t) => this.shown(e, t.text)).join(' ').trim() || attributes.alt || attributes.name || attributes.value || '';
        own = { at, tag: e.tagName, attributes, depth, inside: 0, text: says.slice(0, 60) };
        list.push(own);
        if (around) around.inside++;
        deeper++;
      }
      // Of a drawing only the whole counts.
      if (e.namespaceURI !== HTML) continue;
      for (let i = e.childNodes.length - 1; i >= 0; i--) {
        const child = e.childNodes[i];
        if (isElement(child)) rest.push({ e: child, depth: deeper, around: own });
      }
    }
    return list;
  }

  /** Puts a copy behind it. Ids and names in the copy become new ones. */
  copy(at: number): Change | null {
    const e = this.known.get(at);
    if (!e || !this.whole(e)) return null;
    const { from, to } = this.place(e);
    const edits = this.renamed(e).map((x) => ({ ...x, from: x.from - from, to: x.to - from }));
    const lead = this.lead(from);
    for (const closed of [false, true]) {
      const text = apply(this.html.slice(from, to), edits) + (closed ? this.ending(e) : '');
      const before = (closed ? this.ending(e) : '') + lead;
      const change = this.added(to, before, text);
      if (change) return change;
    }
    return null;
  }

  remove(at: number): Change | null {
    const e = this.known.get(at);
    if (!e || !this.whole(e)) return null;
    const { from, to } = this.place(e);
    const wanted = this.meant(() => {
      const list = e.parentNode!.childNodes;
      const i = list.indexOf(e);
      list.splice(i, 1);
      return () => list.splice(i, 0, e);
    });
    // Its start tag may have been what ended the element before it.
    const before = this.neighbour(e, -1);
    for (const insert of new Set(['', before ? this.ending(before) : ''])) {
      const edits = [{ from, to, insert }];
      if (meaning(read(apply(this.html, edits))) === wanted) return { edits, at: null };
    }
    return null;
  }

  /** How it is written, whole. */
  lengthOf(at: number): number {
    const e = this.known.get(at);
    return e ? this.place(e).to - at : 0;
  }
  textOf(at: number): string | null {
    const e = this.known.get(at);
    return e && this.whole(e) ? this.text(e, true) : null;
  }

  /** Adds something behind this element, or at the end of a form or of the page. */
  insert(after: number, what: New): Change | null {
    const e = this.known.get(after);
    if (e?.tagName === 'form') {
      if (WHOLE.has(what)) return this.behind(after, 'div', (parent, lead) => this.fresh(what, parent, lead), true);
      // The button that sends a form stays the last thing in it.
      const last = e.childNodes.filter((n) => !(isText(n) && !n.value.replace(SPACES, ''))).at(-1);
      if (what !== 'button' && last && isElement(last) && last.sourceCodeLocation?.startTag && onlySends(last)) {
        const change = this.insertAt({ into: after, before: this.place(last).from }, what);
        if (change) return change;
      }
    }
    return this.behind(after, tagOf(what), (parent, lead) => this.fresh(what, parent, lead));
  }
  /** The same with the text of an element of this kind. */
  paste(after: number, tag: string, text: string): Change | null {
    return this.behind(after, tag, () => [{ text, select: 0 }]);
  }
  /** `texts`: what can stand there, the best one first. */
  private behind(after: number, tag: string, texts: (parent: Element | undefined, lead: string) => Fresh[], beside = false): Change | null {
    const page = this.body();
    let e = this.known.get(after) ?? page;
    if (e && page && (e.tagName === 'html' || this.find(after)?.path.some((p) => p.tag === 'head'))) e = page;
    // Without a page of its own, it stands on the last one.
    if (e && e === page && !this.takes(e, tag)) e = this.sheets().at(-1);
    const first = (parent: Element | undefined, position: number, leads: string[], lead = '') => {
      for (const { text, select } of texts(parent, lead)) {
        for (const before of leads) {
          const change = this.added(position, before, text, select);
          if (change) return change;
        }
      }
      return null;
    };
    if (!e) return first(undefined, this.html.length, ['']);
    const goesInto = this.places === PAPER ? ['body', 'section'] : beside ? ['body'] : ['form', 'body'];
    if (goesInto.includes(e.tagName) && this.takes(e, tag)) {
      const last = e.childNodes.filter(isElement).filter((c) => c.sourceCodeLocation?.startTag).pop();
      if (!last) return first(e, e.sourceCodeLocation?.startTag ? this.place(e).close : this.html.length, ['']);
      e = last;
    }
    let p = e.parentNode;
    for (; ; p = p.parentNode) {
      if (!p || !isElement(p)) return null;
      if (this.takes(p, tag)) break;
      if (p.sourceCodeLocation?.startTag && !FIXED.has(p.tagName)) e = p;
    }
    const { from, to } = this.place(e);
    const lead = this.lead(from);
    return first(p, to, [lead, this.ending(e) + lead], lead);
  }

  /** The pages of a file. */
  private sheets(): Element[] {
    return (this.body()?.childNodes ?? []).filter(isElement).filter((e) => e.tagName === 'section' && e.sourceCodeLocation?.startTag);
  }
  private takes(parent: Element, tag: string): boolean {
    // Somebody who writes a file without pages has one, and everything can stand on it.
    if (this.places === PAPER && parent.tagName === 'body' && tag !== 'section' && !this.sheets().length) return this.places.takes('section', tag);
    return this.places.takes(parent.tagName, tag);
  }
  /** The rows of a table, with their cells. `head`: where the head of the table is, if the row stands in it. */
  rows(at: number): { at: number; head: number | null; cells: { at: number; tag: string; style: string; span: number }[] }[] {
    const own = (e: Element, tags: string[]) => e.childNodes.filter(isElement).filter((x) => tags.includes(x.tagName) && x.sourceCodeLocation?.startTag);
    const table = this.known.get(at);
    // The browser puts rows into a part of the table, also where that is not in the text.
    const parts = table?.childNodes.filter(isElement).filter((x) => ['tbody', 'thead', 'tfoot'].includes(x.tagName)) ?? [];
    return parts.flatMap((part) => own(part, ['tr']).map((tr) => ({
      at: this.place(tr).from,
      head: part.tagName === 'thead' && part.sourceCodeLocation?.startTag ? this.place(part).from : null,
      cells: own(tr, ['td', 'th']).map((c) => ({ at: this.place(c).from, tag: c.tagName, style: valueOf(c, 'style') ?? '', span: Math.max(1, Math.trunc(Number(valueOf(c, 'colspan'))) || 1) })),
    })));
  }
  /** Makes it an element of another kind, with everything that it has. */
  turnInto(at: number, tag: string): Change | null {
    const e = this.known.get(at);
    if (!e || !this.whole(e)) return null;
    if (e.tagName === tag) return { edits: [], at };
    const { from, close, to, ended } = this.place(e);
    const name = this.tagName(e).length;
    const edits = [{ from: from + 1, to: from + 1 + name, insert: tag }, { from: close, to: ended ? to : close, insert: `</${tag}>` }];
    const wanted = this.meant(() => {
      const before = [e.nodeName, e.tagName];
      [e.nodeName, e.tagName] = [tag, tag];
      return () => ([e.nodeName, e.tagName] = before);
    });
    return meaning(read(apply(this.html, edits))) === wanted ? { edits, at } : null;
  }

  private body(): Element | undefined {
    const html = this.doc.childNodes.filter(isElement).find((e) => e.tagName === 'html');
    return html?.childNodes.filter(isElement).find((e) => e.tagName === 'body');
  }
  /** A place between elements: where it is in the text, and what is written before an element there. */
  private spot({ into, before, beside }: Spot) {
    const around = beside === undefined ? null : this.known.get(beside)?.parentNode;
    const parent = beside !== undefined ? (around && isElement(around) ? around : undefined) : into === null ? this.body() : this.known.get(into);
    const next = before === null ? null : this.known.get(before);
    if (!parent || next === undefined || (next && next.parentNode !== parent)) return null;
    if (next) {
      const { from } = this.place(next);
      return { parent, next, position: from, lead: this.lead(from), previous: this.neighbour(next, -1) };
    }
    const last = parent.childNodes.filter((n) => n.sourceCodeLocation && !(isText(n) && !n.value.replace(SPACES, ''))).pop();
    if (last && isElement(last) && last.sourceCodeLocation?.startTag) {
      const { from, to } = this.place(last);
      return { parent, next, position: to, lead: this.lead(from), previous: last };
    }
    const end = parent.sourceCodeLocation?.startTag ? this.place(parent).close : (last ? this.endOf(last) : this.end);
    return { parent, next, position: end, lead: '', previous: null };
  }

  // ---- how it is written ----

  private endOf(n: Child): number {
    const place = n.sourceCodeLocation;
    if (!place) return 0;
    return ('endTag' in place && place.endTag) || place.startOffset >= this.end ? place.endOffset : Math.min(place.endOffset, this.end);
  }
  private place(e: Element): Place {
    const { startTag, endTag } = e.sourceCodeLocation!;
    const endOffset = this.endOf(e);
    const open = startTag!.endOffset;
    return { from: startTag!.startOffset, open, close: Math.max(open, endTag?.startOffset ?? endOffset), to: Math.max(open, endOffset), ended: !!endTag };
  }
  private tagName(e: Element): string {
    return this.html.slice(this.place(e).from + 1).match(new RegExp(`^[^${SPACE}/>]+`))?.[0] ?? e.tagName;
  }
  /** The end tag that is missing in the text. */
  private ending(e: Element): string {
    const { ended, open } = this.place(e);
    const closesItself = VOID.has(e.tagName) || (e.namespaceURI !== HTML && this.html[open - 2] === '/');
    return ended || closesItself ? '' : `</${this.tagName(e)}>`;
  }
  private text(e: Element, closed: boolean): string {
    const { from, to } = this.place(e);
    return this.html.slice(from, to) + (closed ? this.ending(e) : '');
  }
  /** The line end and the spaces before an element that begins a line. */
  private lead(at: number): string {
    const start = this.html.slice(0, at).match(/\r?\n[\t ]*$/)?.[0];
    return start ?? '';
  }
  private attributesOf(e: Element): Attribute[] {
    const { from, open } = this.place(e);
    const list: Attribute[] = [];
    ATTRIBUTE.lastIndex = from + 1 + this.tagName(e).length;
    for (let m = ATTRIBUTE.exec(this.html); m && ATTRIBUTE.lastIndex < open; m = ATTRIBUTE.exec(this.html)) {
      const to = ATTRIBUTE.lastIndex;
      const start = m.index + m[0].match(new RegExp(`^[${SPACE}/]*`))![0].length;
      list.push({ name: m[1], from: start, to, open: m[2] === '' });
    }
    return list;
  }
  private attributeEdits(e: Element, name: string, value: string | null): Edit[] {
    if (valueOf(e, name) === value || new RegExp(`[${SPACE}"'<>/=\\0]`).test(name) || !name) return [];
    const all = this.attributesOf(e);
    const same = all.filter((a) => a.name.toLowerCase() === name);
    if (value === null) {
      return same.map((a) => {
        const before = this.html.slice(0, a.from).match(new RegExp(`[${SPACE}]*$`))![0].length;
        // What follows must not become a part of what stands before.
        return { from: a.from - before, to: a.to, insert: new RegExp(`[${SPACE}>]`).test(this.html[a.to]) ? '' : ' ' };
      });
    }
    // Only the first one of several counts.
    if (same.length) return [{ from: same[0].from + same[0].name.length, to: same[0].to, insert: `="${inQuotes(value)}"` }];
    const last = all.at(-1);
    const end = last?.to ?? this.place(e).from + 1 + this.tagName(e).length;
    return [{ from: end, to: end, insert: `${last?.open ? '""' : ''} ${name}${value ? `="${inQuotes(value)}"` : ''}` }];
  }

  // ---- what is in it ----

  private texts(e: Element): { from: number; to: number; text: string }[] {
    if (TEXTLESS.has(e.tagName) || this.crossed.has(this.place(e).from)) return [];
    const { open, close, ended } = this.place(e);
    if (ROWS.has((e.parentNode as Element).tagName) && !['td', 'th', 'caption'].includes(e.tagName)) return [];
    if (e.namespaceURI !== HTML && !(ended && DRAWN_TEXT.has(e.tagName))) return [];
    // Without an end tag some texts reach to the end of the page.
    if (e.childNodes.some((c) => isText(c) && this.endOf(c) > close)) return [];
    if (e.childNodes.every(isText)) return [{ from: open, to: close, text: (e.childNodes as TextNode[]).map((t) => t.value).join('') }];
    return e.childNodes.filter(isText).flatMap((t) => {
      const place = t.sourceCodeLocation;
      const own = place && place.startOffset >= open && this.endOf(t) <= close && t.value.replace(SPACES, '');
      return own ? [{ from: place.startOffset, to: this.endOf(t), text: t.value }] : [];
    });
  }
  /** As people read it: spaces and lines only separate words. */
  private shown(e: Element, text: string): string {
    return AS_WRITTEN.has(e.tagName) ? text : text.replace(SPACES, ' ').replace(/^ | $/g, '');
  }
  private neighbour(e: Element, by: -1 | 1): Element | null {
    const list = (e.parentNode?.childNodes ?? []).filter(isElement).filter((x) => x.sourceCodeLocation?.startTag);
    const number = list.indexOf(e);
    return number < 0 || FIXED.has(e.tagName) ? null : (list[number + by] ?? null);
  }
  /** Whether it is one piece of the text that can be taken away. */
  private whole(e: Element): boolean {
    if (FIXED.has(e.tagName)) return false;
    const { to } = this.place(e);
    return [e, ...elements(e)].every((x) => {
      // Without an end tag some elements reach to the end of the page.
      const ends = x.childNodes.every((c) => this.endOf(c) <= to);
      return ends && !this.crossed.has(x.sourceCodeLocation?.startTag?.startOffset ?? -1);
    });
  }

  // ---- whether a browser reads the changed text as it is meant ----

  /** The page after `change`, which returns how to undo it. */
  private meant(change: () => () => unknown): string {
    const undo = change();
    const wanted = meaning(this.doc);
    undo();
    return wanted;
  }
  /** Adds `text` here if it becomes one element and changes no other. `select` is a place in it. */
  private added(position: number, before: string, text: string, select = 0, after = ''): Change | null {
    const edits = [{ from: position, to: position, insert: before + text + after }];
    const at = position + before.length;
    const doc = read(apply(this.html, edits));
    const list = [...elements(doc)];
    const own = list.filter((x) => x.sourceCodeLocation?.startTag?.startOffset === at);
    if (own.length !== 1 || own[0].sourceCodeLocation!.endOffset > at + text.length) return null;
    // An element that was never closed before goes on in the new one.
    if ([...elements(own[0])].some((x) => (x.sourceCodeLocation?.startTag?.startOffset ?? at) < at)) return null;
    const siblings = own[0].parentNode!.childNodes;
    siblings.splice(siblings.indexOf(own[0]), 1);
    this.own ??= meaning(this.doc);
    return meaning(doc) === this.own ? { edits, at: at + select } : null;
  }

  // ---- new names ----

  /** Gives it new ids and names where others have them. */
  ownNames(at: number): Change | null {
    const e = this.known.get(at);
    return e ? { edits: this.renamed(e, true), at } : null;
  }
  private used(attribute: 'id' | 'name', among = [...elements(this.doc)]): Set<string> {
    const values = among.map((e) => valueOf(e, attribute));
    return new Set(values.filter((v) => v !== null));
  }
  private unused(name: string, used: Set<string>): string {
    const base = name.replace(/-\d+$/, '');
    let now = base;
    for (let n = 2; used.has(now); n++) now = `${base}-${n}`;
    used.add(now);
    return now;
  }
  private named: Set<string> | undefined;
  /** The elements of which the page says how they look. `*`: maybe all, because that stands in files. */
  private styled(): Set<string> {
    const sheets = this.styles();
    const about = (selector: string) => {
      const [, tag] = /(?:^|[\s>+~])([\w-]+)[^\s>+~]*$/.exec(selector.slice(-1000).replace(/\[[^\]]*\]|\([^()]*\)/g, '').trim()) ?? [];
      return tag?.toLowerCase() ?? '';
    };
    const selectors = sheets.flatMap((s) => rules(s.text ?? '')).flatMap((r) => split(r.selector));
    return new Set([...selectors.map(about), ...(sheets.some((s) => s.text === null) ? ['*'] : [])]);
  }
  /** What is around a place in this element. */
  private surroundings(parent: Element | undefined): Around {
    const path: Element[] = [];
    for (let p: Parent | null | undefined = parent; p && isElement(p); p = p.parentNode) path.push(p);
    const form = path.find((e) => e.tagName === 'form');
    const looks = new Map(Object.entries({ font: '16px/1.5 Arial, sans-serif', color: '#333333' }));
    for (const e of path.reverse()) {
      for (const { name, value } of inline(valueOf(e, 'style') ?? '')) {
        if (name === 'font') for (const old of [...looks.keys()]) if (old !== 'color') looks.delete(old);
        if (/^(font(-.*)?|line-height|color)$/.test(name)) looks.set(name, value);
      }
    }
    return {
      form: !!form,
      sends: !!form && [...elements(form)].some(sends),
      message: [...elements(this.doc)].some((e) => valueOf(e, 'data-message') !== null),
      styled: (tag) => (this.named ??= this.styled()).has(tag) || this.named.has('*'),
      cell: path.some((e) => e.tagName === 'table'),
      text: [...looks].map(([name, value]) => `${name}: ${value}`).join('; '),
    };
  }
  /** A form cannot stand in another one, also where that one was only left open. Then what is in it comes alone. */
  private fresh(what: New, parent: Element | undefined, lead: string): Fresh[] {
    const line = /[\r\n]/.test(lead) ? lead : '\n';
    if (this.places === PAPER && isPrinted(what)) return [printed(what, line)];
    const used = [...this.used('id'), ...this.used('name')];
    const around = this.surroundings(parent);
    const texts = (around.form ? [around] : [around, { ...around, form: true }]).map((a) => {
      const now = new Set(used);
      return fresh(what, (name) => this.unused(name, now), a, line);
    });
    return texts.filter(({ text }, i) => !i || text !== texts[0].text);
  }
  /** `taken`: only those that stand elsewhere, too. */
  private renamed(e: Element, taken = false): Edit[] {
    const own = [e, ...elements(e)].filter((x) => x.sourceCodeLocation?.startTag);
    const others = [...elements(this.doc)].filter((x) => !own.includes(x));
    const [ids, names] = [new Map<string, string>(), new Map<string, string>()];
    const [usedIds, usedNames] = [this.used('id', taken ? others : undefined), this.used('name', taken ? others : undefined)];
    const now = (name: string, used: Set<string>) => (taken && !used.has(name) ? name : this.unused(name, used));
    // One more answer to a question that stands outside of the copy belongs to it. With several, the copy is a question itself.
    const answers = (name: string) => (x: Element) => ['radio', 'checkbox'].includes(valueOf(x, 'type')?.toLowerCase() ?? '') && valueOf(x, 'name') === name;
    const shared = (name: string) => own.filter(answers(name)).length === 1 && others.some(answers(name));
    for (const x of own) {
      const [id, name] = [valueOf(x, 'id'), valueOf(x, 'name')];
      if (id && !ids.has(id)) ids.set(id, now(id, usedIds));
      if (name && CONTROLS.has(x.tagName) && !names.has(name) && !shared(name)) names.set(name, now(name, usedNames));
    }
    return own.flatMap((x) =>
      x.attrs.flatMap((a) => {
        const attribute = nameOf(a).toLowerCase();
        let value: string | undefined;
        if (attribute === 'id') value = ids.get(a.value);
        else if (attribute === 'name' && CONTROLS.has(x.tagName)) value = names.get(a.value);
        else if (/^(xlink:)?href$/.test(attribute) && a.value.startsWith('#')) value = ids.has(a.value.slice(1)) ? `#${ids.get(a.value.slice(1))}` : undefined;
        else if (REFERS.has(attribute)) value = a.value.split(SPACES).map((id) => ids.get(id) ?? id).join(' ');
        // Drawings have their colours and shapes from other elements.
        else if (/url\(/i.test(a.value)) value = a.value.replace(/(url\(\s*["']?#)([^"')\s]+)/gi, (all, before: string, id: string) => (ids.has(id) ? `${before}${ids.get(id)}` : all));
        return value === undefined ? [] : this.attributeEdits(x, attribute, value);
      }),
    );
  }
}
