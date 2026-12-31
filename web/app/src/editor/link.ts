/** Links in a file: as a button, as words, or as a picture. */
import { inQuotes } from './html';
import type { Act } from './several';
import type { Found, Source } from './source';
import { COMPANY } from '../util/look';

const BUTTON = { padding: '8pt 18pt', 'background-color': COMPANY, 'font-weight': 'bold', 'text-decoration': 'none' };
const PARTS = ['top', 'right', 'bottom', 'left'];
const AWAY = [
  'padding', 'background', 'background-color', 'border', 'border-width', 'border-style', 'border-color', 'border-radius', 'font-weight', 'text-decoration', 'width', 'height', 'display', 'float', 'position', 'left', 'top', 'margin',
  ...PARTS.flatMap((s) => [`padding-${s}`, `border-${s}`, `margin-${s}`]),
];
/** Makes a button of a link, or a link of a button. */
export const asButton = (on: boolean): Act => (source, at) => source.setStyles(at, on ? BUTTON : Object.fromEntries(AWAY.map((name) => [name, null])));

/** The link around a picture. */
export function linkAround(source: Source, picture: Found): Found | null {
  const around = picture.path.at(-2);
  return around?.tag === 'a' ? source.find(around.at) : null;
}
/** Where a picture leads. `null`: nowhere. */
export const leadTo = (href: string | null): Act => (source, at) => {
  const picture = source.find(at);
  const link = picture && linkAround(source, picture);
  if (!picture) return null;
  if (link) {
    if (href === null) return source.unwrap(link.at);
    const done = source.setAttribute(link.at, 'href', href);
    return done && { ...done, at: at + done.edits.reduce((sum, e) => sum + e.insert.length - (e.to - e.from), 0) };
  }
  if (href === null) return { edits: [], at };
  const start = `<a href="${inQuotes(href)}">`;
  const end = at + source.lengthOf(at);
  return { edits: [{ from: at, to: at, insert: start }, { from: end, to: end, insert: '</a>' }], at: at + start.length };
};
