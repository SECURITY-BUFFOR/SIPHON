/**
 * Rules of styles (CSS), as text and as changes of that text. Whatever is not changed stays as it
 * was written, also what no browser understands.
 */
import { apply, type Edit } from './edits';

export type Declaration = { name: string; value: string; important: boolean; /** With the `;` behind it. */ from: number; to: number; /** Its value, without `!important`. */ at: number; end: number };
export type Rule = {
  selector: string;
  /** The condition of the `@media` around it. */
  media: string | null;
  /** It is in a `@layer`, so it counts less than those that are not. */
  layered: boolean;
  /** What a browser has to know, by the `@supports` around it. */
  supports: string[];
  /** It stands under a condition of which nobody can say here whether it holds. */
  unsure: boolean;
  /** There are more rules in it. Those are not read. */
  nested: boolean;
  from: number;
  to: number;
  /** Behind `{`, and where `}` stands. */
  open: number;
  close: number;
  list: Declaration[];
};
/** One sheet that another one brings in. */
export type Import = Pick<Rule, 'media' | 'layered' | 'supports'> & { address: string };
type Block = { name: string; media: string | null; from: number; to: number; open: number; close: number; depth: number };
type Sheet = {
  rules: Rule[];
  /** Also those that belong to no element, such as in `@font-face`. */
  all: Declaration[];
  blocks: Block[];
  imports: Import[];
  /** How many `}` are missing at the end. `null`: something else has no end, so nothing can follow. */
  missing: number | null;
};

const UNSURE = new Set(['container', 'scope', 'document', '-moz-document', 'starting-style']);
const GROUPS = new Set(['media', 'supports', 'layer', ...UNSURE]);
const PLACEHOLDER = /\{\{[\w.\s-]*\}\}/y;
const SPACE = /[\s]/;

/** Where the next thing ends: a comment, a text in quotes, whatever stands in brackets, or one letter. */
export function skip(css: string, i: number): number {
  const c = css[i];
  if (c === '/' && css[i + 1] === '*') {
    const end = css.indexOf('*/', i + 2);
    return end < 0 ? css.length : end + 2;
  }
  if (c === '\\') return Math.min(i + 2, css.length);
  if (c === '"' || c === "'") {
    for (let n = i + 1; n < css.length; n++) {
      if (css[n] === '\\') n++;
      else if (css[n] === c) return n + 1;
      // A line end takes the text for finished.
      else if (css[n] === '\n') return n;
    }
    return css.length;
  }
  if (c === '{' && css[i + 1] === '{') {
    PLACEHOLDER.lastIndex = i;
    if (PLACEHOLDER.test(css)) return PLACEHOLDER.lastIndex;
  }
  if (c !== '(' && c !== '[') return i + 1;
  if (c === '(' && /url$/i.test(css.slice(Math.max(0, i - 3), i))) {
    let n = i + 1;
    while (SPACE.test(css[n] ?? '')) n++;
    if (css[n] !== '"' && css[n] !== "'") {
      for (; n < css.length; n++) {
        if (css[n] === '\\') n++;
        else if (css[n] === ')') return n + 1;
      }
      return css.length;
    }
  }
  // Not by calling itself: there may be very many in each other.
  const open = [c === '(' ? ')' : ']'];
  let n = i + 1;
  while (n < css.length && open.length) {
    if (css[n] === open.at(-1)) {
      open.pop();
      n++;
    } else if (css[n] === '(' || css[n] === '[') {
      open.push(css[n] === '(' ? ')' : ']');
      n++;
    } else n = skip(css, n);
  }
  return n;
}
const COMMENTS = /\/\*[\s\S]*?(?:\*\/|$)/g;
export const plain = (text: string) => (text.includes('/*') ? text.replace(COMMENTS, ' ') : text).trim();

