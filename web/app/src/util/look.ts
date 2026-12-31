/** What the frame tells about how an element looks, for the fields of the tab "Style". */
const SIDES = ['top', 'right', 'bottom', 'left'];
const CORNERS = ['top-left', 'top-right', 'bottom-right', 'bottom-left'];
export const LOOKS = [
  'color', 'font-family', 'font-size', 'font-weight', 'line-height', 'letter-spacing', 'text-align',
  'background-color', 'background-image', 'padding', 'margin', ...SIDES.flatMap((s) => [`padding-${s}`, `margin-${s}`, `border-${s}-width`, `border-${s}-style`, `border-${s}-color`]),
  'width', 'height', 'max-width', 'border-width', 'border-style', 'border-color', 'border-radius', ...CORNERS.map((c) => `border-${c}-radius`), 'box-shadow',
  'display', 'gap', 'align-items', 'justify-content', 'order', 'grid-template-columns',
];

export type Choice = { value: string; title: string };
export const FONTS: Choice[] = [
  { value: 'system-ui, sans-serif', title: 'Font of the device' },
  { value: 'Arial, Helvetica, sans-serif', title: 'Arial' },
  { value: 'Verdana, Geneva, sans-serif', title: 'Verdana' },
  { value: 'Tahoma, Geneva, sans-serif', title: 'Tahoma' },
  { value: '"Trebuchet MS", Helvetica, sans-serif', title: 'Trebuchet MS' },
  { value: '"Segoe UI", Tahoma, sans-serif', title: 'Segoe UI' },
  { value: 'Georgia, serif', title: 'Georgia' },
  { value: '"Times New Roman", Times, serif', title: 'Times New Roman' },
  { value: '"Courier New", Courier, monospace', title: 'Courier New' },
];
/** Every program that opens files from Word and the others knows these. */
export const PAPER_FONTS: Choice[] = [
  { value: 'Calibri, sans-serif', title: 'Calibri' },
  { value: 'Arial, sans-serif', title: 'Arial' },
  { value: '"Times New Roman", serif', title: 'Times New Roman' },
  { value: '"Courier New", monospace', title: 'Courier New' },
];
/** A list of fonts by its first one. */
export const fontName = (fonts: string) => FONTS.find((f) => f.value === fonts)?.title ?? (fonts.split(',')[0].trim().replace(/^["']|["']$/g, '') || fonts);
/** These and those that the page uses. */
export function fontChoices(used: string[], all = FONTS): Choice[] {
  const more = [...new Set(used)].filter((f) => !all.some((x) => x.value === f));
  return [...more.map((value) => ({ value, title: fontName(value) })), ...all];
}

export const COMPANY = '{{company.colour}}';
/** They mean something else on each device or place. */
const NO_COLOUR = /^(currentcolor|canvas|canvastext|linktext|visitedtext|activetext|buttonface|buttontext|buttonborder|field|fieldtext|highlight|highlighttext|selecteditem|selecteditemtext|mark|marktext|graytext|accentcolor|accentcolortext|inherit|initial|unset|revert)$/i;
const seen = new Map<string, string | null>();
let canvas: CanvasRenderingContext2D | null = null;
/** Which colour a word is: `#rrggbb`, `#rrggbbaa` when it is see-through, or the company's. */
export function colourOf(word: string): string | null {
  const text = word.trim().toLowerCase();
  if (/^\{\{\s*company\.colour\s*\}\}$/.test(text)) return COMPANY;
  const old = seen.get(text);
  if (old !== undefined) return old;
  if (seen.size > 5000) seen.clear();
  const found = read(text);
  seen.set(text, found);
  return found;
}
function read(word: string): string | null {
  if (NO_COLOUR.test(word) || word.includes('{{') || !CSS.supports('color', word)) return null;
  canvas ??= document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  if (!canvas) return null;
  canvas.fillStyle = '#000';
  canvas.fillStyle = word;
  const now = canvas.fillStyle;
  // What only the finished page knows, such as `var(--main)`, is left out: then the one before is still there.
  canvas.fillStyle = '#fff';
  canvas.fillStyle = word;
  if (canvas.fillStyle !== now) return null;
  if (/^#[0-9a-f]{6}$/i.test(now)) return now;
  canvas.clearRect(0, 0, 1, 1);
  canvas.fillRect(0, 0, 1, 1);
  const [r, g, b, a] = canvas.getImageData(0, 0, 1, 1).data;
  const [, exact] = /^rgba\(\d+, \d+, \d+, ([\d.]+)\)$/.exec(now) ?? [];
  const seen = exact === undefined ? a : Math.round(Number(exact) * 255);
  if (!seen) return null;
  const parts = /^rgba\((\d+), (\d+), (\d+)/.exec(now)?.slice(1).map(Number) ?? [r, g, b];
  return `#${[...parts, ...(seen === 255 ? [] : [seen])].map((n) => n.toString(16).padStart(2, '0')).join('')}`;
}
/** A solid colour in the place of this one, which stays as see-through as it was. */
export function throughLike(colour: string, before: string): string {
  const old = colourOf(before);
  if (!old || old.length !== 9 || !/^#[\da-f]{6}$/i.test(colour)) return colour;
  const [r, g, b, a] = [1, 3, 5, 7].map((i) => parseInt((i < 7 ? colour : old).slice(i, i + 2), 16));
  return `rgba(${r}, ${g}, ${b}, ${Math.round((a / 255) * 100) / 100})`;
}
/** For a field that takes only `#rrggbb`. */
export function solidColour(word: string, company: string): string | null {
  const colour = colourOf(word);
  return colour === COMPANY ? company : (colour?.slice(0, 7) ?? null);
}
