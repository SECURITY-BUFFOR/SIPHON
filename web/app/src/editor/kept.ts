/** Blocks that somebody keeps: an element with its whole look written into it, for other pages. */
import { folderOf, moveAddresses } from './addresses';
import { expand, more, without, type Rank } from './cascade';
import { hintsOf } from './hints';
import { basis, pieces, type Piece } from './pieces';
import { heavier, split, weight } from './selectors';
import { Steps } from './several';
import { possible, sheetsOf, type Files, type Restyled, type Sheet } from './sheets';
import { Source, type Change, type Spot } from './source';
import { both, inline, skip } from './styles';

/** Another element on whose state something depends: the card under the mouse, the answer in front of its label. */
type Host = { e: Element; who: string; state: string; joint: string };
type When = { media: string | null; host: Host | null; state: string };
/** Something that is said about an element. `part`: about its `::before`, for example. `who`: how the rule names the element. */
type Word = When & { name: string; value: string; rank: Rank; part: string; look: boolean; who: string; selector: string };
const plainly = (w: Word) => !w.media && !w.host && !w.state && !w.part;
const sameHost = (a: Host | null, b: Host | null) => a?.e === b?.e && a?.state === b?.state && a?.joint === b?.joint;
const alike = (a: When, b: When) => a.media === b.media && a.state === b.state && sameHost(a.host, b.host);
/** Both conditions at once. `null`: no rule can say that. */
function together(a: When, b: When): When | null {
  if (a.host && b.host && !sameHost(a.host, b.host)) return null;
  return { media: a.media === b.media ? a.media : both(a.media, b.media), host: a.host ?? b.host, state: a.state === b.state ? a.state : a.state + b.state };
}
/** What a declaration is about. What no browser knows is kept only where a mail program may know it. */
const about = ({ name, value, rank }: Word) => {
  const all = expand({ name, value }).map(([long]) => long);
  return all.length || !(rank.inside || name.startsWith('mso-')) ? all : [name];
};
const UNKNOWN = /\{\{(?!\s*company\.colour\s*\}\})/;
const LOOK = /\blook-(\d{1,6})\b/g;
/** More than anybody can use: a rule about each row and all rows before it, for example. */
const MOST = 100_000;
const tooLarge = () => new Error('This part is too large to be kept. Keep a smaller part.');

