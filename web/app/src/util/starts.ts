/** What a new file can begin with. Everything in it is there to be changed. */
export type Start = { value: string; title: string; /** What it looks like, 30 wide and 40 high. */ fill: string; line?: string; html: string };

const COLOUR = '{{company.colour}}';
const GREY = 'color: #667085';
const RIGHT = 'text-align: right';
const LOGO = '<img src="{{ company.logo }}" alt="" style="width: 40mm">';
const button = (text: string, more = '') => `<p${more}><a href="{{ link }}" style="padding: 8pt 18pt; background-color: ${COLOUR}; font-weight: bold; text-decoration: none">${text}</a></p>`;
const page = (...lines: string[]) => `<section>\n${lines.join('\n')}\n</section>\n`;
const bars = (...all: [x: number, y: number, width: number, height: number][]) => all.map(([x, y, w, h]) => `M${x} ${y}h${w}v${h}h${-w}z`).join('');
/** A small QR code. */
const code = (x: number, y: number, size: number) => bars([x, y, size * 0.4, size * 0.4], [x + size * 0.6, y, size * 0.4, size * 0.4], [x, y + size * 0.6, size * 0.4, size * 0.4], [x + size * 0.6, y + size * 0.6, size * 0.2, size * 0.2], [x + size * 0.8, y + size * 0.8, size * 0.2, size * 0.2]);

const head = (lines: string) => [
  `<div style="display: flex; gap: 8mm; align-items: center; padding: 0 0 4mm; border-bottom: 2pt solid ${COLOUR}">`,
  `<div>${LOGO}</div>`,
  `<div><p style="${RIGHT}; font-size: 9pt; ${GREY}">${lines}</p></div>`,
  '</div>',
];

export const STARTS: Start[] = [
  {
    value: 'blank', title: 'Almost empty', fill: bars([4, 5, 14, 3], [4, 12, 22, 1.5], [4, 17, 9, 4]),
    html: page('<h1>New heading</h1>', '<p>Hello {{ first_name }},</p>', '<p>New text</p>', button('Open the page')),
  },
  {
    value: 'letter', title: 'Letter', fill: bars([4, 4, 7, 4], [19, 5, 7, 1.5], [4, 16, 9, 1.5], [4, 21, 22, 1.5], [4, 24, 22, 1.5], [4, 27, 16, 1.5], [4, 34, 8, 1.5]), line: 'M4 11.5h22',
    html: page(
      ...head('{{ company.name }}<br>Human Resources'),
      '<p style="margin-top: 10mm">{{ first_name }} {{ last_name }}<br>{{ email }}</p>',
      '<h2 style="margin-top: 8mm">Changes to our working hours</h2>',
      '<p>Dear {{ first_name }},</p>',
      '<p>from the first day of next month, new working hours apply to everybody at {{ company.name }}. Please read what changes for you, and confirm that you have done so.</p>',
      button('Read and confirm', ' style="margin-top: 6mm; margin-bottom: 6mm"'),
      '<p>If you have questions, we are glad to help.</p>',
      '<p style="margin-top: 10mm">Kind regards</p>',
      '<p><b>Human Resources</b><br>{{ company.name }}</p>',
    ),
  },
  {
    value: 'invoice', title: 'Invoice', fill: bars([4, 4, 11, 3], [19, 4, 7, 1.5], [19, 7, 7, 1.5], [4, 14, 22, 2.5], [18, 30, 8, 2], [4, 34, 9, 3]), line: 'M4.5 18.5h21v9h-21zM4.5 23h21M19 18.5v9',
    html: page(
      '<div style="display: flex; gap: 8mm">',
      '<div style="flex: 2"><h1>Invoice</h1><p>{{ company.name }}<br>{{ first_name }} {{ last_name }}</p></div>',
      `<div><p style="${RIGHT}"><b>No. 2217/3</b><br>Payable within 7 days</p></div>`,
      '</div>',
      '<table style="margin-top: 8mm">',
      `<tr><th>Description</th><th style="width: 35mm; ${RIGHT}">Quantity</th><th style="width: 35mm; ${RIGHT}">Amount</th></tr>`,
      `<tr><td>Service, monthly</td><td style="${RIGHT}">1</td><td style="${RIGHT}">480.00</td></tr>`,
      `<tr><td>Support, hours</td><td style="${RIGHT}">3</td><td style="${RIGHT}">270.00</td></tr>`,
      `<tr><td colspan="2" style="font-weight: bold">Total</td><td style="font-weight: bold; ${RIGHT}">750.00</td></tr>`,
      '</table>',
      '<p>Something is not right? Please tell us before the invoice is due.</p>',
      button('See the invoice online'),
    ),
  },
  {
    value: 'notice', title: 'Notice with a QR code', fill: `${bars([5, 5, 20, 3], [7, 11, 16, 1.5], [6, 33, 18, 1.5])}${code(9.5, 16, 11)}`,
    html: page(
      `<img src="{{ company.logo }}" alt="" style="width: 45mm; margin-left: auto; margin-right: auto">`,
      `<h1 style="text-align: center; margin-top: 10mm; font-size: 28pt; color: ${COLOUR}">New access to the building</h1>`,
      '<p style="text-align: center; font-size: 14pt">Scan the code with your phone and register your card.</p>',
      '<img src="{{ qrcode }}" alt="QR code" style="width: 70mm; margin-top: 10mm; margin-bottom: 10mm; margin-left: auto; margin-right: auto">',
      `<p style="text-align: center; ${GREY}">It takes two minutes. Cards that are not registered stop working at the end of the week.</p>`,
    ),
  },
  {
    value: 'voucher', title: 'Voucher', fill: `${bars([5, 11, 10, 3], [5, 17, 12, 1.5], [5, 21, 9, 1.5])}${code(19, 13, 7)}`, line: 'M2.5 7.5h25v20h-25z',
    html: page(
      `<div style="padding: 8mm; border: 3pt double ${COLOUR}">`,
      '<div style="display: flex; gap: 8mm; align-items: center">',
      `<div><h1 style="font-size: 26pt; color: ${COLOUR}">Lunch voucher</h1><p style="font-size: 13pt">For {{ first_name }} {{ last_name }}</p><p>One meal of your choice in the canteen. Scan the code to use it.</p></div>`,
      '<div style="width: 40mm"><img src="{{ qrcode }}" alt="QR code" style="width: 40mm"></div>',
      '</div>',
      '</div>',
      `<p style="text-align: center; font-size: 8pt; ${GREY}">{{ company.name }}. Valid until the end of the month, for one person.</p>`,
    ),
  },
];
