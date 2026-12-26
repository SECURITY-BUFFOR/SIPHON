/** What attributes such as `width="40"` say about how an element looks. Every rule of a page counts more. */
const SIZED = new Set(['img', 'table', 'tr', 'td', 'th', 'col', 'colgroup', 'video', 'iframe', 'embed', 'object', 'input', 'hr', 'canvas']);
const COLOURED = new Set(['body', 'table', 'thead', 'tbody', 'tfoot', 'tr', 'td', 'th']);
const SIDES = ['top', 'right', 'bottom', 'left'];
const length = (text: string | null | undefined) => (/^\s*\d+(\.\d+)?%?\s*$/.test(text ?? '') ? `${text!.trim()}${text!.includes('%') ? '' : 'px'}` : null);
const colour = (text: string | null) => (text && /^[\da-f]{6}$/i.test(text) ? `#${text}` : text);

/** As properties of a style, for each thing one. */
export function hintsOf(e: Element): Record<string, string | null> {
  const say = (name: string) => e.getAttribute(name);
  // In drawings, attributes have the names of what they are about.
  if (e.namespaceURI === 'http://www.w3.org/2000/svg') return Object.fromEntries([...e.attributes].map(({ name, value }) => [name, /^(width|height|c?[xy]|r[xy]?|font-size)$/.test(name) ? (length(value) ?? value) : value]));
  const tag = e.localName;
  const cell = tag === 'td' || tag === 'th';
  const table = cell ? e.closest('table') : null;
  const sides = (name: (side: string) => string, value: string | null) => Object.fromEntries(value ? SIDES.map((side) => [name(side), value]) : []);
  const line = tag === 'img' || tag === 'table' ? say('border') : Number(table?.getAttribute('border')) > 0 ? '1' : null;
  const align = say('align')?.toLowerCase() ?? '';
  return {
    ...(SIZED.has(tag) ? { width: length(say('width')), height: length(say('height')) } : {}),
    ...(COLOURED.has(tag) ? { 'background-color': colour(say('bgcolor')), 'vertical-align': say('valign') } : {}),
    ...sides((side) => `padding-${side}`, length(table?.getAttribute('cellpadding'))),
    ...(Number(line) > 0 ? { ...sides((side) => `border-${side}-width`, length(line)), ...sides((side) => `border-${side}-style`, tag === 'img' ? 'solid' : cell ? 'inset' : 'outset') } : {}),
    ...(tag === 'img' && /^(left|right)$/.test(align) ? { float: align } : {}),
    ...(tag === 'table' && align === 'center' ? { 'margin-left': 'auto', 'margin-right': 'auto' } : {}),
    ...(/^(p|div|h[1-6]|td|th|tr)$/.test(tag) && /^(left|right|center|justify)$/.test(align) ? { 'text-align': align } : {}),
    ...(tag === 'font' ? { color: colour(say('color')), 'font-family': say('face') } : {}),
  };
}
