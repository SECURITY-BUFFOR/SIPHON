/** Which elements a rule is about, in which state and on which screens, and how much it counts. */
import { plain, skip } from './styles';

/** The selectors in a list of them. */
export function split(selectors: string): string[] {
  const list: string[] = [];
  let start = 0;
  let i = 0;
  while (i < selectors.length) {
    if (selectors[i] === ',') {
      list.push(selectors.slice(start, i));
      start = i + 1;
    }
    i = skip(selectors, i);
  }
  return [...list, selectors.slice(start)].map(plain).filter(Boolean);
}
const PARTS = /\\.|\[(?:[^\]"']|"[^"]*"|'[^']*')*\]?|#(?:[\w-]|\\.|[^\x00-\x7f])+|\.(?:[\w-]|\\.|[^\x00-\x7f])+|(::?)([\w-]+)(\()?|(?:[\w-]|[^\x00-\x7f])+|\*/g;
const OLD_ELEMENTS = new Set(['before', 'after', 'first-line', 'first-letter']);
const HEAVIEST = new Set(['is', 'not', 'has', 'matches', 'any', '-webkit-any', '-moz-any']);
/** How much a selector counts: ids, then classes and the like, then elements. */
export function weight(selector: string, deep = 0): [number, number, number] {
  const sum: [number, number, number] = [0, 0, 0];
  if (deep > 20) return sum;
  PARTS.lastIndex = 0;
  const parts = new RegExp(PARTS.source, 'g');
  for (let m = parts.exec(selector); m; m = parts.exec(selector)) {
    const [text, colons, name, bracket] = m;
    if (colons) {
      let inside = '';
      if (bracket) {
        const end = skip(selector, parts.lastIndex - 1);
        inside = selector.slice(parts.lastIndex, end - 1);
        parts.lastIndex = Math.max(end, parts.lastIndex);
      }
      const what = name.toLowerCase();
      if (HEAVIEST.has(what)) {
        const heaviest = split(inside).map((s) => weight(s, deep + 1)).sort(heavier).at(-1);
        heaviest?.forEach((n, i) => (sum[i] += n));
      } else if (colons === '::' || OLD_ELEMENTS.has(what)) sum[2]++;
      else if (what !== 'where') sum[1]++;
    } else if (text[0] === '#') sum[0]++;
    else if (text[0] === '.' || text[0] === '[') sum[1]++;
    else if (text !== '*' && text[0] !== '\\') sum[2]++;
  }
  return sum;
}
/** Less than zero when the second one counts more. */
export const heavier = (a: number[], b: number[]) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2];


// ---- states ----

/** What somebody does with an element. */
export type State = 'normal' | 'hover' | 'focus';
const STATES: Record<string, State> = { hover: 'hover', focus: 'focus', 'focus-visible': 'focus', 'focus-within': 'focus' };
const OTHERS = new Set(['active', 'visited', 'target']);
/** The element without the state it has to be in. `null`: it is about a part of the element, or about something else. */
export function stateOf(selector: string): { base: string; state: State | null } {
  let base = '';
  let from = 0;
  const states = new Set<State | null>();
  const parts = new RegExp(PARTS.source, 'g');
  for (let m = parts.exec(selector); m; m = parts.exec(selector)) {
    const [, colons, word, bracket] = m;
    if (!colons) continue;
    const name = word.toLowerCase();
    if (bracket) {
      const end = skip(selector, parts.lastIndex - 1);
      if (/:(hover|focus|active)/i.test(selector.slice(parts.lastIndex, end))) states.add(null);
      parts.lastIndex = Math.max(end, parts.lastIndex);
    } else if (colons === '::' || OLD_ELEMENTS.has(name) || OTHERS.has(name)) states.add(null);
    else if (Object.hasOwn(STATES, name)) {
      const before = base + selector.slice(from, m.index);
      const after = selector.slice(parts.lastIndex);
      // Whoever has the mouse over an element has it over those around it, too.
      const elsewhere = /[+~]/.test(after) || (name.startsWith('focus') && name !== 'focus-within' && /[\s>]/.test(after.trim()));
      states.add(elsewhere ? null : STATES[name]);
      base = before + (/(^|[\s>+~,])$/.test(before) && !/^[.#[:\w]/.test(after) ? '*' : '');
      from = parts.lastIndex;
    }
  }
  const [state = 'normal'] = states;
  return { base: base + selector.slice(from), state: states.size > 1 ? null : state };
}
/** The same elements in this state. */
export const withState = (selector: string, state: State) => (state === 'normal' ? selector : split(selector).map((s) => `${s}:${state}`).join(', '));

const tidy = (selector: string) => plain(selector).replace(/\s+/g, ' ').replace(/ ?([>+~,]) ?/g, '$1');
/** Whether they are written the same, except for spaces. */
export const alike = (one: string, other: string) => tidy(one) === tidy(other);

// ---- screens ----

const pixels = (size: string) => parseFloat(size) * (/r?em$/i.test(size) ? 16 : 1);
const SIZE = '([\\d.]+(?:px|r?em)?)';
const AT_LEAST = new RegExp(`^\\((?:min-width ?: ?${SIZE}|width ?>=? ?${SIZE}|${SIZE} ?<=? ?width)\\)$`);
const AT_MOST = new RegExp(`^\\((?:max-width ?: ?${SIZE}|width ?<=? ?${SIZE}|${SIZE} ?>=? ?width)\\)$`);
const BETWEEN = new RegExp(`^\\(${SIZE} ?<=? ?width ?<=? ?${SIZE}\\)$`);
/** Whether rules under this condition count on a screen of this width. It is one with a mouse unless it is small. */
export function shownAt(media: string | null, width: number): boolean {
  if (!media?.trim()) return true;
  const small = width < 700;
  const holds = (part: string) => {
    const [, ...least] = AT_LEAST.exec(part) ?? [];
    if (least.length) return width >= pixels(least.find(Boolean)!);
    const [, ...most] = AT_MOST.exec(part) ?? [];
    if (most.length) return width <= pixels(most.find(Boolean)!);
    const between = BETWEEN.exec(part);
    if (between) return width >= pixels(between[1]) && width <= pixels(between[2]);
    if (part === 'all' || part === 'screen') return true;
    if (/^\((any-)?hover ?: ?hover\)$|^\((any-)?pointer ?: ?fine\)$|^\(orientation ?: ?landscape\)$/.test(part)) return !small;
    return /^\((any-)?hover ?: ?none\)$|^\((any-)?pointer ?: ?coarse\)$|^\(orientation ?: ?portrait\)$/.test(part) && small;
  };
  return media.toLowerCase().split(',').some((query) => {
    const [, not, rest] = /^\s*(not\s+|only\s+)?([\s\S]*?)\s*$/.exec(query)!;
    const all = rest.replace(/\s+/g, ' ').split(' and ').every((part) => holds(part.trim().replace(/^\( /, '(').replace(/ \)$/, ')')));
    return not?.startsWith('not') ? !all : all;
  });
}