/** A page as a browser reads it, which loads and runs nothing. */
class Page {
  private readonly doc: Document;
  private readonly sheets: Sheet[];
  /** What cannot come along, by the names of the rules. */
  readonly lost = new Set<string>();
  constructor(source: Source, files: Files) {
    this.doc = new DOMParser().parseFromString(source.marked(), 'text/html');
    this.sheets = sheetsOf(source, files, true).sheets;
  }
  /** The element, and all in it that has a tag in the text. */
  whole(at: number): Element[] {
    const e = this.doc.querySelector(`[data-look-at="${at}"]`);
    return e ? [e, ...e.querySelectorAll('[data-look-at]')] : [];
  }
  /** Values that variables have where nobody says anything about them. */
  agreed(): Map<string, { value: string | null; inherits: boolean }> {
    const texts = this.sheets.flatMap((s) => [...s.text.matchAll(/@property\s+(--[^\s{]+)\s*\{([^{}]*)\}/gi)]);
    return new Map(texts.map(([, name, body]) => {
      const said = new Map(inline(body).map((d) => [d.name, d.value]));
      return [name.toLowerCase(), { value: said.get('initial-value') ?? null, inherits: said.get('inherits') !== 'false' }];
    }));
  }

  /** What is said about the elements of a block and about those around it. What counts most comes last. */
  words(block: Set<Element>, around: Element[] = []): Map<Element, Word[]> {
    const all = new Map<Element, Word[]>([...around, ...block].map((e) => [e, []]));
    const find = (selector: string): Element[] => {
      try {
        return all.size > 300 ? [...this.doc.querySelectorAll(selector)].filter((e) => all.has(e)) : [...all.keys()].filter((e) => e.matches(selector));
      } catch {
        // No browser knows this selector.
        return [];
      }
    };
    let order = 0;
    let count = 0;
    for (const sheet of this.sheets) {
      for (const r of sheet.rules) {
        order++;
        const asked = both(sheet.media, r.media);
        const media = /^(only\s+)?(all|screen)$/i.test(asked ?? '') ? null : asked;
        if (/^(only\s+)?print$/i.test(media ?? '')) continue;
        const known = possible(sheet, r);
        if (!known && !r.unsure) continue;
        const list = r.list.map((d) => ({ ...d, value: moveAddresses(d.value, folderOf(sheet.path ?? ''), '') }));
        const look = /\.look-\d/.test(r.selector);
        type Way = Pick<Word, 'host' | 'state' | 'part' | 'who'> & { weight: number[] };
        const found = new Map<Element, Way[]>();
        for (const selector of split(r.selector)) {
          const { list: own, sure } = pieces(selector);
          const last = own.at(-1)!;
          const acts = own.flatMap((p, i) => (p.state && p !== last ? [i] : []));
          const who = basis(own);
          const those = find(who);
          const clear = known && sure && acts.length < 2;
          if (!clear || r.nested) if (those.some((e) => block.has(e) || (clear && r.nested))) this.lost.add(selector);
          if (!clear || !list.length) continue;
          const way = { state: last.state, part: last.part, who, weight: weight(selector) };
          for (const e of those) {
            const [act] = acts;
            const hosts = act === undefined ? [null] : hostsOf(e, own, act, block);
            if (act !== undefined && (count += hosts.length) > MOST) throw tooLarge();
            if (hosts.length) found.set(e, [...(found.get(e) ?? []), ...hosts.map((host) => ({ ...way, host }))]);
          }
        }
        for (const [e, ways] of found) {
          ways.sort((a, b) => heavier(a.weight, b.weight));
          // Of several selectors in one rule the heaviest counts.
          const same = (a: Way, b: Way) => a.state === b.state && a.part === b.part && sameHost(a.host, b.host);
          for (const [i, { weight, ...way }] of ways.entries()) {
            if (ways.slice(i + 1).some((other) => same({ weight, ...way }, other))) continue;
            for (const { name, value, important } of list) all.get(e)!.push({ name, value, media, look, ...way, selector: r.selector, rank: { important, inside: false, layered: r.layered || sheet.layered, weight, order } });
          }
        }
      }
    }
    for (const [e, words] of all) {
      for (const { name, value, important } of inline(e.getAttribute('style') ?? '')) {
        words.push({ name, value, media: null, host: null, state: '', part: '', look: false, who: '', selector: '', rank: { important, inside: true, layered: false, weight: [0, 0, 0], order: 0 } });
      }
      words.sort((a, b) => more(a.rank, b.rank));
    }
    return all;
  }
}
/** The elements of the block whose state counts for this one: they stand at piece `act` of the selector. */
function hostsOf(e: Element, list: Piece[], act: number, block: Set<Element>): Host[] {
  const near = (x: Element, joint: string) => {
    const all: Element[] = [];
    if (joint === ' ' || joint === '>') for (let y = x.parentElement; y && block.has(y); y = joint === '>' ? null : y.parentElement) all.push(y);
    else for (let y = x.previousElementSibling; y && block.has(y); y = joint === '+' ? null : y.previousElementSibling) all.push(y);
    return all;
  };
  let hosts = new Set([e]);
  for (let i = list.length - 1; i > act; i--) {
    const who = basis(list.slice(0, i));
    hosts = new Set([...hosts].flatMap((x) => near(x, list[i].joint).filter((y) => y.matches(who))));
  }
  const joints = list.slice(act + 1).map((p) => p.joint);
  const joint = joints.every((j) => j === ' ') ? ' ' : joints.map((j) => (j === ' ' ? ' ' : ` ${j} `)).join('*');
  return [...hosts].map((host) => ({ e: host, who: basis(list.slice(0, act + 1)), state: list[act].state, joint }));
}

/** A value with what its variables stand for; `null` when one stands for nothing. */
function filled(value: string, variable: (name: string, deep: number) => string | null, deep = 0): string | null {
  if (!/var\(/i.test(value)) return value;
  if (deep > 20) return null;
  let done = '';
  let i = 0;
  while (i < value.length) {
    if (/^var\($/i.test(value.slice(i, i + 4)) && !/[\w-]/.test(value[i - 1] ?? '')) {
      const end = skip(value, i + 3);
      const inside = value.slice(i + 4, end - 1);
      let comma = 0;
      while (comma < inside.length && inside[comma] !== ',') comma = skip(inside, comma);
      const now = variable(inside.slice(0, comma).trim().toLowerCase(), deep + 1) ?? (comma < inside.length ? filled(inside.slice(comma + 1).trim(), variable, deep + 1) : null);
      if (now === null) return null;
      done += now;
      i = end;
      continue;
    }
    // Brackets are looked into, but not those around an address.
    const to = value[i] === '(' && !/url$/i.test(done) ? i + 1 : skip(value, i);
    done += value.slice(i, to);
    i = to;
  }
  return done;
}

/** What is said about each element of a block, for another page: without variables, and in pixels where it followed the size of the page. */
class Said {
  private readonly words: Map<Element, Word[]>;
  private readonly variables = new Map<Element, Map<string, Word[]>>();
  private readonly agreed: ReturnType<Page['agreed']>;
  private readonly size: number | null;
  constructor(private readonly page: Page, private readonly block: Set<Element>, around: Element[]) {
    this.words = page.words(block, around);
    this.agreed = page.agreed();
    for (const [e, words] of this.words) {
      const own = new Map<string, Word[]>();
      for (const w of words) if (w.name.startsWith('--') && !w.part) own.set(w.name, [...(own.get(w.name) ?? []), w]);
      if (own.size) this.variables.set(e, own);
    }
    this.size = this.sizeOf(around.at(-1));
  }
  /** How large `1rem` is; `null` when that depends on the screen. */
  private sizeOf(root: Element | undefined): number | null {
    const words = (root && this.words.get(root)?.filter(plainly)) ?? [];
    const said = words.flatMap((w) => expand({ name: w.name, value: this.value(root!, w.value, []).value ?? '' }).filter(([long]) => long === 'font-size')).at(-1);
    if (!said) return 16;
    const [, n, unit] = /^([\d.]+)(px|%|r?em)$/.exec(said[1]) ?? [];
    return n ? Number(n) * { px: 1, '%': 0.16, em: 16, rem: 16 }[unit]! : null;
  }
  private inPixels(value: string): string {
    const { size } = this;
    if (size === null || !/rem\b/i.test(value)) return value;
    return value.replace(/"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|url\([^)]*\)|(?<![\w.#-])([+-]?(?:\d*\.)?\d+)rem\b/gi, (all, n?: string) => (n === undefined ? all : `${Number((Number(n) * size).toFixed(3))}px`));
  }

  /** The condition of something that is said about `x`, for `e` in it. `undefined`: it is about something around the block. */
  private seen(e: Element, x: Element, w: Word): When | null | undefined {
    if (x === e || (!w.state && !w.host)) return w;
    if (!this.block.has(x)) return undefined;
    if (w.host) return w.state ? null : { media: w.media, state: '', host: { ...w.host, joint: w.host.joint === ' ' ? ' ' : `${w.host.joint}* ` } };
    return { media: w.media, state: '', host: { e: x, who: w.who, state: w.state, joint: ' ' } };
  }
  /** A value under these conditions. `others`: further ones under which a variable in it is another one. */
  private value(e: Element, value: string, under: When[]): { value: string | null; others: (When | null)[] } {
    const others: (When | null)[] = [];
    const variable = (from: Element) => (name: string, deep: number): string | null => {
      for (let x: Element | null = from; x; x = x.parentElement) {
        let now: string | undefined;
        for (const w of this.variables.get(x)?.get(name) ?? []) {
          const when = plainly(w) ? null : this.seen(e, x, w);
          if (plainly(w) || (when && under.some((u) => alike(u, when)))) now = w.value;
          else if (when !== undefined) others.push(when);
        }
        if (/^initial$/i.test(now ?? '')) break;
        if (now !== undefined && !/^(inherit|unset)$/i.test(now)) return filled(now, variable(x), deep);
        if (this.agreed.get(name)?.inherits === false) break;
      }
      return this.agreed.get(name)?.value ?? null;
    };
    const done = filled(value, variable(e));
    return { value: done && this.inPixels(done), others };
  }

  about(e: Element): Word[] {
    const all: Word[] = [];
    const add = (w: Word, value: string | null) => {
      // With a variable that stands for nothing, what was said before does not count either.
      const now = { ...w, value: value ?? 'unset' };
      const names = about(now);
      if (names.length && (value !== null || all.some((old) => about(old).some((n) => names.includes(n))))) all.push(now);
    };
    for (const w of this.words.get(e)!) {
      if (w.name.startsWith('--')) continue;
      const { value, others } = this.value(e, w.value, [w]);
      add(w, value);
      for (const [i, when] of others.entries()) {
        if (when && others.slice(0, i).some((o) => o && alike(o, when))) continue;
        const both = when && together(w, when);
        const now = both && this.value(e, w.value, [w, when]).value;
        if (!both) this.page.lost.add(w.selector);
        else if (now !== value) add({ ...w, ...both }, now);
      }
    }
    return all;
  }
}

type Rule = Pick<Word, 'media' | 'host' | 'state' | 'part'> & { list: string[]; from: string };
/**
 * The element as a block: `<style>` with rules for the mouse, for phones and the like, if there are
 * any, and the element with everything else written into it. `null`: it is no whole element.
 * `lost`: rules about it of which something could not come along.
 */
export function kept(html: string, files: Files, at: number): { html: string; lost: string[] } | null {
  const source = new Source(html);
  if (source.textOf(at) === null) return null;
  const page = new Page(source, files);
  const own = page.whole(at);
  const around: Element[] = [];
  for (let e = own[0]?.parentElement; e; e = e.parentElement) around.push(e);
  const said = new Said(page, new Set(own), around);

  const looks = new Map<Element, { style: string; rules: Rule[] }>();
  /** For whom an element is the host. */
  const roles = new Map<Element, Set<string>>();
  let count = 0;
  for (const e of own) {
    const all = said.about(e);
    const base = new Map<string, Word>();
    for (const w of all) if (plainly(w)) for (const long of about(w)) base.set(long, w);
    const style: string[] = [];
    const rules: Rule[] = [];
    for (const w of all) {
      const { name, value, media, host, state, part, rank } = w;
      const names = about(w);
      const lost = names.filter((long) => {
        const other = base.get(long);
        return !part && other !== undefined && other !== w && more(rank, other.rank) < 0;
      });
      if (lost.length === names.length) continue;
      if (plainly(w)) {
        // Of a file whose name is only known later, a browser can say nothing. What counts more comes behind it.
        const rest = lost.length && !UNKNOWN.test(value) ? without(name, value, lost) : null;
        style.push(...Object.entries(rest ?? { [name]: value }).map(([name, value]) => `${name}: ${value}`));
        continue;
      }
      // Here also what sets something back is needed.
      const parts = lost.length && !UNKNOWN.test(value) ? expand(w).filter(([long]) => !lost.includes(long)) : [[name, value]];
      const list = parts.map(([name, value]) => `${name}: ${value} !important;`);
      const from = `${rank.order} ${w.selector}`;
      const last = rules.at(-1);
      if (last?.from === from && last.part === part && alike(last, w)) last.list.push(...list);
      else if (++count > MOST) throw tooLarge();
      else rules.push({ media, host, state, part, list, from });
      if (host) roles.set(host.e, (roles.get(host.e) ?? new Set()).add(host.who));
    }
    looks.set(e, { style: style.join('; '), rules });
  }

  // Elements that look the same share a name. Whoever is a host stands before those it is one for.
  const names = new Map<Element, string>();
  const known = new Map<string, string>();
  const css: string[] = [];
  for (const [e, { rules }] of looks) {
    const as = [...(roles.get(e) ?? [])].sort().join(', ');
    if (!rules.length && !as) continue;
    const write = (name: string) => {
      const heaviest = new Map<string, number[]>();
      const texts = rules.map(({ media, host, state, part, list }) => {
        const before = host ? `.${names.get(host.e)}${host.state}${host.joint}` : '';
        // What comes later has to count more: at home that was so.
        const most = heaviest.get(part) ?? [0, 0, 0];
        let own = `.${name}`;
        while (heavier(weight(before + own + state), most) < 0) own += `.${name}`;
        heaviest.set(part, weight(before + own + state));
        const rule = `${before}${own}${state}${part} { ${list.join(' ')} }`;
        return media ? `@media ${media} {\n  ${rule}\n}` : rule;
      });
      return texts.filter((text, i) => texts.lastIndexOf(text) === i);
    };
    const key = JSON.stringify([write('x'), as]);
    const name = known.get(key) ?? `look-${known.size + 1}`;
    if (!known.has(key)) css.push(...write(name));
    known.set(key, name);
    names.set(e, name);
  }

  const steps = new Steps(source);
  const edits = own.flatMap((e) => {
    const place = Number(e.getAttribute('data-look-at'));
    return [source.setAttribute(place, 'style', looks.get(e)!.style || null), source.setAttribute(place, 'class', names.get(e) ?? null)].flatMap((c) => c?.edits ?? []);
  });
  steps.next(() => ({ edits, at }));
  // What styles in it say is said by now, and they would be about the next page as well.
  const styles = () => steps.source.styles(true).filter((s) => steps.source.find(s.at)?.path.some((p) => p.at === steps.where(at)));
  for (let last = styles().at(-1); last; last = styles().at(-1)) if (!steps.next((s) => s.remove(last!.at))) return null;
  const text = steps.source.textOf(steps.where(at));
  if (text === null || css.some((rule) => /<\/style/i.test(rule))) return null;
  return { html: `${css.length ? `<style>\n${css.join('\n')}\n</style>\n` : ''}${text}`, lost: [...page.lost] };
}

// ---- into another page ----

/** They come from what is around an element, so a block takes them on from the page where it says nothing about them. */
const TAKEN_ON = /^(color$|font|line-height$|letter-spacing$|word-|text-(align|indent|transform|shadow|rendering|wrap)|white-space|overflow-wrap$|hyphen|tab-size$|direction$|visibility$|cursor$|list-style|quotes$|caption-side$|border-(collapse|spacing)|empty-cells$|-webkit-|accent-color$|caret-color$|color-scheme$|orphans$|widows$|pointer-events$)/;
/** What the page says about the form of its elements does not count for those of a block that say nothing about it. */
function apart(source: Source, files: Files, at: number): Change {
  const page = new Page(source, files);
  const own = page.whole(at);
  const words = page.words(new Set(own));
  /** What each element says, and those around it in the block. */
  const above = new Map<Element, Set<string>>();
  const edits = own.flatMap((e) => {
    const said = new Set(words.get(e)!.filter((w) => w.rank.inside).flatMap(about));
    const around = (e.parentElement && above.get(e.parentElement)) ?? new Set<string>();
    above.set(e, said.size ? new Set([...around, ...said]) : around);
    const hints = hintsOf(e);
    const { style } = document.createElement('i');
    for (const w of words.get(e)!) {
      if (w.rank.inside || w.look || w.part) continue;
      for (const long of about(w)) {
        if (said.has(long) || long.startsWith('--') || (TAKEN_ON.test(long) && !around.has(long) && !hints[long])) continue;
        style.setProperty(long, hints[long] ?? 'revert');
        if (!style.getPropertyValue(long)) style.setProperty(long, 'revert');
      }
    }
    // In front: what the block says about the same in other words counts more.
    const now = [style.cssText.replace(/;$/, ''), e.getAttribute('style')?.trim().replace(/;$/, '')].filter(Boolean).join('; ');
    return style.length ? (source.setAttribute(Number(e.getAttribute('data-look-at')), 'style', now)?.edits ?? []) : [];
  });
  return { edits, at };
}

const BLOCK = /^\s*(?:<style>([\s\S]*?)<\/style>\s*)?(<([a-z][\w:-]*)[\s\S]*?)\s*$/i;
/** Where a block goes: behind this element, or to a place between others. */
export type Goal = { after: number } | { spot: Spot };
/** Puts a block into a page, as one change. `saysAll`: everything says itself how it looks, as in emails. `null`: it cannot stand there. */
export function used(source: Source, files: Files, block: string, goal: Goal, saysAll: boolean): Restyled | null {
  const { html } = source;
  const [, css = '', text, tag] = BLOCK.exec(block) ?? [];
  if (!text) return null;
  const last = [html, ...Object.values(files)].flatMap((x) => [...x.matchAll(LOOK)]).reduce((most, [, n]) => Math.max(most, Number(n)), 0);
  const renamed = (x: string, names: RegExp) => x.replace(names, (_, before: string, n: string) => `${before}look-${last + Number(n)}`);
  const own = renamed(text, /(\sclass="?)look-(\d+)(?=["\s>])/g);
  const steps = new Steps(source);
  let at = -1;
  const next = (act: (source: Source) => Change | null) => {
    const done = steps.next(act);
    if (done && at >= 0) at = done.moved(at);
    return done;
  };
  const put = next((s) => ('after' in goal ? s.paste(goal.after, tag.toLowerCase(), own) : s.pasteAt(goal.spot, tag.toLowerCase(), own)));
  if (put?.at == null) return null;
  at = put.at;
  next((s) => s.ownNames(at));
  if (css.trim() && !next((s) => s.addStyles(renamed(css.trim(), /(\.)look-(\d+)(?![\w-])/g)))) return null;
  if (!saysAll) next((s) => apart(s, files, at));
  return { edits: steps.edits(), at, from: [], all: [at], files: {} };
}
