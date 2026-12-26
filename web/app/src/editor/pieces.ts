/** Selectors taken apart, so that what they say about one element can be said without the page around it. */
import { split } from './selectors';
import { plain, skip } from './styles';

/** One element of a selector. `joint`: how it stands to the one before. `state`: what somebody does with it. `part`: something in it that has no tag, such as `::before`. */
export type Piece = { joint: string; base: string; state: string; part: string };
const CHANGES = new Set(['hover', 'active', 'visited', 'target', 'focus', 'focus-visible', 'focus-within', 'checked', 'indeterminate', 'valid', 'invalid', 'user-valid', 'user-invalid', 'in-range', 'out-of-range', 'placeholder-shown', 'autofill', '-webkit-autofill']);
const OLD_PARTS = new Set(['before', 'after', 'first-line', 'first-letter']);
const JOINT = /\s*([>+~])\s*|\s+/y;
const PSEUDO = /(::?)([\w-]+)/y;
const at = (pattern: RegExp, text: string, i: number) => {
  pattern.lastIndex = i;
  return pattern.exec(text);
};

/** `:is(:hover, :focus)` and the like say only what somebody does with the element. */
const ONLY_STATES = /^(:[\w-]+)+$/;
const isState = (inside: string) => split(inside).every((s) => ONLY_STATES.test(s) && s.slice(1).split(':').every((name) => CHANGES.has(name.toLowerCase())));
/** What is in the element is asked for by kinds and attributes only. Classes and ids are other ones elsewhere. */
const byKind = (inside: string) => !/[.#]|\[\s*(class|id)\b/i.test(inside.replace(/"[^"]*"|'[^']*'/g, ''));

/** `sure`: whether they say all that the selector does. Something else may mix states with names, for example. */
export function pieces(selector: string): { list: Piece[]; sure: boolean } {
  const text = plain(selector);
  const list: Piece[] = [{ joint: '', base: '', state: '', part: '' }];
  let sure = true;
  let i = 0;
  while (i < text.length) {
    const now = list.at(-1)!;
    const joint = at(JOINT, text, i);
    if (joint) {
      list.push({ joint: joint[1] ?? ' ', base: '', state: '', part: '' });
      i += joint[0].length;
      continue;
    }
    const pseudo = at(PSEUDO, text, i);
    const name = pseudo?.[2].toLowerCase() ?? '';
    let end = pseudo ? i + pseudo[0].length : skip(text, i);
    let state = CHANGES.has(name);
    if (pseudo && text[end] === '(') {
      const from = end + 1;
      end = skip(text, end);
      const inside = text.slice(from, end - 1);
      const changes = [...inside.matchAll(/::?([\w-]+)/g)].some(([all, name]) => all.startsWith('::') || CHANGES.has(name.toLowerCase()));
      state = changes && (name === 'has' ? byKind(inside) : isState(inside));
      if (changes && !state) {
        sure = false;
        i = end;
        continue;
      }
    }
    const own = text.slice(i, end);
    if (pseudo && (pseudo[1] === '::' || OLD_PARTS.has(name) || now.part)) now.part += own;
    else if (state) now.state += own;
    else now.base += own;
    i = end;
  }
  return { list, sure: sure && !list.slice(0, -1).some((p) => p.part) };
}
/** The selector of these elements, whatever somebody does with them. */
export const basis = (list: Piece[]) => list.map(({ joint, base }) => `${joint}${base || '*'}`).join('');