/** Both conditions together. */
export function both(one: string | null, other: string | null): string | null {
  if (!one?.trim() || !other?.trim()) return one?.trim() || other?.trim() || null;
  return one.split(',').flatMap((a) => other.split(',').map((b) => `${a.trim()} and ${b.trim()}`)).join(', ');
}
/** What stands before the comments and spaces at its end. */
function untilComments(text: string): string {
  let now = text.trimEnd();
  while (now.endsWith('*/') && now.includes('/*')) now = now.slice(0, now.lastIndexOf('/*')).trimEnd();
  return now;
}
const IMPORT = /^@import(?=[\s"'])\s*(?:url\(\s*(?:"([^"]*)"|'([^']*)'|([^"')]*))\s*\)|"([^"]*)"|'([^']*)')\s*([\s\S]*)$/i;
function readImport(text: string): Import | null {
  const [all, ...found] = IMPORT.exec(text) ?? [];
  const address = found.slice(0, 5).find((x) => x !== undefined)?.trim();
  if (all === undefined || !address) return null;
  let rest = found[5].trim();
  const layer = /^layer(?![\w-])(\([^)]*\))?\s*/i.exec(rest);
  if (layer) rest = rest.slice(layer[0].length);
  const supports = [];
  if (/^supports\(/i.test(rest)) {
    const end = skip(rest, 8);
    const about = rest.slice(9, end - 1).trim();
    // A declaration stands without brackets of its own there.
    supports.push(/^[\w-]+\s*:/.test(about) ? `(${about})` : about);
    rest = rest.slice(end).trim();
  }
  return { address, media: rest || null, layered: !!layer, supports };
}

function declaration(css: string, from: number, end: number, to: number): Declaration | null {
  // Comments before it belong to nothing.
  let start = from;
  while (start < end) {
    if (SPACE.test(css[start])) start++;
    else if (css[start] === '/' && css[start + 1] === '*') start = skip(css, start);
    else break;
  }
  const name = /^(--[^\s:;{}]*|-?[a-z_][\w-]*)\s*:/i.exec(css.slice(start, Math.min(end, start + 200)));
  if (!name) return null;
  let at = start + name[0].length;
  while (at < end && SPACE.test(css[at])) at++;
  const text = css.slice(at, end);
  const said = untilComments(text);
  const important = /!\s{0,99}important$/i.exec(said.slice(-120));
  const last = at + (important ? untilComments(said.slice(0, said.length - important[0].length)) : said).length;
  return { name: name[1].toLowerCase(), value: plain(css.slice(at, last)), important: !!important, from: start, to: to > end ? to : at + text.trimEnd().length, at, end: last };
}

