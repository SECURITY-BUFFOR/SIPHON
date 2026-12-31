/** New parts of a file that comes with an email. Their sizes are those of paper. */
import type { Fresh } from './fresh';

/** Ready-made ones. */
export type Printed = 'filehead' | 'filescan' | 'filenotice' | 'fileamounts' | 'filesigned' | 'filesmall';
export type OnPaper = Printed | 'sheet' | 'logo' | 'table' | 'filebutton';

const COLOUR = '{{company.colour}}';
const CODE = '<img src="{{ qrcode }}" alt="QR code" style="width: 35mm">';
const LOGO = '<img src="{{ company.logo }}" alt="" style="width: 40mm">';
const BUTTON = `<a href="{{ link }}" style="padding: 8pt 18pt; background-color: ${COLOUR}; font-weight: bold; text-decoration: none">Open the page</a>`;
const SMALL = 'font-size: 8pt; color: #667085';
const RIGHT = 'text-align: right';
/** Texts have some space below them, and these get it, too. */
const BELOW = 'margin-bottom: 4mm';
const row = (cells: string[], tag = 'td', styles: string[] = []) => `<tr>${cells.map((text, i) => `<${tag}${styles[i] ? ` style="${styles[i]}"` : ''}>${text}</${tag}>`).join('')}</tr>`;

/** `select`: what people want to change first. */
type Part = { lines: string[]; select?: string };
const PARTS: Record<OnPaper | 'qrcode' | 'image' | 'box' | 'columns', Part> = {
  sheet: { lines: ['<section>', '<p>New text</p>', '</section>'] },
  qrcode: { lines: [CODE] },
  image: { lines: ['<img alt="New picture" style="width: 60mm">'] },
  logo: { lines: [LOGO] },
  filebutton: { lines: [`<p>${BUTTON}</p>`], select: '<a' },
  box: { lines: [`<div style="padding: 4mm; border: 1pt solid #c9ced6; ${BELOW}"><p>New text</p></div>`] },
  columns: { lines: [`<div style="display: flex; gap: 8mm; ${BELOW}">`, '<div><p>Left</p></div>', '<div><p>Right</p></div>', '</div>'] },
  table: { lines: [`<table style="${BELOW}">`, row(['Name', 'Value'], 'th'), row(['Text', 'Text']), row(['Text', 'Text']), '</table>'] },
  filehead: {
    lines: [
      `<div style="display: flex; gap: 8mm; align-items: center; padding: 0 0 4mm; border-bottom: 2pt solid ${COLOUR}; ${BELOW}">`,
      `<div>${LOGO}</div>`, `<div><p style="${RIGHT}; ${SMALL}">{{ company.name }}<br>Department</p></div>`, '</div>',
    ],
  },
  filescan: {
    lines: [
      `<div style="display: flex; gap: 8mm; align-items: center; ${BELOW}">`,
      `<div style="width: 35mm">${CODE}</div>`, '<div><h3>Scan the code</h3><p>Point the camera of your phone at it.</p></div>', '</div>',
    ],
  },
  filenotice: { lines: [`<div style="padding: 3mm 5mm; border-left: 3pt solid ${COLOUR}; background-color: #f4f5f7; ${BELOW}"><h3>Important</h3><p>New text</p></div>`] },
  fileamounts: {
    lines: [
      `<table style="${BELOW}">`, row(['Description', 'Quantity', 'Amount'], 'th', ['', `width: 35mm; ${RIGHT}`, `width: 35mm; ${RIGHT}`]),
      row(['Text', '1', '100.00'], 'td', ['', RIGHT, RIGHT]), row(['Text', '2', '50.00'], 'td', ['', RIGHT, RIGHT]),
      `<tr><td colspan="2" style="font-weight: bold">Total</td><td style="font-weight: bold; ${RIGHT}">150.00</td></tr>`, '</table>',
    ],
  },
  filesigned: { lines: ['<div style="margin-top: 8mm">', '<p>Kind regards</p>', '<p><b>Name</b><br>Position<br>{{ company.name }}</p>', '</div>'] },
  filesmall: { lines: ['<div style="margin-top: 8mm; padding-top: 2mm; border-top: 0.75pt solid #c9ced6">', `<p style="${SMALL}">{{ company.name }}, for internal use only.</p>`, '</div>'] },
};

export const isPrinted = (what: string): what is keyof typeof PARTS => Object.hasOwn(PARTS, what);
/** `line`: what a new line begins with. */
export function printed(what: keyof typeof PARTS, line: string): Fresh {
  const { lines, select } = PARTS[what];
  const text = lines.join(line);
  return { text, select: select ? text.indexOf(select) : 0 };
}
