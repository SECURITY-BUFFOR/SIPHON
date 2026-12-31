/** Where something stands on a page of a file: in the text, with text beside it, or anywhere. */
import type { Stands } from '@/components/PageFrame.vue';
import { chain, type Act } from './several';
import { inline, type Without } from './styles';
import type { Found, Source } from './source';
import { millimetres, rounded } from '../util/units';

export type Place = 'text' | 'middle' | 'end' | 'left' | 'right' | 'free';
type Known = Pick<Found, 'tag' | 'attributes' | 'path'>;

const said = (e: Known) => new Map(inline(e.attributes.style ?? '').map((d) => [d.name, d.value.trim()]));
/** What a link needs to be a button. */
export const isButton = (e: Pick<Found, 'tag' | 'attributes'>) => e.tag === 'a' && inline(e.attributes.style ?? '').some((d) => /^(background|padding|border)/.test(d.name));
/** Whether it holds columns that stand side by side. */
export const isRow = (style: string) => inline(style).some((d) => d.name === 'display' && d.value.trim() === 'flex');

export function placeOf(e: Known): Place {
  const all = said(e);
  if (all.get('position') === 'absolute') return 'free';
  const side = all.get('float');
  if (side === 'left' || side === 'right') return side;
  const [, across = '', , fourth = across] = all.get('margin')?.split(/\s+/) ?? [];
  const [left, right] = [all.get('margin-left') ?? fourth, all.get('margin-right') ?? across];
  return left !== 'auto' ? 'text' : right === 'auto' ? 'middle' : 'end';
}

/** The style of what an element stands in. */
export const styleAround = (source: Source, e: Pick<Found, 'path'>) => source.find(e.path.at(-2)?.at ?? -1)?.attributes.style ?? '';

/** Lines of text are as wide as the page, so they stand in it or anywhere. */
const TEXTS = ['p', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'ul', 'ol', 'pre', 'blockquote'];
/** Where it can stand. `around`: the style of what it stands in. */
export function placesFor(e: Known, around: string): Place[] {
  if (e.path.some((p) => ['ul', 'ol'].includes(p.tag) && p !== e.path.at(-1))) return [];
  if (TEXTS.includes(e.tag)) return ['text', 'free'];
  // A column has its place beside the others.
  if (e.tag === 'div' && isRow(around)) return [];
  if (['img', 'div', 'table'].includes(e.tag) || isButton(e)) return ['text', 'middle', 'end', 'left', 'right', 'free'];
  return [];
}

const AWAY = { position: null, left: null, top: null, float: null, margin: null, 'margin-left': null, 'margin-right': null };
const mm = (n: number) => `${rounded(n)}mm`;
/** Gives it another place. `now`: where it is on its page. */
export function toPlace(e: Known, to: Place, now: Stands, without?: Without): Act {
  const before = placeOf(e);
  const { width, margin, height } = now.page;
  const room = width - 2 * margin;
  const isWide = e.tag !== 'img' && !isButton(e);
  const has = said(e).has('width');
  const gone: Record<string, string | null> = { ...AWAY, ...(before === 'left' || before === 'right' ? { 'margin-bottom': null } : {}) };
  const styles: Record<string, string | null> = {};
  if (to === 'free') {
    Object.assign(gone, { 'margin-top': null, 'margin-bottom': null });
    // On a page that goes on, only its first sheet has such places.
    Object.assign(styles, { position: 'absolute', left: mm(now.left), top: mm(Math.max(0, Math.min(now.top, height - now.height))) });
    if (!isButton(e)) styles.width = mm(now.width);
  } else {
    if (TEXTS.includes(e.tag)) gone.width = null;
    if (to === 'left' || to === 'right') Object.assign(styles, { float: to, [to === 'left' ? 'margin-right' : 'margin-left']: '5mm', 'margin-bottom': '3mm' });
    if (to === 'middle' || to === 'end') styles['margin-left'] = 'auto';
    if (to === 'middle') styles['margin-right'] = 'auto';
    // As wide as the page, it would be nowhere but in the text.
    if (to !== 'text' && isWide && (!has || now.width > room * 0.9)) styles.width = mm(room * (to === 'left' || to === 'right' ? 0.4 : 0.6));
  }
  return (source, at) => chain(source, at, [(s, x) => s.setStyles(x, gone, without), (s, x) => s.setStyles(x, styles, without)]);
}

/** Where something free stands, as it is written; otherwise where it is seen. */
export function freeAt(style: string, now?: Stands | null): { left: number; top: number } {
  const all = new Map(inline(style).map((d) => [d.name, millimetres(d.value)]));
  return { left: all.get('left') ?? now?.left ?? 0, top: all.get('top') ?? now?.top ?? 0 };
}
/** Moves it by so many millimetres. */
export const nudge = (x: number, y: number): Act => (source, at) => {
  const { left, top } = freeAt(source.find(at)?.attributes.style ?? '');
  return source.setStyles(at, { left: mm(Math.max(0, left + x)), top: mm(Math.max(0, top + y)) });
};