/** Reads a whole sheet, or only declarations as in the `style` of an element. */
function read(css: string, inline = false): Sheet {
  const sheet: Sheet = { rules: [], all: [], blocks: [], imports: [], missing: 0 };
  type Open = { rule: Rule | null; block: Block | null; group: boolean } & Pick<Rule, 'media' | 'layered' | 'supports' | 'unsure'>;
  const none = { media: null, layered: false, supports: [], unsure: false };
  const open: Open[] = inline ? [{ rule: null, block: null, group: false, ...none }] : [];
  let start = 0;
  let i = 0;
  let broken = false;
  /** Where it begins, behind spaces and comments. */
  const begin = (from: number, to: number) => {
    while (from < to && (SPACE.test(css[from]) || css.startsWith('/*', from) || css.startsWith('<!--', from) || css.startsWith('-->', from))) {
      if (css.startsWith('/*', from)) from = skip(css, from);
      else from += SPACE.test(css[from]) ? 1 : css[from] === '<' ? 4 : 3;
    }
    return from;
  };
  const tell = (end: number, to: number) => {
    const now = open.at(-1);
    const found = declaration(css, start, end, to);
    if (!found) return;
    sheet.all.push(found);
    now?.rule?.list.push(found);
  };
  const close = (at: number, to: number) => {
    const { rule, block } = open.pop()!;
    if (rule) Object.assign(rule, { close: at, to });
    if (block) Object.assign(block, { close: at, to });
  };
  while (i < css.length) {
    const now = open.at(-1);
    const rules = !now || now.group;
    const c = css[i];
    if (c === ';') {
      if (rules) {
        const from = begin(start, i);
        // Between rules it ends nothing: it is taken for the beginning of the next one, which is wrong then.
        if (css[from] !== '@') broken = true;
        else {
          const found = i - from < 2000 && !open.length && !sheet.rules.length && !sheet.blocks.length ? readImport(plain(css.slice(from, i))) : null;
          if (found) sheet.imports.push(found);
        }
      } else tell(i, i + 1);
      i++;
      if (!rules || !broken) start = i;
    } else if (c === '}' && open.length > (inline ? 1 : 0)) {
      if (!rules) tell(i, i);
      close(i, ++i);
      [start, broken] = [i, false];
    } else if (c === '{' && !(css[i + 1] === '{' && skip(css, i) > i + 1)) {
      const from = begin(start, i);
      const head = plain(css.slice(from, i));
      const place = { from, to: css.length, open: i + 1, close: css.length };
      const [, name = '', about = ''] = (!broken && /^@([\w-]+)\s*([\s\S]*)$/.exec(head)) || [];
      const at = name.toLowerCase();
      const around = now ?? none;
      const media = at === 'media' ? both(around.media, about) : around.media;
      // More conditions in each other than anybody writes are not put together.
      const many = open.length >= 50 || (media?.length ?? 0) > 5000;
      const conditions = {
        media: many ? around.media : media,
        layered: at === 'layer' || around.layered,
        supports: at === 'supports' && !many ? [...around.supports, about.trim()] : around.supports,
        unsure: around.unsure || UNSURE.has(at) || many,
      };
      const block = at ? { name: at, media: conditions.media, depth: open.length, ...place } : null;
      if (block) sheet.blocks.push(block);
      const frames = at.endsWith('keyframes') || now?.block?.name.endsWith('keyframes');
      const rule = !at && !broken && rules && !frames ? { selector: head, ...conditions, nested: false, list: [], ...place } : null;
      if (rule) sheet.rules.push(rule);
      if (now?.rule) now.rule.nested = true;
      open.push({ rule, block, group: rules && (GROUPS.has(at) || at.endsWith('keyframes')), ...conditions });
      broken = false;
      start = ++i;
    } else i = skip(css, i);
  }
  const last = open.at(-1);
  if (last && !last.group) tell(css.length, css.length);
  // The last statement needs no `;`.
  if (!open.length && css[begin(start, i)] === '@' && !sheet.rules.length && !sheet.blocks.length && i - start < 2000) sheet.imports.push(...[readImport(plain(css.slice(begin(start, i))))].filter((x) => x !== null));
  const rest = css.slice(start);
  // A comment, a text or a bracket without an end would take in whatever follows.
  const ends = (text: string) => {
    let n = 0;
    while (n < text.length) {
      const c = text[n];
      const to = skip(text, n);
      if (to === text.length && ((c === '/' && text[n + 1] === '*' && !text.endsWith('*/')) || (/["'([]/.test(c) && to > n + 1 && !/["')\]]$/.test(text)) || (/["'([\\]/.test(c) && to === n + 1))) return false;
      n = to;
    }
    return true;
  };
  const unread = !open.length && plain(rest).replace(/<!--|-->/g, '').trim() !== '';
  sheet.missing = unread || !ends(rest) ? null : open.length - (inline ? 1 : 0);
  return sheet;
}

/** The last ones that were read: most of them do not change while somebody works on a page. */
const known = new Map<string, Sheet>();
function sheet(css: string): Sheet {
  const now = known.get(css) ?? read(css);
  known.delete(css);
  known.set(css, now);
  if (known.size > 30) known.delete(known.keys().next().value!);
  return now;
}
/** The rules about elements, in their order. */
export const rules = (css: string): Rule[] => sheet(css).rules;
/** The sheets that this one brings in. */
export const imports = (css: string): Import[] => sheet(css).imports;

// ---- changes ----

const SIDES = ['top', 'right', 'bottom', 'left'];
const LINES = ['width', 'style', 'color'];
/** What a value for several things at once says something about. */
const COVERS: Record<string, string[]> = {
  padding: SIDES.map((s) => `padding-${s}`),
  margin: SIDES.map((s) => `margin-${s}`),
  background: ['color', 'image', 'position', 'size', 'repeat', 'attachment', 'origin', 'clip'].map((x) => `background-${x}`),
  border: [...SIDES.flatMap((s) => [`border-${s}`, ...LINES.map((x) => `border-${s}-${x}`)]), ...LINES.map((x) => `border-${x}`)],
  ...Object.fromEntries(SIDES.map((s) => [`border-${s}`, LINES.map((x) => `border-${s}-${x}`)])),
  ...Object.fromEntries(LINES.map((x) => [`border-${x}`, SIDES.map((s) => `border-${s}-${x}`)])),
  'border-radius': ['top-left', 'top-right', 'bottom-right', 'bottom-left'].map((x) => `border-${x}-radius`),
  font: ['font-family', 'font-size', 'font-weight', 'font-style', 'line-height', 'font-variant', 'font-stretch'],
  gap: ['row-gap', 'column-gap'],
  overflow: ['overflow-x', 'overflow-y'],
};
/** Whether a value for the one says something about the other, too. */
export const covers = (one: string, other: string) => Object.hasOwn(COVERS, one) && COVERS[one].includes(other);
/** A value that says nothing but a colour. */
const COLOUR = /^(#[\da-f]{3,8}|[a-z]+|(rgb|hsl)a?\([^()]*\))$/i;

/** Whether this can stand as a value without ending it, or reaching over its end. */
export function fits(value: string): boolean {
  const rest = value.replace(/"(?:[^"\\\n]|\\[^\n])*"|'(?:[^'\\\n]|\\[^\n])*'|\{\{[\w.\s-]*\}\}/g, 'x');
  if (!value.trim() || /[{};\\<"']|\/\*/.test(rest)) return false;
  let depth = 0;
  for (const c of rest) {
    if (c === '(') depth++;
    if (c === ')' && --depth < 0) return false;
  }
  return !depth;
}

type Styles = Record<string, string | null>;
/** What a value for several things says without some of them: only a browser knows. `null` when that is not possible. */
export type Without = (name: string, value: string, gone: string[]) => Record<string, string> | null;
/** Whether these declarations say all that was asked for. */
const says = (list: Declaration[], styles: Styles) =>
  Object.entries(styles).every(([name, value]) => (value === null ? !list.some((d) => d.name === name || covers(d.name, name)) : list.some((d) => (d.name === name || covers(d.name, name)) && d.value === plain(value))));

/** Where `!important` ends behind the value. */
const behind = (css: string, d: Declaration) => (d.important ? d.end + (/^(?:\s|\/\*[\s\S]*?\*\/)*!\s*important/i.exec(css.slice(d.end, d.to))?.[0].length ?? 0) : d.end);
/** Changes what a rule says. `null` for a value takes it away. Returns `null` when that is not possible. */
export function setIn(css: string, rule: Rule, styles: Styles, important = false, without?: Without): Edit[] | null {
  if (!Object.values(styles).every((v) => v === null || fits(v))) return null;
  const edits = editsIn(css, rule, styles, important, without);
  if (!edits) return null;
  const own = css.slice(rule.from, rule.to);
  const now = apply(own, edits.map((e) => ({ ...e, from: Math.max(0, e.from - rule.from), to: Math.min(own.length, e.to - rule.from) })));
  // Something in it without an end takes in whatever is added.
  const [again] = read(now).rules;
  const gone = !now.trim() && Object.values(styles).every((v) => v === null);
  return gone || (again && says(again.list, styles) && again.to === now.length && (own.at(-1) !== '}' || again.close === now.length - 1)) ? edits : null;
}
function editsIn(css: string, rule: Rule, styles: Styles, important: boolean, without?: Without): Edit[] | null {
  const gone = new Set<Declaration>();
  const changed = new Map<Declaration, string>();
  const more: string[] = [];
  /** Those of which only a part goes. */
  const parts = new Map<Declaration, string[]>();
  const [first] = rule.list;
  const between = first ? /:\s*$/.exec(css.slice(first.from, first.at))![0] : ': ';
  for (const [asked, value] of Object.entries(styles)) {
    let name = asked;
    let same = rule.list.filter((d) => d.name === name && !gone.has(d));
    // `background: red` is a colour, too.
    const whole = rule.list.filter((d) => covers(d.name, name)).at(-1);
    if (name === 'background-color' && !same.length && whole?.name === 'background' && COLOUR.test(whole.value)) {
      name = 'background';
      same = rule.list.filter((d) => d.name === name);
    }
    const counts = same.filter((d) => d.important).at(-1) ?? same.at(-1);
    for (const d of rule.list) if ((d.name === name && d !== counts) || (value !== null && covers(name, d.name)) || (value === null && d === counts)) gone.add(d);
    if (value === null) {
      for (const d of rule.list) if (!gone.has(d) && covers(d.name, name)) parts.set(d, [...(parts.get(d) ?? []), name]);
      continue;
    }
    const text = `${value.trim()}${important || counts?.important ? ' !important' : ''}`;
    const later = counts && rule.list.some((d) => d.from > counts.from && !gone.has(d) && covers(d.name, name));
    if (counts && !later) {
      if (css.slice(counts.at, counts.end) + (counts.important ? ' !important' : '') !== text) changed.set(counts, text);
    } else {
      if (counts) gone.add(counts);
      more.push(`${name}${between}${text}`);
    }
  }
  const split = new Map<Declaration, string>();
  for (const [d, names] of parts) {
    if (gone.has(d)) continue;
    const rest = without?.(d.name, d.value, names);
    if (!rest) return null;
    const said = Object.entries(rest).map(([name, value]) => `${name}${between}${value}${d.important ? ' !important' : ''}`);
    if (said.length) split.set(d, said.join(css.slice(d.at - 1, d.at) === ':' ? ';' : '; '));
    else gone.add(d);
  }
  const kept = rule.list.filter((d) => !gone.has(d));
  const body = css.slice(rule.open, rule.close);
  if (!kept.length && !more.length && gone.size) {
    const rest = rule.list.reduceRight((text, d) => text.slice(0, d.from - rule.open) + text.slice(d.to - rule.open), body);
    if (!rest.replace(/[\s;]/g, '')) {
      // With the line it stands on.
      let from = rule.from;
      while (from && /[ \t]/.test(css[from - 1])) from--;
      const line = /^[ \t]*(\r?\n|$)/.exec(css.slice(rule.to));
      const begins = !from || css[from - 1] === '\n';
      if (!line || !begins) return [{ from: rule.from, to: rule.to, insert: '' }];
      // The last line has no end of its own, but one before it.
      if (!line[1] && from) from -= css[from - 2] === '\r' ? 2 : 1;
      return [{ from, to: rule.to + line[0].length, insert: '' }];
    }
  }
  const edits: Edit[] = [];
  for (const d of gone) {
    // The spaces before it go with it.
    let from = d.from;
    while (from > rule.open && SPACE.test(css[from - 1])) from--;
    edits.push({ from, to: d.to, insert: '' });
  }
  const rest = kept.at(-1);
  for (const [d, text] of changed) edits.push({ from: d.at, to: behind(css, d), insert: text });
  for (const [d, text] of split) edits.push({ from: d.from, to: behind(css, d), insert: text });
  const model = rest ?? rule.list.at(-1);
  if (more.length) {
    if (!model) edits.push({ from: rule.open, to: rule.close, insert: /\S/.test(body) ? `${body.trimEnd()} ${more.join('; ')}; ` : ` ${more.join('; ')}; ` });
    else {
      let from = model.from;
      while (from > rule.open && SPACE.test(css[from - 1])) from--;
      const lead = css.slice(from, model.from) || (rule.list.length > 1 ? /\s*$/.exec(css.slice(rule.open, rule.list[1].from))![0] : between.slice(1) && ' ');
      const ended = css[model.to - 1] === ';';
      const at = rest ? rest.to : rule.open;
      edits.push({ from: at, to: at, insert: `${rest && !ended ? ';' : ''}${more.map((m) => lead + m).join(';')}${ended ? ';' : ''}` });
    }
  } else if (rest && gone.size && css[rest.to - 1] === ';' && css[rule.list.at(-1)!.to - 1] !== ';') {
    // The last one had no `;`, so the one that is last now has none either.
    edits.push({ from: rest.to - 1, to: rest.to, insert: '' });
  }
  return edits.sort((a, b) => a.from - b.from || a.to - b.to);
}
export const sameMedia = (one: string | null, other: string | null) => (one ?? '').replace(/\s+/g, '').toLowerCase() === (other ?? '').replace(/\s+/g, '').toLowerCase();
/** The declarations in the `style` of an element. */
export const inline = (style: string): Declaration[] => read(style, true).all;
/** The `style` of an element with these changes; `null` when it is empty then, `undefined` when it is not possible. */
export function setInline(style: string, styles: Styles, important = false, without?: Without): string | null | undefined {
  if (!Object.values(styles).every((v) => v === null || fits(v))) return undefined;
  const list = inline(style);
  const rule: Rule = { selector: '', media: null, layered: false, supports: [], unsure: false, nested: false, from: 0, to: style.length, open: 0, close: style.length, list };
  const added = Object.entries(styles).flatMap(([name, value]) => (value === null ? [] : `${name}: ${value.trim()}${important ? ' !important' : ''}`));
  let now: string;
  if (list.length) {
    const edits = editsIn(style, rule, styles, important, without);
    if (!edits) return undefined;
    now = apply(style, edits);
  } else if (added.length) {
    const before = style.trim().replace(/;$/, '');
    now = [...(before ? [before] : []), ...added].join('; ');
  } else return style;
  if (now === style) return style;
  const again = inline(now);
  // Something without an end takes in whatever is added.
  if (!says(again, styles)) return undefined;
  return again.length ? now.trim() : null;
}

/** A rule as SIPHON writes it. */
export const written = (selector: string, styles: Record<string, string>, important = false) => `${selector} { ${Object.entries(styles).map(([name, value]) => `${name}: ${value.trim()}${important ? ' !important' : ''};`).join(' ')} }`;
/** Adds a rule. One for all widths stands before those for some, which would not count otherwise. `null`: nothing can be added. */
export function addRule(css: string, selector: string, media: string | null, styles: Record<string, string>, important = false): Edit[] | null {
  const edits = ruleAdded(css, selector, media, styles, important);
  // What stands before it may take it in.
  return edits && sheet(apply(css, edits)).rules.length === sheet(css).rules.length + 1 ? edits : null;
}
function ruleAdded(css: string, selector: string, media: string | null, styles: Record<string, string>, important: boolean): Edit[] | null {
  if (!Object.values(styles).every(fits) || /[{}]/.test(selector)) return null;
  const { blocks, missing } = sheet(css);
  if (missing === null) return null;
  const line = css.includes('\r\n') ? '\r\n' : '\n';
  const text = written(selector, styles, important);
  const group = media === null ? undefined : blocks.filter((b) => b.name === 'media' && !b.depth && sameMedia(b.media, media) && b.to > b.close).at(-1);
  if (group) {
    const inside = css.slice(group.open, group.close);
    const lead = /(\r?\n[ \t]*)\S[^\n]*\s*$/.exec(inside)?.[1] ?? `${line}  `;
    const end = group.open + inside.trimEnd().length;
    return [{ from: end, to: end, insert: `${lead}${text}${inside.includes('\n') ? '' : line}` }];
  }
  let at = css.trimEnd().length;
  let before = missing ? '}'.repeat(missing) : '';
  if (media === null && !missing) {
    for (const b of [...blocks].reverse()) {
      if (b.depth) continue;
      if (b.name !== 'media' || css.slice(b.to, at).trim()) break;
      at = b.from;
    }
  }
  const whole = media === null ? text : `@media ${media} {${line}  ${text}${line}}`;
  const follows = css.slice(at);
  if (follows.trim()) return [{ from: at, to: at, insert: `${whole}${line}${/[ \t]*$/.exec(css.slice(0, at))![0]}` }];
  if (!css.trim()) return [{ from: css.length, to: css.length, insert: `${whole}${line}` }];
  const lead = /(?:^|\n)([ \t]*)[^\n]*$/.exec(css.slice(0, at))![1];
  before += `${line}${missing ? '' : lead}`;
  return [{ from: at, to: at, insert: before + whole.replace(/\n/g, `\n${missing ? '' : lead}`) }];
}

// ---- colours and fonts ----

const COLOURED = /^(--.*|.*color|background.*|border.*|outline.*|fill|stroke|.*shadow|column-rule.*|text-decoration.*|text-emphasis.*)$/;
export type Colour = { from: number; to: number; colour: string };
/** Every colour that is a value. `known` says which one a word is. `inline`: it is the `style` of an element. */
export function colours(css: string, known: (word: string) => string | null, inline = false): Colour[] {
  const list: Colour[] = [];
  const add = (from: number, to: number) => {
    const colour = known(css.slice(from, to));
    if (colour) list.push({ from, to, colour });
  };
  for (const { name, at, end } of read(css, inline).all) {
    const [value, words] = [css.slice(at, end), COLOURED.test(name)];
    let i = 0;
    while (i < value.length) {
      if (words && value.startsWith('{{', i)) {
        const to = skip(value, i);
        add(at + i, at + to);
        i = to;
        continue;
      }
      const rest = value.slice(i, i + 40);
      const word = /^(#[\da-f]+|-?[a-z][\w-]*)/i.exec(rest)?.[0];
      if (!word) {
        // Brackets are looked into: there are colours in a `linear-gradient()`.
        i = value[i] === '(' ? i + 1 : skip(value, i);
        continue;
      }
      const next = i + word.length;
      if (value[next] === '(') {
        const to = skip(value, next);
        if (/^(rgb|hsl|hwb|lab|lch|oklab|oklch|color)a?$/i.test(word)) {
          add(at + i, at + to);
          i = to;
        } else i = /^url$/i.test(word) ? to : next + 1;
      } else {
        if (words && !/[\w-]/.test(value[i - 1] ?? '')) add(at + i, at + next);
        i = next;
      }
    }
  }
  return list;
}

export type Font = { from: number; to: number; font: string };
const SIZE = /(?:^|\s)(?:\d*\.?\d+(?:[a-z]+|%)|(?:xx?-)?(?:small|large)|medium|smaller|larger|(?:calc|clamp|min|max)\([^)]*\))(?:\s*\/\s*[^\s]+)?\s+/i;
/** Every list of fonts that something is written in. */
export function fonts(css: string, inline = false): Font[] {
  const { all, blocks } = read(css, inline);
  const faces = blocks.filter((b) => b.name === 'font-face');
  return all.flatMap(({ name, at, end, from }) => {
    if ((name !== 'font-family' && name !== 'font') || faces.some((f) => from > f.from && from < f.to)) return [];
    const value = css.slice(at, end);
    const size = name === 'font' ? SIZE.exec(value) : null;
    if (name === 'font' && !size) return [];
    const start = size ? size.index + size[0].length : 0;
    const font = plain(value.slice(start)).replace(/\s*,\s*/g, ', ').replace(/\s+/g, ' ');
    return font && !/^(inherit|initial|unset|revert)$/i.test(font) ? [{ from: at + start, to: end, font }] : [];
  });
}
