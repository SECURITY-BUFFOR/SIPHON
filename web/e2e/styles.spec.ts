// Rules of styles, changed as text. This runs without a browser.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { apply } from '../app/src/editor/source';
import { addressIn, fileAt } from '../app/src/editor/addresses';
import { alike, shownAt, split, stateOf, weight, withState } from '../app/src/editor/selectors';
import { addRule, colours, fonts, imports, inline, rules, setIn, setInline, type Rule, type Without } from '../app/src/editor/styles';

const root = join(__dirname, '../../crates/siphon-core');
const inPages = ['tests/pages', 'src/example'].flatMap((folder) =>
  readdirSync(join(root, folder)).filter((f) => f.endsWith('.html')).flatMap((f) => [...readFileSync(join(root, folder, f), 'utf8').matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((m) => m[1])),
);
const MESSY = [
  '',
  'p{color:red}',
  'p { color: red }',
  'p{}',
  '@charset "utf-8"; @import url("a.css") screen;\n/* } p { color: red */ a , .b:hover{ color : blue ;; margin:0 auto!important }',
  '.a::before { content: "}\\"{;"; background: url(a;b.png) no-repeat, url( "c}.png" ) }\n.b { top: calc((1px + 2px) * 3) }',
  '@media screen and (max-width: 600px) {\n  p { color: red; }\n  @supports (display: grid) { .g { display: grid } }\n}\n@font-face { font-family: X; src: url(x.woff) }\n@keyframes k { from { color: red } to { color: #fff } }\nh1 { color: green }',
  'main { border-top: 4px solid {{company.colour}}; color: {{ x }} }',
  '.card {\r\n\tpadding: 1px;\r\n\tcolor: red\r\n}\r\n',
  '.out { color: red; & .in { color: blue } width: 1px }',
  'p { color: red; } } a { color: blue }',
  '<!-- p { color: red } -->',
  'p { color: red; width: (1px } a { }',
  'p { color: red; /* never closed ',
  'p { color: red; content: "never closed\n; width: 1px }',
  '@media print { p { color: red }',
];
const sheets = [...inPages, ...MESSY];
const all = (css: string) => rules(css).map((r) => [r.media, r.selector, r.list.map((d) => `${d.name}: ${d.value}${d.important ? ' !important' : ''}`)]);
const find = (css: string, selector: string) => rules(css).find((r) => r.selector === selector)!;
const set = (css: string, selector: string, styles: Record<string, string | null>, important = false) => apply(css, setIn(css, find(css, selector), styles, important)!);

test('rules are read like a browser reads them', () => {
  expect(inPages.length).toBeGreaterThan(5);
  expect(all(MESSY[4])).toEqual([[null, 'a , .b:hover', ['color: blue', 'margin: 0 auto !important']]]);
  expect(imports(MESSY[4]).map((i) => [i.address, i.media])).toEqual([['a.css', 'screen']]);
  expect(all(MESSY[5])).toEqual([[null, '.a::before', ['content: "}\\"{;"', 'background: url(a;b.png) no-repeat, url( "c}.png" )']], [null, '.b', ['top: calc((1px + 2px) * 3)']]]);
  expect(all(MESSY[6])).toEqual([['screen and (max-width: 600px)', 'p', ['color: red']], ['screen and (max-width: 600px)', '.g', ['display: grid']], [null, 'h1', ['color: green']]]);
  expect(all(MESSY[7])).toEqual([[null, 'main', ['border-top: 4px solid {{company.colour}}', 'color: {{ x }}']]]);
  expect(all(MESSY[9])).toEqual([[null, '.out', ['color: red', 'width: 1px']]]);
  expect(all(MESSY[10])[0]).toEqual([null, 'p', ['color: red']]);
  expect(all(MESSY[13])).toEqual([[null, 'p', ['color: red']]]);
  expect(all('@media (min-width: 1px) { @media print { p { x: y } } }')).toEqual([['(min-width: 1px) and print', 'p', ['x: y']]]);
});

test('a change is about one rule, and back again is the same text', () => {
  let count = 0;
  for (const css of sheets) {
    for (const [number, rule] of rules(css).entries()) {
      count++;
      const inside = (edits: ReturnType<typeof setIn>) => {
        for (const e of edits!) expect(e.from >= rule.from && e.to <= rule.to, css).toBe(true);
        return apply(css, edits!);
      };
      if (/: \(1px/.test(css.slice(rule.from, rule.to))) {
        // Whatever follows belongs to what has no end.
        expect(setIn(css, rule, { 'letter-spacing': '3px' }), css).toBeNull();
        continue;
      }
      const more = inside(setIn(css, rule, { 'letter-spacing': '3px' }));
      const now = rules(more)[number];
      expect(now.list.map((d) => [d.name, d.value]), css).toEqual([...rule.list.map((d) => [d.name, d.value]), ['letter-spacing', '3px']]);
      expect(rules(more).length, css).toBe(rules(css).length);
      if (rule.list.length) expect(apply(more, setIn(more, now, { 'letter-spacing': null })!), css).toBe(css);
      const [first] = rule.list;
      if (!first || rule.list.filter((d) => d.name === first.name).length > 1) continue;
      const other = inside(setIn(css, rule, { [first.name]: '7px' }));
      const back = apply(other, setIn(other, rules(other)[number], { [first.name]: css.slice(first.at, first.end) })!);
      expect(back, css).toBe(css);
    }
  }
  expect(count).toBeGreaterThan(50);
});

test('declarations are written like those beside them', () => {
  expect(set('p{color:red}', 'p', { width: '1px' })).toBe('p{color:red;width:1px}');
  expect(set('p{color:red;}', 'p', { width: '1px' })).toBe('p{color:red;width:1px;}');
  expect(set('p { color: red; }', 'p', { color: 'blue', width: '1px' })).toBe('p { color: blue; width: 1px; }');
  expect(set('.card {\r\n\tpadding: 1px;\r\n\tcolor: red\r\n}\r\n', '.card', { width: '1px' })).toBe('.card {\r\n\tpadding: 1px;\r\n\tcolor: red;\r\n\twidth: 1px\r\n}\r\n');
  expect(set('p {}', 'p', { width: '1px', color: 'red' })).toBe('p { width: 1px; color: red; }');
  // A rule about nothing goes.
  expect(set('a { b: c }\np { color: red; }\nh1 { x: y }', 'p', { color: null })).toBe('a { b: c }\nh1 { x: y }');
  expect(set('p { /* why */ color: red; }', 'p', { color: null })).toBe('p { /* why */ }');
  // The one that counts is changed, and the others go.
  expect(set('p { color: red; color: blue }', 'p', { color: 'green' })).toBe('p { color: green }');
  expect(set('p { color: red !important; color: blue }', 'p', { color: 'green' })).toBe('p { color: green !important }');
  expect(set('p { color: red }', 'p', { color: 'green' }, true)).toBe('p { color: green !important }');
  expect(set('p { color: red }', 'p', { color: 'red' })).toBe('p { color: red }');
});

test('a value for all sides and one for each do not stand against each other', () => {
  expect(set('p { padding-left: 1px; padding: 2px; padding-top: 3px }', 'p', { padding: '9px' })).toBe('p { padding: 9px }');
  expect(set('p { padding-left: 1px; padding: 2px }', 'p', { 'padding-left': '9px' })).toBe('p { padding: 2px; padding-left: 9px }');
  expect(set('p { background: #fff; color: red }', 'p', { 'background-color': '#000' })).toBe('p { background: #000; color: red }');
  expect(set('p { background: #fff; color: red }', 'p', { 'background-color': null })).toBe('p { color: red }');
  expect(set('p { background: url(a.png) red }', 'p', { 'background-color': '#000' })).toBe('p { background: url(a.png) red; background-color: #000 }');
  expect(set('p { border: 1px solid red; border-top-color: blue }', 'p', { border: 'none' })).toBe('p { border: none }');
  // Nothing that would end the declaration.
  for (const bad of ['red; x: y', 'red } a {', '"', 'url(', 'a /* b', '{{', 'x\\']) expect(setIn('p { color: red }', rules('p { color: red }')[0], { color: bad }), bad).toBeNull();
});

test('a new rule comes last, but before those for phones', () => {
  const add = (css: string, media: string | null = null) => {
    const edits = addRule(css, '.x', media, { color: 'red', width: '1px' });
    return edits && apply(css, edits);
  };
  const rule = '.x { color: red; width: 1px; }';
  const phone = '(max-width: 600px)';
  expect(add('')).toBe(`${rule}\n`);
  expect(add('\np { a: b }\n')).toBe(`\np { a: b }\n${rule}\n`);
  expect(add('  p { a: b }\n  ')).toBe(`  p { a: b }\n  ${rule}\n  `);
  const both = add('p { a: b }', phone)!;
  expect(both).toBe(`p { a: b }\n@media ${phone} {\n  ${rule}\n}`);
  expect(add(both)).toBe(`p { a: b }\n${rule}\n@media ${phone} {\n  ${rule}\n}`);
  const twice = apply(both, addRule(both, '.y', '(max-width:600px)', { a: 'b' })!);
  expect(twice).toBe(`p { a: b }\n@media ${phone} {\n  ${rule}\n  .y { a: b; }\n}`);
  for (const css of sheets) {
    const now = add(css);
    if (now === null) continue;
    const before = all(css);
    const [last] = all(now).filter((r) => !before.some((b) => String(b) === String(r)));
    expect(last, css).toEqual([null, '.x', ['color: red', 'width: 1px']]);
    expect(all(now).length, css).toBe(before.length + 1);
  }
  // What was never closed is closed first.
  expect(add('@media print { p { color: red }')).toBe(`@media print { p { color: red }}\n${rule}`);
  expect(add('p { color: red; /* never closed ')).toBeNull();
});

test('whatever browsers leave out is no rule', () => {
  // A `;` between rules belongs to the next one, which nobody understands then.
  expect(all('p{color:red}; p{color:lime} b{x:y;color:red}').map((r) => r[1])).toEqual(['p', 'b']);
  expect(all('p{a:b};@media all{p{a:c}}i{a:b}').map((r) => r[1])).toEqual(['p', 'i']);
  expect(all('@media all{p{a:b}; p{a:c} i{a:b}}').map((r) => r[1])).toEqual(['p', 'i']);
  expect(all('@charset "x"; @layer a, b; p{a:b}').map((r) => r[1])).toEqual(['p']);
  for (const css of ['p{color:red};', 'p{color:red}\n; /* x */']) for (const media of [null, '(max-width: 600px)']) expect(addRule(css, '.x', media, { a: 'b' }), css).toBeNull();
  expect(addRule('@media (max-width: 600px) { p{color:red}; }', '.x', '(max-width: 600px)', { a: 'b' })).toBeNull();
  // Rules in other rules are about something else.
  expect(all('.c{color:red;@media all{padding:1px;.d{margin:1px}}}')).toEqual([[null, '.c', ['color: red']]]);
});

test('it is known under which conditions rules stand', () => {
  const read = (css: string) => rules(css).map((r) => [r.selector, r.supports, r.unsure]);
  expect(read('@supports (display: grid) { a { a: b } @supports not (x: y) { b { a: b } } } c { a: b }')).toEqual([['a', ['(display: grid)'], false], ['b', ['(display: grid)', 'not (x: y)'], false], ['c', [], false]]);
  for (const other of ['container (width > 1px)', 'scope (.zz)', 'starting-style', 'document url(x)']) expect(read(`@${other} { a { a: b } } b { a: b }`), other).toEqual([['a', [], true], ['b', [], false]]);
  expect(rules('@media print, (max-width: 9px) { @media screen { a { a: b } } }')[0].media).toBe('print and screen, (max-width: 9px) and screen');
});

test('sheets that bring in others say how', () => {
  const read = (css: string) => imports(css).map((i) => [i.address, i.media, i.layered, i.supports]);
  expect(read('@import "print.css" print; @import"more.css";@import url( my styles/a.css ) ; @import url("b c.css") screen and (min-width: 9px);')).toEqual([
    ['print.css', 'print', false, []], ['more.css', null, false, []], ['my styles/a.css', null, false, []], ['b c.css', 'screen and (min-width: 9px)', false, []],
  ]);
  expect(read("@charset 'x'; @layer a; @import 'a.css' layer; @import 'b.css' layer(x.y) supports(display: grid) print; @import 'c.css' supports(not (a: b))")).toEqual([
    ['a.css', null, true, []], ['b.css', 'print', true, ['(display: grid)']], ['c.css', null, false, ['not (a: b)']],
  ]);
  // Behind a rule they do not count.
  expect(read('p { a: b } @import "a.css";')).toEqual([]);
});

const instead: Without = (name, value, gone) => {
  if (value.includes('var(')) return null;
  const parts = name === 'padding' ? ['top', 'right', 'bottom', 'left'].map((s): [string, string] => [`padding-${s}`, value]) : ['width', 'style', 'color'].map((x, i): [string, string] => [`border-${x}`, value.split(' ')[i]]);
  return Object.fromEntries(parts.filter(([x]) => !gone.includes(x)));
};
test('a part of a value for several things can be taken away', () => {
  const without = (css: string, styles: Record<string, string | null>, how: Without = instead) => {
    const edits = setIn(css, rules(css)[0], styles, false, how);
    return edits && apply(css, edits);
  };
  expect(without('.c { padding: 10px; color: red }', { 'padding-left': null })).toBe('.c { padding-top: 10px; padding-right: 10px; padding-bottom: 10px; color: red }');
  expect(without('.c{border:2px solid #ccc!important}', { 'border-style': null })).toBe('.c{border-width:2px !important;border-color:#ccc !important}');
  expect(without('.c { border: 2px solid #ccc }', { 'border-style': null, 'border-width': null, color: 'red' })).toBe('.c { border-color: #ccc; color: red }');
  expect(without('.c { border: 2px solid #ccc }', { 'border-style': null, 'border-width': null, 'border-color': null })).toBe('');
  expect(without('.c { border: 2px var(--x) }', { 'border-style': null })).toBeNull();
  expect(without('.c { border: 2px solid red }', { 'border-style': null }, () => null)).toBeNull();
  expect(setInline('padding: 10px', { 'padding-left': null }, false, instead)).toBe('padding-top: 10px; padding-right: 10px; padding-bottom: 10px');
  expect(setInline('padding: 10px', { 'padding-left': null })).toBeUndefined();
});

test('what is written beside a value stays', () => {
  const css = 'p { color: red !important /* x */; margin: 0 /* y */ }';
  expect(all(css)[0][2]).toEqual(['color: red !important', 'margin: 0']);
  expect(set(css, 'p', { color: 'blue', margin: '1px' })).toBe('p { color: blue !important /* x */; margin: 1px /* y */ }');
  expect(set('p { color: red /* x */ }', 'p', { color: 'blue' })).toBe('p { color: blue /* x */ }');
});

test('rules in a layer are known, because they count less', () => {
  expect(rules('@layer base { p { a: b } @media print { i { a: b } } } @layer x, y; b { a: b }').map((r) => [r.selector, r.layered])).toEqual([['p', true], ['i', true], ['b', false]]);
});

test('what counts more is known', () => {
  expect(split('a, .b:is(c, d) , [x="1,2"]')).toEqual(['a', '.b:is(c, d)', '[x="1,2"]']);
  const list: [string, number[]][] = [
    ['*', [0, 0, 0]], ['p', [0, 0, 1]], ['main > p.a:hover', [0, 2, 2]], ['#a .b[c=d] e::before', [1, 2, 2]], [':where(#a) p', [0, 0, 1]], [':is(#a, p) b', [1, 0, 1]],
    [':not(.a):nth-child(2n + 1)', [0, 2, 0]], ['a:before', [0, 0, 2]], ['.a\\.b', [0, 1, 0]],
  ];
  for (const [selector, wanted] of list) expect(weight(selector), selector).toEqual(wanted);
});

test('states of an element are told from the element', () => {
  const list: [string, string, string][] = [
    ['a', 'a', 'normal'], ['a:hover', 'a', 'hover'], ['.nav > :hover', '.nav > *', 'hover'], ['.nav:hover a', '.nav a', 'hover'], ['a:hover b.x', 'a b.x', 'hover'], [':hover', '*', 'hover'],
    ['input:focus', 'input', 'focus'], ['input:focus-visible', 'input', 'focus'], ['form:focus-within input', 'form input', 'focus'], ['[x=":hover"]', '[x=":hover"]', 'normal'],
    ['a:nth-child(2n+1):hover', 'a:nth-child(2n+1)', 'hover'],
  ];
  for (const [selector, base, state] of list) expect(stateOf(selector), selector).toEqual({ base, state });
  // They are about something else, or about more than one state.
  for (const other of ['a::before', 'a:before', 'a:hover::after', 'a:active', 'a:visited', 'a:not(:hover)', 'input:focus + label', 'a:hover:focus']) expect(stateOf(other).state, other).toBeNull();
  expect(withState('a, .b > c', 'hover')).toBe('a:hover, .b > c:hover');
  expect(withState('a', 'normal')).toBe('a');
  expect(withState('input[x="a,b"]', 'focus')).toBe('input[x="a,b"]:focus');
  for (const [selector, , state] of list.slice(0, 2)) expect(stateOf(withState('a', state as 'hover')).base, selector).toBe('a');
  expect(alike('.a>b ,  c', '.a > b,c')).toBe(true);
  expect(alike('.a b', '.ab')).toBe(false);
});

test('it is known on which screens a rule counts', () => {
  const list: [string | null, boolean, boolean][] = [
    [null, true, true], ['screen', true, true], ['print', false, false], ['only screen and (max-width: 600px)', false, true], ['(min-width:768px)', true, false], ['(max-width: 40em)', false, true],
    ['screen and (min-width: 300px) and (max-width: 700px)', false, true], ['print, (max-width: 600px)', false, true], ['(width >= 700px)', true, false], ['(width<=700px)', false, true], ['(700px <= width)', true, false], ['(700px >= width)', false, true],
    ['(300px <= width <= 700px)', false, true], ['(hover: hover)', true, false], ['(prefers-color-scheme: dark)', false, false], ['not print', true, true], ['not screen and (max-width: 600px)', true, false],
    ['(max-width: 300px)', false, false], ['', true, true],
  ];
  for (const [media, wide, phone] of list) expect([shownAt(media, 1280), shownAt(media, 390)], String(media)).toEqual([wide, phone]);
});

test('files are found like the server finds them', () => {
  expect(fileAt('css/a.css')).toBe('css/a.css');
  expect(fileAt(' ./css//a.css?v=1#x ')).toBe('css/a.css');
  expect(fileAt('/css/a.css', 'pages')).toBe('css/a.css');
  expect(fileAt('../img/a%20b.png', 'css/more')).toBe('css/img/a b.png');
  expect(fileAt('..\\a.png', 'css')).toBe('a.png');
  for (const none of ['https://x.example/a.css', '//x.example/a.css', 'data:text/css,a', '{{company.logo}}', '#a', '', '%']) expect(fileAt(none), none).toBe(none === '%' ? '%' : null);
  // And the other way round.
  for (const [path, folder, address] of [['img/a.png', '', 'img/a.png'], ['img/a.png', 'css', '../img/a.png'], ['css/img/a.png', 'css', 'img/a.png'], ['a b#1.png', 'x/y', '../../a%20b%231.png']]) {
    expect(addressIn(path, folder), path).toBe(address);
    expect(fileAt(address, folder), path).toBe(path);
  }
});

test('the style of one element is changed like a rule', () => {
  const list: [string, Record<string, string | null>, string | null | undefined][] = [
    ['', { color: 'red' }, 'color: red'], ['color: red', { color: null }, null], ['color: red; margin: 0', { color: null }, 'margin: 0'], ['margin: 0', { color: 'red', width: '1px' }, 'margin: 0; color: red; width: 1px'],
    ['margin:0', { color: 'red' }, 'margin:0;color:red'], ['padding-left: 1px; color: red', { padding: '2px' }, 'color: red; padding: 2px'], ['padding: 2px', { 'padding-left': '1px' }, 'padding: 2px; padding-left: 1px'],
    ['color: red', { 'font-family': '"Open Sans", serif' }, 'color: red; font-family: "Open Sans", serif'], ['color: red', { color: 'red' }, 'color: red'], ['color: red', { width: null }, 'color: red'],
    ['color: red', { color: 'blue; x: y' }, undefined], ['width: {{x}}', { color: '{{company.colour}}' }, 'width: {{x}}; color: {{company.colour}}'], [' color:red ; ', { color: null }, null],
  ];
  for (const [text, styles, wanted] of list) expect(setInline(text, styles), text).toBe(wanted);
  expect(setInline('color: red', { color: 'blue' }, true)).toBe('color: blue !important');
  // What has no end would take in whatever follows, and what only old browsers know stays.
  for (const open of ['background:url(x.png', 'color: red; content: "x']) expect(setInline(open, { margin: '5px' }), open).toBeUndefined();
  expect(setInline('*zoom:1', { color: 'red' })).toBe('*zoom:1; color: red');
  expect(setInline('*zoom:1;', { color: null })).toBe('*zoom:1;');
  expect(inline('a: b; c: d !important').map((d) => [d.name, d.value, d.important])).toEqual([['a', 'b', false], ['c', 'd', true]]);
});

test('colours and fonts are found where they are values', () => {
  const names: Record<string, string> = { red: '#ff0000', white: '#ffffff', '#fff': '#ffffff', '#ffffff': '#ffffff', 'rgb(255, 0, 0)': '#ff0000', tan: '#d2b48c' };
  const read = (word: string) => names[word.toLowerCase()] ?? null;
  const css = '#fff { color: #FFF; background: url(#fff) red; font-family: Tan, "red"; border: 1px solid rgb(255, 0, 0); white-space: pre }\n/* #fff */ @keyframes k { to { color: #ffffff } }\n:root { --main: red; }';
  expect(colours(css, read).map((c) => [c.colour, css.slice(c.from, c.to)])).toEqual([
    ['#ffffff', '#FFF'], ['#ff0000', 'red'], ['#ff0000', 'rgb(255, 0, 0)'], ['#ffffff', '#ffffff'], ['#ff0000', 'red'],
  ]);
  const text = 'a { font: italic bold 16px/1.5 "Open Sans", sans-serif; } b { font-family:Arial , sans-serif } c { font: inherit } @font-face { font-family: X }';
  expect(fonts(text).map((f) => [f.font, text.slice(f.from, f.to)])).toEqual([['"Open Sans", sans-serif', '"Open Sans", sans-serif'], ['Arial, sans-serif', 'Arial , sans-serif']]);
  const own = 'main { border: 1px solid {{company.colour}}; width: {{ company.colour }} }';
  expect(colours(own, (word) => (word.startsWith('{{') ? 'own' : null)).map((c) => own.slice(c.from, c.to))).toEqual(['{{company.colour}}']);
  // The same in the `style` of an element.
  expect(colours('color: red; background: #fff', read, true).map((c) => c.from)).toEqual([7, 24]);
});

test('large and strange styles stay quick', () => {
  const large = '.card > a:hover { color: #123456; padding: 1px 2px; }\n'.repeat(20_000);
  const start = performance.now();
  expect(rules(large)).toHaveLength(20_000);
  expect(performance.now() - start).toBeLessThan(600);
  for (const part of ['(', '{', '[', '"', '/*', 'a{', '@media x{', 'a:', ';', '}', '\\', '{{', 'url(', ':is(']) {
    const begin = performance.now();
    const css = part.repeat(100_000);
    rules(css);
    colours(css, () => null);
    addRule(css, '.x', null, { a: 'b' });
    weight(css);
    split(css);
    expect(performance.now() - begin, part).toBeLessThan(1500);
  }
  const begin = performance.now();
  for (const css of [`p { color: red${' '.repeat(100_000)}x }`, `p { color: red ${'! '.repeat(50_000)}x }`, `p { color: red ${'/* */ '.repeat(20_000)} }`]) rules(css);
  expect(performance.now() - begin).toBeLessThan(500);
  const rule: Rule | undefined = rules('p { color: red }')[0];
  expect(rule.from).toBe(0);
});
