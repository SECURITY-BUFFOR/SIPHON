/** What people type on the page itself, as HTML. */
import { parseFragment } from 'parse5';
import { FIXED, HTML, inQuotes, inText, isElement, isText, ROWS, TEXTLESS, VOID, type Child, type Element, type TextNode } from './html';

/**
 * What stands in an element after somebody typed in it: text, a comment, an element that was there
 * before, or a new one. The page says this, so nothing in it is believed.
 */
export type Word =
  | string
  | { note: string }
  | { at: number; words?: Word[]; href?: string; style?: Record<string, string | null> }
  | { tag: 'b' | 'i' | 'u' | 'a' | 'br' | 'span'; words?: Word[]; href?: string; style?: Record<string, string> };
/** The same words without what somebody did to their look: for when that is not possible. */
export const withoutLook = (parts: Word[][]): Word[][] => parts.map(plainly);
const plainly = (words: Word[]): Word[] =>
  words.flatMap((w): Word[] => {
    if (typeof w === 'string' || 'note' in w) return [w];
    if ('at' in w) return [w.words ? { at: w.at, words: plainly(w.words) } : { at: w.at }];
    return w.tag === 'br' ? [w] : plainly(w.words ?? []);
  });
/** An element in which people can type. */
export type Typed = {
  at: number;
  /** Elements in it that stay as they are. */
  still: number[];
  /** What Enter begins behind it. */
  next: string | null;
};

/** Parts of a text. */
const INLINE = new Set(['a', 'abbr', 'b', 'bdi', 'bdo', 'big', 'cite', 'code', 'del', 'dfn', 'em', 'font', 'i', 'ins', 'kbd', 'mark', 'q', 's', 'samp', 'small', 'span', 'strike', 'strong', 'sub', 'sup', 'time', 'tt', 'u', 'var']);
/** The page in Design does not have them, so they would be lost. */
const LEFT_OUT = new Set(['script', 'base', 'meta']);
const NO_WORDS = new Set([...TEXTLESS, ...FIXED, 'option', 'textarea', 'title', 'output']);
const LINES = new Set(['br', 'wbr']);
const AGAIN = new Set(['p', 'li', 'dt', 'dd']);
const STYLES: Record<string, RegExp> = { 'font-weight': /^(normal|bold|[1-9]00)$/, 'font-style': /^(normal|italic)$/, 'text-decoration': /^(none|underline)$/ };
/** More elements in each other than any text has. */
const DEEP = 100;

const placeOf = (e: Element) => e.sourceCodeLocation?.startTag?.startOffset;

/** The text to which this element belongs. */
export function typedIn(e: Element): Typed | null {
  const takesWords = (x: Element) => x.namespaceURI === HTML && placeOf(x) !== undefined && !NO_WORDS.has(x.tagName);
  while (INLINE.has(e.tagName) && isElement(e.parentNode!) && takesWords(e.parentNode)) e = e.parentNode;
  const at = placeOf(e);
  if (at === undefined || !takesWords(e)) return null;
  // The browser moves such texts to another place.
  if (ROWS.has((e.parentNode as Element).tagName) && !['td', 'th', 'caption'].includes(e.tagName)) return null;
  const still: number[] = [];
  let readable = false;
  const rest = [...e.childNodes];
  for (let n = rest.pop(); n; n = rest.pop()) {
    if (isText(n)) readable ||= !!n.value.trim();
    if (!isElement(n) || LINES.has(n.tagName)) continue;
    const place = placeOf(n);
    if (place === undefined || LEFT_OUT.has(n.tagName)) return null;
    if (INLINE.has(n.tagName)) rest.push(...n.childNodes);
    else still.push(place);
  }
  if (!readable && still.length) return null;
  const next = AGAIN.has(e.tagName) ? e.tagName : /^h[1-6]$/.test(e.tagName) ? 'p' : null;
  return { at, still: still.sort((a, b) => a - b), next };
}

/** How the elements are written now. */
type Written = {
  /** From here to there. */
  slice: (from: number, to: number) => string;
  /** Its start tag with other attributes. */
  startTag: (e: Element, attributes: Record<string, string | null>) => string;
  /** Its `style` with these changes; `undefined` when that is the same. */
  style: (e: Element, styles: Record<string, string | null>) => string | null | undefined;
  /** Where it ends. */
  end: (n: Child) => number;
  place: (e: Element) => { from: number; open: number; close: number; to: number; ended: boolean };
  /** The end tag that is missing in the text. */
  ending: (e: Element) => string;
};
type Spelled = { html: string; nodes: Child[] };

