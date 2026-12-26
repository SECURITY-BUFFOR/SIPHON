/** The colours and fonts of a whole page: in its styles, its elements and its files. */
import { apply, type Edit } from './edits';
import type { Files } from './sheets';
import { colours, fonts } from './styles';
import { Source } from './source';

/** Which colour a word is, as `#rrggbb`, or as `#rrggbbaa` when it is see-through. */
export type Known = (word: string) => string | null;
export type Changed = { edits: Edit[]; files: Files; /** How many had to stay as they are. */ left: number };

/** Old attributes that name a colour. */
const COLOURED = new Set(['bgcolor', 'text', 'link', 'vlink', 'alink', 'fill', 'stroke', 'stop-color', 'color']);
const isOwn = (name: string, tag: string) => COLOURED.has(name) && !(tag === 'link' || name === 'text' && tag !== 'body');
/** In them, a colour may stand without its `#`. */
const bare = (value: string) => (/^[\da-f]{6}$/i.test(value.trim()) ? `#${value.trim()}` : value.trim());

type Text = (css: string, inline: boolean, inFile: boolean) => string;
/** Does something with every style, and with every old attribute. Both return what stands there then. */
function everywhere(html: string, files: Files, style: Text, attribute: (value: string, name: string, tag: string) => string | null): Omit<Changed, 'left'> {
  const source = new Source(html);
  const edits = source.setValues((value, name, tag) => {
    if (name !== 'style') return attribute(value, name, tag);
    const now = style(value, true, false);
    return now === value ? null : now;
  });
  for (const { from, text } of source.styles()) {
    const now = text === null ? null : style(text, false, false);
    if (now !== null && now !== text) edits.push({ from, to: from + text!.length, insert: now });
  }
  const changed = Object.entries(files).map(([path, text]) => [path, style(text, false, true)]).filter(([path, text]) => text !== files[path]);
  return { edits: edits.sort((a, b) => a.from - b.from), files: Object.fromEntries(changed) };
}
function counted(count: (add: (what: string) => void) => void): Map<string, number> {
  const all = new Map<string, number>();
  count((what) => all.set(what, (all.get(what) ?? 0) + 1));
  return new Map([...all].sort((a, b) => b[1] - a[1]));
}

/** Without how much one sees through it. */
const solid = (colour: string) => (colour.startsWith('#') ? colour.slice(0, 7) : colour);
/** The colours, the most used first. */
export function coloursOf(html: string, files: Files, known: Known): { colour: string; count: number }[] {
  const all = counted((add) => {
    const style: Text = (css, inline) => {
      for (const c of colours(css, known, inline)) add(solid(c.colour));
      return css;
    };
    everywhere(html, files, style, (value, name, tag) => {
      const colour = isOwn(name, tag) ? known(bare(value)) : null;
      if (colour) add(solid(colour));
      return null;
    });
  });
  return [...all].map(([colour, count]) => ({ colour, count }));
}
/** Puts another colour in its place. What was see-through stays so. */
export function recolour(html: string, files: Files, known: Known, from: string, to: string): Changed {
  let left = 0;
  const instead = (colour: string, inFile: boolean): string | null => {
    const through = colour.length === 9;
    if (to.startsWith('{{') && (inFile || through)) {
      left++;
      return null;
    }
    if (!through) return to;
    const [r, g, b, a] = [to.slice(1, 3), to.slice(3, 5), to.slice(5, 7), colour.slice(7)].map((n) => parseInt(n, 16));
    return `rgba(${r}, ${g}, ${b}, ${Math.round((a / 255) * 100) / 100})`;
  };
  const style: Text = (css, inline, inFile) => {
    const edits = colours(css, known, inline).filter((c) => solid(c.colour) === from).map((c) => ({ from: c.from, to: c.to, insert: instead(c.colour, inFile) }));
    return apply(css, edits.filter((e): e is Edit => e.insert !== null));
  };
  const done = everywhere(html, files, style, (value, name, tag) => {
    const colour = isOwn(name, tag) ? known(bare(value)) : null;
    return colour && solid(colour) === from ? instead(colour, false) : null;
  });
  return { ...done, left };
}

const tidy = (font: string) => font.trim().replace(/\s*,\s*/g, ', ').replace(/\s+/g, ' ');
/** The lists of fonts, the most used first. */
export function fontsOf(html: string, files: Files): { font: string; count: number }[] {
  const all = counted((add) => {
    const style: Text = (css, inline) => {
      for (const f of fonts(css, inline)) add(f.font);
      return css;
    };
    everywhere(html, files, style, (value, name, tag) => {
      if (name === 'face' && tag === 'font' && value.trim()) add(tidy(value));
      return null;
    });
  });
  return [...all].map(([font, count]) => ({ font, count }));
}
export function refont(html: string, files: Files, from: string, to: string): Changed {
  const style: Text = (css, inline) => apply(css, fonts(css, inline).filter((f) => f.font === from).map((f) => ({ from: f.from, to: f.to, insert: to })));
  return { ...everywhere(html, files, style, (value, name, tag) => (name === 'face' && tag === 'font' && tidy(value) === from ? to : null)), left: 0 };
}
