/** The fonts in which files are shown. Calibri comes with Office only, and Carlito has letters of the same width. */

export type FontFile = { family: string; weight: string; style: string; data: ArrayBuffer };
const CARLITO = [
  ['Regular', '400', 'normal'],
  ['Bold', '700', 'normal'],
  ['Italic', '400', 'italic'],
  ['BoldItalic', '700', 'italic'],
];

/** Whether this computer has a font. */
function has(font: string): boolean {
  const pen = document.createElement('canvas').getContext('2d');
  const wide = (fonts: string) => {
    pen!.font = `40px ${fonts}`;
    return pen!.measureText('How wide is it?').width;
  };
  return !!pen && wide(`${font}, monospace`) !== wide('monospace');
}
async function load([name, weight, style]: string[]): Promise<FontFile> {
  const answer = await fetch(`/frame/fonts/Carlito-${name}.ttf`);
  if (!answer.ok) throw new Error(`There is no font ${name}.`);
  return { family: 'Carlito', weight, style, data: await answer.arrayBuffer() };
}
let all: Promise<FontFile[]> | undefined;
/** What this computer needs to show files as they are. Without it they are still shown, in another font. */
export const fontsForPaper = () => (all ??= has('Calibri') || has('Carlito') ? Promise.resolve([]) : Promise.all(CARLITO.map(load)).catch(() => []));
