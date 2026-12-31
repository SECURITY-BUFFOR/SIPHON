// The parts of files that come with an email: tables, places and links. Without a browser.
import { expect, test } from '@playwright/test';
import { PAPER } from '../app/src/editor/html';
import { asButton, leadTo } from '../app/src/editor/link';
import { freeAt, nudge, placeOf, placesFor, styleAround, toPlace, type Place } from '../app/src/editor/place';
import { apply, Source, type Change } from '../app/src/editor/source';
import { addColumn, addRow, hasHead, removeColumn, removeRow, setHead, tableAt, widthOf } from '../app/src/editor/table';
import { fresh, paperOf, turned } from '../app/src/util/attachments';
import { inUnit, millimetres, withUnit } from '../app/src/util/units';

const source = (html: string) => new Source(html, PAPER);
const after = (html: string, change: Change | null) => change && apply(html, change.edits);

test('rows and columns of a table, also with cells over several columns', () => {
  const html = '<table><tr><th>A</th><th style="width: 20mm; color: red">B</th></tr><tr><td>1</td><td>2</td></tr><tr><td colspan="2">Sum</td></tr></table>';
  const at = (text: string) => html.lastIndexOf('<t', html.indexOf(`>${text}<`));
  const table = (text: string) => tableAt(source(html), at(text))!;
  expect(table('2')).toMatchObject({ at: 0, row: 1, cell: 1 });
  expect(tableAt(source('<p>x</p>'), 0)).toBeNull();

  // The row of names is not repeated, and what is selected stays a cell.
  const row = addRow(source(html), table('A'))!;
  expect(after(html, row)).toBe(html.replace('</tr><tr><td>1', '</tr><tr><td>Text</td><td>Text</td></tr><tr><td>1'));
  expect(after(html, row)!.slice(row.at!)).toMatch(/^<td>Text/);
  expect(after(html, addRow(source(html), table('Sum')))).toContain('<tr><td colspan="2">Sum</td></tr><tr><td colspan="2">Text</td></tr>');
  // A cell over the place of the new column becomes wider. The width of a column is only its own.
  expect(after(html, addColumn(source(html), table('1')))).toBe(
    '<table><tr><th>A</th><th>Text</th><th style="width: 20mm; color: red">B</th></tr><tr><td>1</td><td>Text</td><td>2</td></tr><tr><td colspan="3">Sum</td></tr></table>',
  );
  expect(after(html, addColumn(source(html), table('B')))).toContain('B</th><th style="color: red">Text</th></tr>');

  expect(after(html, removeColumn(source(html), table('2')))).toBe('<table><tr><th>A</th></tr><tr><td>1</td></tr><tr><td>Sum</td></tr></table>');
  expect(after(html, removeRow(source(html), table('2')))).toBe(html.replace('<tr><td>1</td><td>2</td></tr>', ''));
  // The last one goes with its table.
  const small = '<p>x</p><table><tr><td>1</td></tr></table>';
  for (const remove of [removeRow, removeColumn]) expect(after(small, remove(source(small), tableAt(source(small), small.indexOf('<td'))!))).toBe('<p>x</p>');

  expect(hasHead(table('1'))).toBe(true);
  const bare = after(html, setHead(source(html), table('1'), false))!;
  expect(bare).toContain('<tr><td>A</td><td style="width: 20mm; color: red">B</td></tr>');
  expect(after(bare, setHead(source(bare), tableAt(source(bare), 0)!, true))).toBe(html);
  // The width of a column stands in the cell that says it already.
  expect(widthOf(source(html), at('2'))).toBe(at('B'));
  expect(widthOf(source(html), at('1'))).toBe(at('A'));
  // Whoever pulls at the edge of a cell over several columns pulls at the last of them.
  expect(widthOf(source(html), at('Sum'))).toBe(at('B'));
  const all = '<table><tr><td colspan="2">Sum</td><td>x</td></tr></table>';
  expect(widthOf(source(all), all.indexOf('<td'))).toBe(all.indexOf('<td'));
});

test('a new row has a heading where the one before it has one', () => {
  const added = (html: string, text: string) => after(html, addRow(source(html), tableAt(source(html), html.lastIndexOf('<t', html.indexOf(`>${text}<`)))!));
  const sums = '<table><tr><th>Total</th><td>5</td></tr></table>';
  expect(added(sums, '5')).toBe('<table><tr><th>Total</th><td>5</td></tr><tr><th>Text</th><td>Text</td></tr></table>');
  // A row of names is there once, also when nothing is below it yet.
  const names = '<tr><th>A</th><th>B</th></tr>';
  const row = '<tr><td>Text</td><td>Text</td></tr>';
  expect(added(`<table>${names}</table>`, 'A')).toBe(`<table>${names}${row}</table>`);
  // What is below the names is no part of them.
  const first = '<tr><td>1</td><td>2</td></tr>';
  expect(added(`<table><thead>${names}</thead><tbody>${first}</tbody></table>`, 'A')).toBe(`<table><thead>${names}</thead><tbody>${row}${first}</tbody></table>`);
  expect(added(`<table>\n  <thead>${names}</thead>\n  <tbody>\n    ${first}\n  </tbody>\n</table>`, 'A')).toBe(`<table>\n  <thead>${names}</thead>\n  <tbody>\n    ${row}\n    ${first}\n  </tbody>\n</table>`);
  expect(added(`<table><thead>${names}</thead></table>`, 'A')).toBe(`<table><thead>${names}</thead><tbody>${row}</tbody></table>`);
});

