/** Sizes as people know them from paper: millimetres, and points for letters and lines. */
export type Unit = 'px' | 'pt' | 'mm';
/** So many pixels each. */
const PIXELS: Record<string, number> = { px: 1, pt: 96 / 72, mm: 96 / 25.4, cm: 96 / 2.54, in: 96, pc: 16 };

export const rounded = (n: number) => Math.round(n * 10) / 10;
/** Pixels in another unit. */
export const inUnit = (pixels: number, unit: Unit) => rounded(pixels / PIXELS[unit]);
/** The same for everything in a value that a browser computed: `16px` is `12pt`. */
export const withUnit = (value: string, unit: Unit) => value.replace(/-?\d*\.?\d+px/g, (size) => `${inUnit(parseFloat(size), unit)}${unit}`);
/** How many millimetres a size is; `null` when that depends on something else. */
export function millimetres(size: string): number | null {
  const [, number, unit] = /^(-?\d*\.?\d+)([a-z]*)$/i.exec(size.trim()) ?? [];
  if (number === undefined) return null;
  const pixels = PIXELS[unit.toLowerCase()] ?? (Number(number) === 0 ? 1 : undefined);
  return pixels === undefined ? null : inUnit(Number(number) * pixels, 'mm');
}
