// Looks of elements, changed in the page and in its styles, as text. This runs without a browser.
import { expect, test } from '@playwright/test';
import { fontsOf, coloursOf, recolour, refont } from '../app/src/editor/palette';
import { restyle, sheetsOf, type Scope, type When } from '../app/src/editor/sheets';
import { apply, Source } from '../app/src/editor/source';

const ONE: Scope = { selector: null, media: null };
const all = (selector: string, media: string | null = null): Scope => ({ selector, media });
const ALWAYS: When = { state: 'normal', phone: false };
const HOVER: When = { state: 'hover', phone: false };
const PHONE: When = { state: 'normal', phone: true };
type Files = Record<string, string>;
type Styles = Record<string, string | null>;
/** `padding: 10px` without one side. */
const without = (name: string, value: string, gone: string[]) => (name === 'padding' ? Object.fromEntries(['top', 'right', 'bottom', 'left'].map((s) => [`padding-${s}`, value]).filter(([x]) => !gone.includes(x))) : null);
/** What stands in the page and its files afterwards. `on`: the elements, by how they begin. */
function changed(html: string, on: string | string[], scope: Scope, when: When, styles: Styles, files: Files = {}) {
  const places = [on].flat().map((text) => html.indexOf(text));
  expect(places.every((at) => at >= 0)).toBe(true);
  const done = restyle(html, files, places, scope, [{ when, styles }], without);
  if (!done) return null;
  const now = apply(html, done.edits);
  // The same elements stay selected.
  for (const [i, at] of done.all.entries()) expect(new Source(now).find(at)?.tag, now).toBe(new Source(html).find(places[i])!.tag);
  return { html: now, files: done.files };
}
const page = (style: string, body: string) => `<!DOCTYPE html>\n<html><head><title>x</title>${style}</head>\n<body>${body}</body></html>\n`;

test('styles are read in the order in which they count', () => {
  const html = page('<link rel=stylesheet href="css/a.css"><style media="print">p{a:b}</style><link rel="alternate stylesheet" href=no.css><link rel=stylesheet href="https://x.example/b.css"><style>@import "c.css"; i{a:b}</style><noscript><style>u{a:b}</style></noscript>', '<svg><style>b{a:b}</style></svg><p>x</p>');
  const files = { 'css/a.css': '@import url(../d.css); a{a:b}', 'd.css': '@import "css/a.css"; d{a:b}', 'c.css': 'c{a:b}' };
  const { sheets, wanted } = sheetsOf(new Source(html), files);
  expect(sheets.map((s) => [s.path, s.media, s.rules.map((r) => r.selector)])).toEqual([
    ['d.css', null, ['d']], ['css/a.css', null, ['a']], [null, 'print', ['p']], ['c.css', null, ['c']], [null, null, ['i']],
  ]);
  expect(html.slice(sheets[4].from).startsWith('@import "c.css"')).toBe(true);
  expect(wanted).toEqual([]);
  expect(sheetsOf(new Source(html), {}).wanted).toEqual(['css/a.css', 'c.css']);
});

test('only one element is changed in the element', () => {
  const html = page('<style>p { color: red }</style>', '<p>a</p><p class="x">b</p>');
  expect(changed(html, '<p>a', ONE, ALWAYS, { color: 'blue' })!.html).toBe(html.replace('<p>a', '<p style="color: blue">a'));
  expect(changed(html, ['<p>a', '<p class'], ONE, ALWAYS, { color: 'blue' })!.html).toBe(html.replace('<p>a', '<p style="color: blue">a').replace('class="x"', 'class="x" style="color: blue"'));
});