/** The letters of a text, each as it is written: `&eacute;` is one. */
type Letter = { raw: string; says: string };
function letters(raw: string, text: string): Letter[] {
  const all = (raw.match(/&(?:#\d+|#x[\da-f]+|[a-z][a-z\d]*);?|\r\n?|[\s\S]/gi) ?? []).map((x): Letter => {
    if (x[0] === '\r') return { raw: x, says: '\n' };
    const [node] = x.length > 1 ? parseFragment(x).childNodes : [];
    return { raw: x, says: node && isText(node) ? node.value : x };
  });
  const says = all.map((x) => x.says).join('');
  // The browser counts the lines behind the end of the page to its last text.
  const more = text.startsWith(says) ? text.slice(says.length) : null;
  if (more === null || more.trim()) return [];
  return [...all, ...[...more].map((x) => ({ raw: '', says: x }))];
}
/** `says`, with its beginning and its end as they are written in the text before. */
function asBefore(says: string, before: Letter[]): { raw: string; same: number } {
  let [first, from] = [0, 0];
  while (first < before.length && says.startsWith(before[first].says, from)) from += before[first++].says.length;
  let [last, to] = [before.length, says.length];
  while (last > first && to - before[last - 1].says.length >= from && says.slice(from, to).endsWith(before[last - 1].says)) to -= before[--last].says.length;
  const raw = (list: Letter[]) => list.map((x) => x.raw).join('');
  return { raw: raw(before.slice(0, first)) + inText(says.slice(from, to)) + raw(before.slice(last)), same: from + says.length - to };
}
/** Every text in these words. */
function* said(words: unknown): Generator<string> {
  const rest: unknown[] = [words];
  while (rest.length) {
    const x = rest.pop();
    if (typeof x === 'string') yield x;
    else if (Array.isArray(x)) rest.push(...x);
    else if (typeof x === 'object' && x && 'words' in x) rest.push(x.words);
  }
}

/**
 * Text and tree of what was typed in `e`, a part for each element that it becomes. `null`: it makes no sense.
 * `kept`: what stays of a changed text stays as it is written.
 */
export function spell(e: Element, still: number[], parts: Word[][], closed: boolean, kept: boolean, written: Written): Spelled[] | null {
  const own = new Map<number, Element>();
  /** The texts as they are written, by what they say. */
  const texts = new Map<string, string[]>();
  const earlier: Letter[][] = [];
  const whole = new Set(kept ? said(parts) : []);
  let hard = false;
  const rest: Child[] = [...e.childNodes].reverse();
  for (let n = rest.pop(); n; n = rest.pop()) {
    const place = n.sourceCodeLocation;
    if (!isElement(n)) {
      const says = isText(n) ? n.value : 'data' in n ? `<!--${n.data}` : null;
      if (isText(n)) hard ||= n.value.includes('\u00a0');
      if (says === null || !place) continue;
      const raw = written.slice(place.startOffset, written.end(n));
      texts.set(says, [...(texts.get(says) ?? []), raw]);
      if (kept && isText(n) && !whole.has(says)) earlier.push(letters(raw, says));
      continue;
    }
    own.set(placeOf(n)!, n);
    if (!still.includes(placeOf(n)!)) for (let i = n.childNodes.length - 1; i >= 0; i--) rest.push(n.childNodes[i]);
  }
  const { from, to } = written.place(e);
  const line = written.slice(from, to).includes('\r\n') ? '\r\n' : '\n';
  const used = new Set<number>();

  const textNode = (value: string) => ({ nodeName: '#text', value }) as TextNode;
  const element = (tagName: string, attributes: Record<string, string>, childNodes: Child[]) =>
    ({ nodeName: tagName, tagName, namespaceURI: HTML, attrs: Object.entries(attributes).map(([name, value]) => ({ name, value })), childNodes, sourceCodeLocation: { startTag: {} } }) as unknown as Element;

  function text(typed: string): Spelled {
    // No page can have this one.
    const says = typed.replace(/\0/g, '');
    const before = texts.get(says)?.shift();
    if (before !== undefined) return { html: before, nodes: [textNode(says)] };
    // Beside other spaces and at the ends, the browser writes one that does not break for a plain one.
    const plain = hard ? says : says.replace(/\u00a0/g, (hit, i: number) => (/^[\s\u00a0]?$/.test(says[i - 1] ?? '') || /^[\s\u00a0]?$/.test(says[i + 1] ?? '') ? ' ' : hit));
    const best = earlier.map((x) => asBefore(plain, x)).reduce((a, b) => (b.same > a.same ? b : a), { raw: inText(plain), same: 0 });
    return { html: best.raw.replace(/\r?\n/g, line), nodes: [textNode(plain)] };
  }
  function old(at: number, { words, href, style }: { words?: unknown; href?: unknown; style?: unknown }, depth: number): Spelled | null {
    const x = own.get(at);
    const styles = Object.entries(style ?? {});
    if (!x || (href !== undefined && typeof href !== 'string') || !styles.every(([name, value]) => Object.hasOwn(STYLES, name) && (value === null || STYLES[name].test(String(value))))) return null;
    const { from, open, close, to } = written.place(x);
    if (still.includes(at) || VOID.has(x.tagName)) {
      if (used.has(at) && !VOID.has(x.tagName)) return null;
      used.add(at);
      return { html: written.slice(from, to), nodes: [x] };
    }
    const inner = list(words ?? [], depth + 1);
    if (!inner) return null;
    // Nothing is left in it, or it was cut at its end.
    if (!inner.html && (x.childNodes.length || used.has(at))) return { html: '', nodes: [] };
    const look = styles.length ? written.style(x, Object.fromEntries(styles) as Record<string, string | null>) : undefined;
    const change: Record<string, string | null> = { ...(used.has(at) ? { id: null } : {}), ...(href === undefined ? {} : { href }), ...(look === undefined ? {} : { style: look }) };
    const ending = used.has(at) || closed ? written.slice(close, to) || written.ending(x) : written.slice(close, to);
    used.add(at);
    const attrs = x.attrs.filter((a) => change[a.name] !== null).map((a) => (typeof change[a.name] === 'string' ? { ...a, value: change[a.name]! } : a));
    for (const [name, value] of Object.entries(change)) if (value !== null && !attrs.some((a) => a.name === name)) attrs.push({ name, value });
    const tag = Object.keys(change).length ? written.startTag(x, change) : written.slice(from, open);
    return { html: tag + inner.html + ending, nodes: [{ ...x, attrs, childNodes: inner.nodes }] };
  }
  function added(word: { tag?: unknown; words?: unknown; href?: unknown; style?: unknown }, depth: number): Spelled | null {
    const { tag } = word;
    if (tag === 'br') return { html: '<br>', nodes: [element('br', {}, [])] };
    const inner = list(word.words, depth + 1);
    if (!inner) return null;
    if (!inner.html) return inner;
    const attributes: Record<string, string> = {};
    if (tag === 'a') {
      if (typeof word.href !== 'string') return null;
      attributes.href = word.href;
    } else if (tag === 'span') {
      const styles = Object.entries(word.style ?? {});
      if (!styles.length || !styles.every(([name, value]) => Object.hasOwn(STYLES, name) && STYLES[name].test(String(value)))) return null;
      attributes.style = styles.map(([name, value]) => `${name}: ${value}`).join('; ');
    } else if (tag !== 'b' && tag !== 'i' && tag !== 'u') return null;
    const written = Object.entries(attributes).map(([name, value]) => ` ${name}="${inQuotes(value)}"`).join('');
    return { html: `<${tag}${written}>${inner.html}</${tag}>`, nodes: [element(tag, attributes, inner.nodes)] };
  }
  function list(words: unknown, depth: number): Spelled | null {
    if (!Array.isArray(words) || depth > DEEP) return null;
    const all: Spelled = { html: '', nodes: [] };
    for (const word of words as unknown[]) {
      let one: Spelled | null = null;
      if (typeof word === 'string') one = word ? text(word) : { html: '', nodes: [] };
      else if (typeof word === 'object' && word) {
        const { note, at } = word as { note?: unknown; at?: unknown };
        if (typeof note === 'string') {
          const before = texts.get(`<!--${note}`)?.shift();
          one = before === undefined ? { html: '', nodes: [] } : { html: before, nodes: [{ nodeName: '#comment', data: note } as Child] };
        } else if (typeof at === 'number') one = old(at, word, depth);
        else one = added(word, depth);
      }
      if (!one) return null;
      all.html += one.html;
      all.nodes.push(...one.nodes);
    }
    return all;
  }
  const spelled = parts.map((words) => list(words, 0));
  return spelled.every((x) => x !== null) ? spelled : null;
}