test('slides lie on their side, whatever the paper did before', () => {
  const like = (kind: 'docx' | 'pptx', sideways: boolean) => ({ ...fresh(), kind, paper: { ...paperOf(kind), sideways } });
  // `sideways` is about the usual way of a size, and that of slides is the other one.
  expect(turned(like('docx', true), 'pptx').paper).toMatchObject({ size: 'wide', sideways: false });
  expect(turned(like('docx', false), 'pptx').paper).toMatchObject({ size: 'wide', sideways: false });
  expect(turned(like('pptx', true), 'docx').paper).toMatchObject({ size: 'a4', sideways: false });
  // Between two kinds with the same paper nothing changes.
  expect(turned(like('docx', true), 'pdf').paper).toMatchObject({ size: 'a4', sideways: true });
});

test('something goes from the text to any place on the page, and back', () => {
  const now = { at: 0, left: 20, top: 50, width: 40, height: 40, page: { width: 210, height: 297, margin: 20 } };
  const to = (html: string, place: Place, more = {}) => after(html, toPlace(source(html).find(0)!, place, { ...now, ...more })(source(html), 0))!;
  const code = '<img src="{{ qrcode }}" style="width: 40mm">';
  const free = to(code, 'free');
  expect(free).toBe('<img src="{{ qrcode }}" style="width: 40mm; position: absolute; left: 20mm; top: 50mm">');
  for (const place of ['middle', 'end', 'left', 'right', 'free'] as const) {
    const there = to(code, place);
    expect(placeOf(source(there).find(0)!), there).toBe(place);
    // Nothing is left of any place.
    expect(to(there, 'text'), place).toBe(code);
    expect(placeOf(source(to(free, place)).find(0)!), place).toBe(place);
  }
  // From the end of a long text it comes to the first sheet.
  expect(to(code, 'free', { top: 900 })).toContain('top: 257mm');
  // A box as wide as the page would not leave any room for a text.
  expect(to('<div style="padding: 4mm">x</div>', 'right', { width: 170 })).toContain('float: right; margin-left: 5mm; margin-bottom: 3mm; width: 68mm');

  const found = (html: string, tag: string) => {
    const s = source(html);
    const e = s.find(html.indexOf(`<${tag}`))!;
    return placesFor(e, styleAround(s, e));
  };
  expect(found('<p>x</p>', 'p')).toEqual(['text', 'free']);
  expect(found('<ul><li><img src="a.png"></li></ul>', 'img')).toEqual([]);
  expect(found('<section style="display: flex"><div>x</div></section>', 'div')).toEqual([]);
  expect(found('<p><a href="#">x</a></p>', 'a')).toEqual([]);
  expect(found('<p><a href="#" style="padding: 2mm">x</a></p>', 'a')).toHaveLength(6);

  expect(freeAt('left: 1in; top: 20pt')).toEqual({ left: 25.4, top: expect.closeTo(7.06, 1) });
  expect(after(free, nudge(-1, 5)(source(free), 0))).toContain('left: 19mm; top: 55mm');
  expect(after(free, nudge(-50, 0)(source(free), 0))).toContain('left: 0mm; top: 50mm');
});

test('links as buttons and around pictures', () => {
  const link = '<a href="{{ link }}">Open</a>';
  const button = after(link, asButton(true)(source(link), 0))!;
  expect(button).toContain('padding: 8pt 18pt');
  expect(after(button, asButton(false)(source(button), 0))).toBe(link);

  const picture = '<p>x</p><img src="a.png">';
  const at = picture.indexOf('<img');
  const change = leadTo('{{ link }}')(source(picture), at)!;
  const led = after(picture, change)!;
  expect(led).toBe('<p>x</p><a href="{{ link }}"><img src="a.png"></a>');
  expect(led.slice(change.at!)).toMatch(/^<img/);
  const other = leadTo('https://example.com/?a="b"')(source(led), change.at!)!;
  expect(after(led, other)).toContain('<a href="https://example.com/?a=&quot;b&quot;"><img');
  expect(after(led, other)!.slice(other.at!)).toMatch(/^<img/);
  expect(after(led, leadTo(null)(source(led), change.at!))).toBe(picture);
});

test('sizes in points and millimetres', () => {
  expect(millimetres('1cm')).toBe(10);
  expect(millimetres('0')).toBe(0);
  for (const other of ['auto', '50%', '12', '2em']) expect(millimetres(other), other).toBeNull();
  expect(inUnit(96, 'pt')).toBe(72);
  expect(inUnit(96, 'mm')).toBe(25.4);
  expect(withUnit('16px 0px auto', 'pt')).toBe('12pt 0pt auto');
  expect(withUnit('50% 1em', 'mm')).toBe('50% 1em');
});