test('all of a kind are changed where the page says how they look', () => {
  const html = page('<style>\np { color: red }\n.x { color: green }\n</style>', '<p>a</p><p class="x">b</p>');
  const p = changed(html, '<p>a', all('p'), ALWAYS, { color: 'blue', width: '1px' })!;
  expect(p.html).toBe(html.replace('p { color: red }', 'p { color: blue; width: 1px }'));
  expect(changed(html, '<p>a', all('p'), ALWAYS, { color: null })!.html).toBe(html.replace('p { color: red }\n', ''));
  // Where nothing is said yet, a rule is added behind all others.
  expect(changed(html, '<p>a', all('p'), HOVER, { color: 'blue' })!.html).toBe(html.replace('green }\n', 'green }\np:hover { color: blue; }\n'));
  expect(changed(html, '<p>a', all('.x'), PHONE, { color: 'blue' })!.html).toBe(html.replace('green }\n', 'green }\n@media (max-width: 600px) {\n  .x { color: blue; }\n}\n'));
  // Nothing to take away.
  expect(changed(html, '<p>a', all('p'), HOVER, { color: null })!.html).toBe(html);
});

test('rules for phones that are there already are used', () => {
  const html = page('<style>p { color: red }\n@media screen and (max-width: 767px) { p { color: green } }\n@media (min-width: 768px) { p { color: pink } }</style>', '<p>a</p>');
  expect(changed(html, '<p>', all('p'), PHONE, { color: 'blue' })!.html).toBe(html.replace('green', 'blue'));
  expect(changed(html, '<p>', all('p'), ALWAYS, { color: 'blue' })!.html).toBe(html.replace('red', 'blue'));
  expect(changed(html, '<p>', all('p', '(min-width: 768px)'), ALWAYS, { color: 'blue' })!.html).toBe(html.replace('pink', 'blue'));
});

test('phones are not tablets, and rules nobody can be sure of stay as they are', () => {
  const own = '\n@media (max-width: 600px) {\n  .c { padding: 4px; }\n}';
  const p = '<p class="c">a</p>';
  const add = (css: string, when = PHONE) => changed(page(`<style>${css}</style>`, p), '<p', all('.c'), when, { padding: '4px' })!.html;
  for (const media of ['(max-width: 1199px)', '(max-width: 991px)', 'print']) {
    const css = `@media ${media} { .c { padding: 10px } }`;
    expect(add(css), media).toBe(page(`<style>${css}${own}</style>`, p));
  }
  for (const around of ['@supports not (display: grid)', '@container (width > 1px)', '@scope (.zz)', '@starting-style']) {
    const css = `.c { color: red } ${around} { .c { float: left } }`;
    const now = add(css, ALWAYS);
    expect(now, around).toContain(`${around} { .c { float: left } }`);
    expect(now, around).toMatch(/\.c \{ color: red; padding: 4px \}/);
  }
});

test('sheets that are brought in under a condition are not taken for others', () => {
  const html = page('<style>@import "print.css" print;@import"more.css";</style>', '<p>a</p>');
  const files = { 'print.css': 'p { color: black }', 'more.css': 'p { color: red }' };
  expect(changed(html, '<p', all('p'), ALWAYS, { color: 'blue' }, files)).toEqual({ html, files: { 'more.css': 'p { color: blue }' } });
});

test('taking something away reaches it, and says when it cannot', () => {
  const html = page('<style>.c { padding: 10px } .d { border: 1px solid red }</style>', '<p class="c d" style="padding: 5px">a</p>');
  expect(changed(html, '<p', all('.c'), ALWAYS, { 'padding-left': null })!.html).toContain('.c { padding-top: 10px; padding-right: 10px; padding-bottom: 10px }');
  expect(changed(html, '<p', ONE, ALWAYS, { 'padding-left': null })!.html).toContain('style="padding-top: 5px; padding-right: 5px; padding-bottom: 5px"');
  expect(changed(html, '<p', all('.d'), ALWAYS, { 'border-style': null })).toBeNull();
  // What another rule about the same insists on would count more.
  const strong = page('<style>.c { padding-left: 1px !important; color: red } .c { padding: 2px }</style>', '<p class="c">a</p>');
  expect(changed(strong, '<p', all('.c'), ALWAYS, { padding: '3px' })!.html).toBe(strong.replace('padding-left: 1px !important; ', '').replace('2px', '3px'));
});

test('only styles that became empty go', () => {
  const html = page('<style>p { color: red }</style><style id="custom"></style>', '<p>a</p>');
  expect(changed(html, '<p', all('p'), ALWAYS, { color: null })!.html).toBe(html.replace('<style>p { color: red }</style>', ''));
});

test('a rule in a file is changed there', () => {
  const html = page('<link rel="stylesheet" href="css/a.css">', '<p>a</p>');
  const files = { 'css/a.css': 'p { color: red; }\n', 'b.css': 'p { color: red }' };
  const p = changed(html, '<p>', all('p'), ALWAYS, { color: 'blue' }, files)!;
  expect(p).toEqual({ html, files: { 'css/a.css': 'p { color: blue; }\n' } });
  // New rules stand in the page, behind the file: so they count.
  const hover = changed(html, '<p>', all('p'), HOVER, { color: 'blue' }, files)!;
  expect(hover).toEqual({ html: html.replace('a.css">', 'a.css">\n<style>\np:hover { color: blue; }\n</style>\n'), files: {} });
  // The own styles stand in front of a file: then they would not count.
  const early = page('<style>i { a: b }</style><link rel="stylesheet" href="css/a.css">', '<p>a</p>');
  expect(changed(early, '<p>', all('p'), HOVER, { color: 'blue' }, files)!.html).toBe(early.replace('a.css">', 'a.css">\n<style>\np:hover { color: blue; }\n</style>\n'));
  // What cannot be in a file as it is.
  expect(changed(html, '<p>', all('p'), ALWAYS, { color: '{{company.colour}}' }, files)).toBeNull();
});

test('the address of a picture begins where it is written', () => {
  const html = page('<link rel="stylesheet" href="css/a.css">', '<p>a</p>');
  const picture = { 'background-image': 'url(img/a%20b.png)' };
  expect(changed(html, '<p>', all('p'), ALWAYS, picture, { 'css/a.css': 'p { background: red }' })!.files['css/a.css']).toBe('p { background: red; background-image: url(../img/a%20b.png) }');
  expect(changed(html, '<p>', ONE, ALWAYS, picture)!.html).toBe(html.replace('<p>', '<p style="background-image: url(img/a%20b.png)">'));
});

test('several states are changed as one', () => {
  const html = page('', '<p>a</p><p>b</p>');
  const places = [html.indexOf('<p>a'), html.indexOf('<p>b')];
  const done = restyle(html, {}, places, ONE, [{ when: ALWAYS, styles: { color: 'red' } }, { when: HOVER, styles: { color: 'blue' } }, { when: PHONE, styles: { color: 'green' } }])!;
  expect(apply(html, done.edits)).toBe(page('\n<style>\n.look-1:hover { color: blue !important; }\n@media (max-width: 600px) {\n  .look-1 { color: green !important; }\n}\n</style>\n', '<p style="color: red" class="look-1">a</p><p style="color: red" class="look-1">b</p>'));
});

test('a page without styles gets some', () => {
  const rule = '<style>\nh1 { color: red; }\n</style>';
  const list: [string, string][] = [
    ['<h1>a</h1>', `${rule}\n<h1>a</h1>`],
    ['<!DOCTYPE html>\n<h1>a</h1>', `<!DOCTYPE html>\n${rule}\n<h1>a</h1>`],
    ['<html lang=en><body><h1>a</h1></body></html>', `<html lang=en>\n${rule}\n<body><h1>a</h1></body></html>`],
    ['<html><head>\n<title>x</title>\n</head><body><h1>a</h1></body></html>', `<html><head>\n<title>x</title>\n${rule}\n</head><body><h1>a</h1></body></html>`],
    ['<html><head><title>x</title><body><h1>a</h1></body></html>', `<html><head><title>x</title>\n${rule}\n<body><h1>a</h1></body></html>`],
  ];
  for (const [html, wanted] of list) {
    const now = changed(html, '<h1', all('h1'), ALWAYS, { color: 'red' })!;
    expect(now.html).toBe(wanted);
    // And back again: a style without any rule goes.
    expect(changed(now.html, '<h1', all('h1'), ALWAYS, { color: null })!.html.replace(/\n/g, '')).toBe(html.replace(/\n/g, ''));
  }
});

test('one element gets a name for how it looks under the mouse', () => {
  const html = page('<style>a { color: red }</style>', '<a class="b" style="color: green">1</a><a>2</a><a>3</a>');
  const one = changed(html, '<a class', ONE, HOVER, { color: 'blue' })!.html;
  expect(one).toBe(html.replace('red }', 'red }\n.look-1:hover { color: blue !important; }').replace('class="b"', 'class="b look-1"'));
  // The next change is about the same rule.
  const two = changed(one, '<a class', ONE, HOVER, { color: 'pink', width: '1px' })!.html;
  expect(two).toBe(one.replace('blue !important;', 'pink !important; width: 1px !important;'));
  const phone = changed(two, '<a class', ONE, { state: 'hover', phone: true }, { color: 'black' })!.html;
  expect(phone).toContain('@media (max-width: 600px) {\n  .look-1:hover { color: black !important; }\n}');
  // Others get another name, also several of them together.
  const others = changed(two, ['<a>2', '<a>3'], ONE, HOVER, { color: 'black' })!.html;
  expect(others).toContain('<a class="look-2">2</a><a class="look-2">3</a>');
  expect(others).toContain('\n.look-2:hover { color: black !important; }');
  // Without a look, the name goes again.
  expect(changed(one, '<a class', ONE, HOVER, { color: null })!.html).toBe(html);
});

test('elements that are changed alone and together keep one look each', () => {
  const html = page('<style>p { a: b }</style>', '<a>1</a><i>2</i><u>3</u>');
  const step = (html: string, on: string[], color: string | null) => {
    const now = changed(html, on, ONE, HOVER, { color })!.html;
    for (const [, names] of now.matchAll(/class="([^"]*)"/g)) expect(names.split(' ').filter((c) => c.startsWith('look-')).length, now).toBeLessThan(2);
    return now;
  };
  /** The colour of an element under the mouse. */
  const colour = (html: string, tag: string) => {
    const [, name] = new RegExp(`<${tag} class="(look-\\d+)"`).exec(html) ?? [];
    return name && [...html.matchAll(new RegExp(`\\.${name}:hover \\{ color: (\\w+) !important; \\}`, 'g'))].at(-1)?.[1];
  };
  let now = step(html, ['<a'], 'red');
  now = step(now, ['<a', '<i'], 'blue');
  expect(['a', 'i', 'u'].map((t) => colour(now, t))).toEqual(['blue', 'blue', undefined]);
  now = step(now, ['<a'], 'green');
  expect(['a', 'i'].map((t) => colour(now, t))).toEqual(['green', 'blue']);
  // Also when they look different, or only one of them has a look.
  expect(step(now, ['<u', '<a', '<i'], null)).toBe(html);
  expect(step(step(html, ['<i'], 'red'), ['<a', '<i'], null)).toBe(html);
});

test('a copy of an element can look different from the first one', () => {
  const html = page('<style>.look-1:hover { color: red !important; width: 1px !important; }\n@media (max-width: 600px) { .look-1 { color: green !important } }</style>', '<a class="look-1">1</a><a class="look-1">2</a>');
  const now = changed(html, '<a class="look-1">2', ONE, HOVER, { color: 'blue' })!.html;
  expect(now).toContain('<a class="look-1">1</a><a class="look-2">2</a>');
  expect(now).toContain('.look-1:hover { color: red !important; width: 1px !important; }');
  expect(now).toContain('.look-2:hover { color: blue !important; width: 1px !important; }');
  expect(now).toMatch(/\.look-1 \{ color: green !important \}\s+\.look-2 \{ color: green !important; \}/);
});

test('nothing is broken by a value or by styles without an end', () => {
  const html = page('<style>p { color: red; content: (1</style>', '<p>a</p>');
  expect(changed(html, '<p>', all('p'), ALWAYS, { width: '1px' })!.html).toBe(html.replace('(1</style>', '(1</style>\n<style>\np { width: 1px; }\n</style>\n'));
  for (const bad of ['red } a { b: c', 'x</style>', '"']) for (const scope of [ONE, all('p')]) expect(changed(html, '<p>', scope, HOVER, { color: bad }), bad).toBeNull();
});

// ---- the whole page ----

const HEX: Record<string, string> = { red: '#ff0000', '#f00': '#ff0000', '#ff0000': '#ff0000', 'rgba(255, 0, 0, 0.5)': '#ff000080', blue: '#0000ff', '#00f': '#0000ff' };
const known = (word: string) => (/^\{\{\s*company\.colour\s*\}\}$/.test(word) ? '{{company.colour}}' : (HEX[word.toLowerCase()] ?? null));
const MANY = page('<style>p { color: red; border: 1px solid rgba(255, 0, 0, 0.5) } h1 { color: {{company.colour}} }</style><link rel=stylesheet href=a.css>', '<p style="background: #F00; font-family: &quot;Open Sans&quot;, serif">a</p><table bgcolor="ff0000"><tr><td>red</table><font color=blue face="Arial">b</font><svg fill="red"></svg>');
const FILES = { 'a.css': 'a { color: #f00; font: 12px "Open Sans" , serif } b { color: blue }' };

test('colours are changed everywhere at once', () => {
  expect(coloursOf(MANY, FILES, known)).toEqual([{ colour: '#ff0000', count: 6 }, { colour: '#0000ff', count: 2 }, { colour: '{{company.colour}}', count: 1 }]);
  const { edits, files } = recolour(MANY, FILES, known, '#ff0000', '#112233')!;
  const now = apply(MANY, edits);
  expect(now).toBe(MANY.replace('color: red', 'color: #112233').replace('rgba(255, 0, 0, 0.5)', 'rgba(17, 34, 51, 0.5)').replace('#F00', '#112233').replace('bgcolor="ff0000"', 'bgcolor="#112233"').replace('fill="red"', 'fill="#112233"'));
  expect(files).toEqual({ 'a.css': FILES['a.css'].replace('#f00', '#112233') });
  // Files know nothing about the company, so its colour stands only in the page.
  const own = recolour(MANY, FILES, known, '#ff0000', '{{company.colour}}')!;
  expect(apply(MANY, own.edits)).toBe(now.replaceAll('#112233', '{{company.colour}}').replace('rgba(17, 34, 51, 0.5)', 'rgba(255, 0, 0, 0.5)'));
  expect([own.files, own.left]).toEqual([{}, 2]);
  expect(apply(MANY, recolour(MANY, FILES, known, '{{company.colour}}', '#112233')!.edits)).toBe(MANY.replace('{{company.colour}}', '#112233'));
});

test('fonts are changed everywhere at once', () => {
  expect(fontsOf(MANY, FILES)).toEqual([{ font: '"Open Sans", serif', count: 2 }, { font: 'Arial', count: 1 }]);
  const { edits, files } = refont(MANY, FILES, '"Open Sans", serif', 'Georgia, serif');
  expect(apply(MANY, edits)).toBe(MANY.replace('&quot;Open Sans&quot;, serif', 'Georgia, serif'));
  expect(files).toEqual({ 'a.css': FILES['a.css'].replace('"Open Sans" , serif', 'Georgia, serif') });
  expect(apply(MANY, refont(MANY, FILES, 'Arial', 'Georgia, serif').edits)).toBe(MANY.replace('face="Arial"', 'face="Georgia, serif"'));
});

test('a large page is changed quickly', () => {
  const html = page(`<style>${'.a > b { color: red; }\n'.repeat(5000)}</style>`, '<div><p class="a" style="color: red">x</p></div>\n'.repeat(4000));
  const at = html.lastIndexOf('<p class');
  for (const act of [() => restyle(html, {}, [at], ONE, [{ when: HOVER, styles: { color: 'blue' } }]), () => restyle(html, {}, [at], all('.a'), [{ when: ALWAYS, styles: { color: 'blue' } }]), () => recolour(html, {}, known, '#ff0000', '#112233')]) {
    const start = performance.now();
    expect(act()).not.toBeNull();
    expect(performance.now() - start).toBeLessThan(1500);
  }
});
