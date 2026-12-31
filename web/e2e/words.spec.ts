// What people do on the page itself, as changes of its text. This runs without a browser.
import { expect, test } from '@playwright/test';
import { serialize } from 'parse5';
import { chain, same, several } from '../app/src/editor/several';
import { apply, Source, type Change } from '../app/src/editor/source';
import { withoutLook, type Word } from '../app/src/editor/words';
import { elements, everywhere, inside, MESSY, read, words, type Element, type Parent } from './pages';

/** What the frame tells about an element in which people type. */
function told(e: Parent, still: number[]): Word[] {
  return e.childNodes.flatMap((c): Word[] => {
    if ('value' in c) return [c.value];
    if ('data' in c) return [{ note: c.data }];
    const at = (c as Element).sourceCodeLocation!.startTag!.startOffset;
    return [still.includes(at) ? { at } : { at, words: told(c as Element, still) }];
  });
}
const after = (html: string, change: Change | null) => (change ? apply(html, change.edits) : null);
const whole = (doc: Parent) => words(serialize(doc as never, { scriptingEnabled: false }));
/** The page after `change` was made in the tree instead of in the text. */
function wanted(html: string, change: (find: (at: number) => Element) => void): string {
  const { doc, found } = elements(html);
  change((at) => found.find((f) => f.at === at)!.e);
  return whole(doc);
}

test('typing changes only what was typed', () => {
  let [count, refused] = [0, 0];
  everywhere((html, { at }, source, name) => {
    const here = source.typed(at);
    if (!here) return;
    count++;
    expect(source.typed(here.at), `${name}: the same one again`).toEqual(here);
    const { e, at: from, end } = elements(html).found.find((f) => f.at === here.at)!;
    const now = told(e, here.still);
    // Not one letter is another one.
    expect(source.type(here.at, [now]), `${name}: nothing to do`).toEqual({ edits: [], at: here.at });
    const longer = source.type(here.at, [[...now, 'MARK']]);
    if (!longer) {
      // Behind a form without an end, the text would become a part of the form.
      refused++;
      return;
    }
    inside(longer, from, end, name);
    expect(words(after(html, longer)!).replace('MARK', ''), name).toBe(words(html));
    const bold = after(html, source.type(here.at, [[{ tag: 'b', words: ['Now: <'] }, ...now]]))!;
    expect(read(bold), name).toBe(
      wanted(html, (find) => {
        const own = find(here.at);
        const b = { nodeName: 'b', tagName: 'b', attrs: [], namespaceURI: own.namespaceURI, childNodes: [], parentNode: own } as unknown as Element;
        b.childNodes.push({ nodeName: '#text', value: 'Now: <', parentNode: b } as never);
        own.childNodes.unshift(b);
      }),
    );
  });
  expect(count).toBeGreaterThan(80);
  expect(refused).toBeLessThan(3);
});

test('words become bold, links and lines, and placeholders stay', () => {
  const html = '<p class=a>Dear {{first_name}},\r\n  see <b id="x">the &oacute;ther</b> page.<br>Bye</p>';
  const source = new Source(html);
  const [b, br] = [html.indexOf('<b '), html.indexOf('<br>')];
  expect(source.typed(b)).toEqual({ at: 0, still: [], next: 'p' });
  const type = (parts: Word[]) => after(html, source.type(0, [parts]));
  const [start, end] = ['Dear {{first_name}},\n  see ', ' page.'];
  const old: Word = { at: b, words: ['the óther'] };
  expect(type([start, old, end, { at: br }, 'Bye now'])).toBe(html.replace('Bye', 'Bye now'));
  expect(type([start, old, ' ', { tag: 'a', href: 'https://a.example/?a=1&b="2"', words: ['page'] }, '.', { at: br }, 'Bye'])).toBe(
    html.replace('page.', '<a href="https://a.example/?a=1&amp;b=&quot;2&quot;">page</a>.'),
  );
  expect(type([start, old, end, { at: br }, 'Bye', { tag: 'br' }, { tag: 'i', words: [{ tag: 'u', words: ['<me>'] }] }])).toBe(html.replace('Bye', 'Bye<br><i><u>&lt;me&gt;</u></i>'));
  // Somebody made the middle of a bold text normal: its two ends are bold as before, and only one has the id.
  expect(type([start, { at: b, words: ['the '] }, 'ó', { at: b, words: ['ther'] }, end, { at: br }, 'Bye'])).toBe(
    html.replace('&oacute;ther</b>', '</b>ó<b>ther</b>'),
  );
  expect(type([start, { tag: 'span', style: { 'font-weight': 'normal' }, words: ['x'] }])).toBe('<p class=a>Dear {{first_name}},\r\n  see <span style="font-weight: normal">x</span></p>');
  // Where the browser writes a space that does not break, people typed a plain one.
  expect(type([start, old, ' page\u00a0now.\u00a0', { at: br }, '\u00a0\u00a0Bye'])).toBe(html.replace('page.<br>Bye', 'page\u00a0now. <br>  Bye'.replace('\u00a0', '&nbsp;')));
  expect(type([])).toBe('<p class=a></p>');
});

test('other elements in a text stay as they are', () => {
  const html = '<label>Name: <!-- n --><input name=n> (<i>required</i>)</label>\n<div>Intro <p>One<div>Two</div></div>';
  const source = new Source(html);
  const [input, i, div, p, two] = ['<input', '<i>', '<div>', '<p>', '<div>Two'].map((x) => html.indexOf(x));
  expect(source.typed(input)).toBeNull();
  expect(source.typed(i)).toEqual({ at: 0, still: [input], next: null });
  expect(after(html, source.type(0, [['Full name: ', { note: ' n ' }, { at: input }, ' (', { at: i, words: ['needed'] }, ')']]))).toBe(html.replace('Name', 'Full name').replace('required', 'needed'));
  expect(source.typed(div)).toEqual({ at: div, still: [p, two], next: null });
  expect(after(html, source.type(div, [['Hello ', { at: p }, { at: two }]]))).toBe(html.replace('Intro', 'Hello'));
  // Whatever nobody can see on the page would be lost.
  expect(new Source('<p>a<script>x</script></p>').typed(0)).toBeNull();
  for (const no of ['<ul><li>a</li></ul>', '<select><option>a</select>', '<textarea>a</textarea>', '<img>', '<table><tr><td>x</table>', '<svg><text>a</text></svg>']) expect(new Source(no).typed(0), no).toBeNull();
  expect(new Source('<table><tr><td>x</table>').typed(11)).toEqual({ at: 11, still: [], next: null });
});

test('letters that nobody typed stay as they are written', () => {
  const html = '<p>Caf&eacute; &amp; bar & co, &#39;open&#39;&nbsp;now</p>';
  const says = "Café & bar & co, 'open'\u00a0now";
  const type = (...words: Word[]) => after(html, new Source(html).type(0, [words]));
  expect(type(`${says}!`)).toBe(html.replace('now', 'now!'));
  expect(type(says.replace('co', 'company'))).toBe(html.replace('co,', 'company,'));
  expect(type('Café & ', { tag: 'b', words: ['bar'] }, says.slice(10))).toBe(html.replace('bar', '<b>bar</b>'));
  expect(type(`<${says}`)).toBe(html.replace('Caf', '&lt;Caf'));
  // What no page can have is left out.
  expect(type(`${says}\0!`)).toBe(html.replace('now', 'now!'));
  // Behind the last element, the end of the page stays the end.
  const open = '<html><body><h1>Us</h1>\n<p>Tel 100\n</body>\n</html>\n';
  const source = new Source(open);
  const at = open.indexOf('<p>');
  expect(after(open, source.type(at, [['Tel 200\n\n\n']]))).toBe(open.replace('100', '200'));
  expect(after(open, source.setText(at, 'Tel 200'))).toBe(open.replace('100', '200'));
  expect(after(open, source.move(at, -1))).toMatch(/^<html><body><p>Tel 100\s*(<\/p>)?\s*<h1>Us<\/h1>\s*<\/body>\n<\/html>\n$/);
  expect(after(open, source.remove(at))).toBe('<html><body><h1>Us</h1>\n</body>\n</html>\n');
  const bare = '<p>Tel 100</html>';
  expect(after(bare, new Source(bare).type(0, [['Tel 200']]))).toBe('<p>Tel 200</html>');
});

test('words that were bold before can be plain', () => {
  const html = '<p>Very <span class="x" style="color: red; font-weight: bold">important</span> news</p>';
  const at = html.indexOf('<span');
  const type = (style: Record<string, string | null>, words: Word[] = ['important']) => after(html, new Source(html).type(0, [['Very ', { at, words, style }, ' news']]));
  expect(type({ 'font-weight': null })).toBe(html.replace('; font-weight: bold', ''));
  expect(type({ 'font-weight': 'normal', 'font-style': 'italic' })).toBe(html.replace('bold', 'normal; font-style: italic'));
  expect(type({ color: 'blue' })).toBeNull();
  expect(type({ 'font-weight': 'url(x)' })).toBeNull();
  // The browser makes two of one when only half of it changes.
  expect(after(html, new Source(html).type(0, [['Very ', { at, words: ['impor'] }, { at, words: ['tant'], style: { 'font-weight': null } }, ' news']]))).toBe(
    html.replace('important', 'impor</span><span class="x" style="color: red">tant'),
  );
});

test('when a look is not possible, the words still are', () => {
  const html = '<a href="/x"><div>Read our news</div></a>';
  const at = html.indexOf('<div');
  const words: Word[] = ['Read ', { tag: 'a', href: '/y', words: ['our'] }, ' last news'];
  expect(new Source(html).type(at, [words])).toBeNull();
  expect(after(html, new Source(html).type(at, withoutLook([words])))).toBe('<a href="/x"><div>Read our last news</div></a>');
});

test('nobody begins to type where it could not be kept', () => {
  expect(new Source('<p>One <b>two</b><br>three <img src="a.png"></p>').begins(0)).toEqual({ at: 0, still: [27], next: 'p' });
  // The text would become a part of the form that has no end.
  const html = '<div><form>In it</div>Behind</div>';
  for (const { at } of elements(html).found) {
    const source = new Source(html);
    const here = source.begins(at);
    if (here) expect(source.type(here.at, [['x']]), String(at)).not.toBeNull();
  }
  expect(new Source('<ul>a<li>b</li></ul>').begins(0)).toBeNull();
});

test('Enter begins the next paragraph or point', () => {
  const split = (html: string, at: number, ...parts: Word[][]) => {
    const change = new Source(html).type(at, parts);
    return change && [apply(html, change.edits), apply(html, change.edits).slice(change.at!).match(/^<[^>]*>[^<]*/)?.[0]];
  };
  expect(split('<div>\n  <p class="a" id="b">One two</p>\n</div>', 8, ['One'], ['two'])).toEqual(['<div>\n  <p class="a" id="b">One</p>\n  <p class="a">two</p>\n</div>', '<p class="a">two']);
  expect(split('<ul><li>One two<li>x</ul>', 4, ['One'], ['two'], ['three'])).toEqual(['<ul><li>One<li>two</li><li>three</li><li>x</ul>', '<li>three']);
  expect(split('<p>One two<p>x', 0, ['One'], ['two'])).toEqual(['<p>One<p>two</p><p>x', '<p>two']);
  // Behind a heading, a text goes on.
  expect(split('<h1 class="big">One</h1>', 0, ['One'], ['two'])).toEqual(['<h1 class="big">One</h1><p>two</p>', '<p>two']);
  // Nobody wants the empty ones that are left.
  expect(split('<p>One</p>', 0, ['One'], [], [' '])?.[0]).toBe('<p>One</p>');
  expect(split('<p>One</p>', 0, [], ['two'])?.[0]).toBe('<p></p><p>two</p>');
  // A part of a text that is bold is bold in both.
  const html = '<p>a <b>bold text</b> z</p>';
  expect(split(html, 0, ['a ', { at: 5, words: ['bold'] }], [{ at: 5, words: ['text'] }, ' z'])?.[0]).toBe('<p>a <b>bold</b></p><p><b>text</b> z</p>');
  expect(new Source(html).typed(5)?.next).toBe('p');
  expect(new Source('<ul><li>a</ul>').typed(4)?.next).toBe('li');
  // Elsewhere there is no next one.
  expect(split('<button>One</button>', 0, ['One'], ['two'])).toBeNull();
});

test('what makes no sense changes nothing', () => {
  const html = '<p>One <b>two</b></p><p>x</p>';
  const source = new Source(html);
  const no = (...words: unknown[]) => expect(source.type(0, [words as Word[]]), JSON.stringify(words).slice(0, 80)).toBeNull();
  no('One ', { at: 21 });
  no('One ', { at: 3 });
  no('One ', { at: 0, words: ['x'] });
  no({ tag: 'script', words: ['x'] });
  no({ tag: 'a onclick=x', words: ['x'] });
  no({ tag: 'span', style: { 'font-weight': 'normal; background: url(x)' }, words: ['x'] });
  no({ tag: 'span', style: { background: 'red' }, words: ['x'] });
  no({ tag: 'b', words: 'x' });
  no({ tag: 'a', href: 5, words: ['x'] });
  no(5);
  no(null);
  let deep: unknown = 'x';
  for (let i = 0; i < 20_000; i++) deep = { tag: 'b', words: [deep] };
  expect(source.type(0, [[deep as Word]])).toBeNull();
  expect(source.type(3, [['x']])).toBeNull();
  expect(source.type(0, [])).toBeNull();
});

test('an element goes to every place where it can stand', () => {
  let [moved, refused] = [0, 0];
  everywhere((html, { at }, source, name) => {
    if (html.length > 1500) return;
    const { found } = elements(html);
    for (const { at: into, e: parent } of found) {
      const places = parent.childNodes.filter((c): c is Element => 'tagName' in c && !!c.sourceCodeLocation?.startTag).map((c) => c.sourceCodeLocation!.startTag!.startOffset);
      for (const before of [...places, null]) {
        const change = source.moveTo(at, { into, before });
        const what = `${name}, into ${parent.tagName} at ${into} before ${before}`;
        if (!change) {
          refused++;
          continue;
        }
        if (change.edits.length) moved++;
        const now = apply(html, change.edits);
        expect(read(now), what).toBe(
          wanted(html, (find) => {
            const [own, to] = [find(at), find(into)];
            const next = before === at ? null : before === null ? null : find(before);
            if (before === at) return;
            own.parentNode!.childNodes.splice(own.parentNode!.childNodes.indexOf(own), 1);
            to.childNodes.splice(next ? to.childNodes.indexOf(next) : to.childNodes.length, 0, own);
          }),
        );
        expect(elements(now).found.find((f) => f.at === change.at)?.e.tagName, what).toBe(source.find(at)!.tag);
      }
    }
  });
  expect(moved).toBeGreaterThan(300);
  expect(refused).toBeGreaterThan(300);

  const html = '<div>\n  <p>a</p>\n  <p>b</p>\n</div>\n<section>\n</section>\n<p>c</p>';
  const source = new Source(html);
  const [div, a, b, section, c] = ['<div', '<p>a', '<p>b', '<section', '<p>c'].map((x) => html.indexOf(x));
  expect(after(html, source.moveTo(c, { into: div, before: b }))).toBe('<div>\n  <p>a</p>\n  <p>c</p>\n  <p>b</p>\n</div>\n<section>\n</section>');
  expect(after(html, source.moveTo(a, { into: div, before: null }))).toBe('<div>\n  <p>b</p>\n  <p>a</p>\n</div>\n<section>\n</section>\n<p>c</p>');
  expect(after(html, source.moveTo(a, { into: section, before: null }))).toBe('<div>\n  <p>b</p>\n</div>\n<section>\n<p>a</p></section>\n<p>c</p>');
  // It is there already.
  expect(source.moveTo(a, { into: div, before: b })).toEqual({ edits: [], at: a });
  expect(source.moveTo(a, { into: div, before: a })).toEqual({ edits: [], at: a });
  // Not into itself, a text or an element of another kind.
  expect(source.moveTo(div, { into: div, before: a })).toBeNull();
  expect(source.moveTo(section, { into: a, before: null })).toBeNull();
  expect(new Source('<ul><li>a</li></ul><p>b</p>').moveTo(19, { into: 0, before: null })).toBeNull();
  expect(new Source('<ul><li>a</li></ul><div></div>').moveTo(4, { into: 19, before: null })).toBeNull();
  expect(new Source('<form><p>a</p></form><form></form>').moveTo(21, { into: 0, before: null })).toBeNull();
});

test('new elements go to the place where they are dropped', () => {
  const html = '<body>\n  <h1>a</h1>\n  <div></div>\n  <p>b</p>\n</body>';
  const source = new Source(html);
  const [body, h1, div, p] = ['<body', '<h1', '<div', '<p>'].map((x) => html.indexOf(x));
  expect(after(html, source.insertAt({ into: body, before: h1 }, 'text'))).toBe(html.replace('<h1>', '<p>New text</p>\n  <h1>'));
  expect(after(html, source.insertAt({ into: body, before: null }, 'line'))).toBe(html.replace('b</p>', 'b</p>\n  <hr>'));
  expect(after(html, source.insertAt({ into: div, before: null }, 'heading'))).toBe(html.replace('<div>', '<div><h2>New heading</h2>'));
  expect(source.insertAt({ into: p, before: null }, 'text')).toBeNull();
  expect(source.insertAt({ into: 999, before: null }, 'text')).toBeNull();
  // Every kind works everywhere, and is what is selected then.
  const kinds = { heading: 'h2', text: 'p', points: 'ul', link: 'a', image: 'img', line: 'hr', box: 'div', columns: 'div', button: 'button', input: 'input', email: 'input', password: 'input', code: 'input', long: 'textarea', choice: 'fieldset', checkbox: 'input', list: 'select' } as const;
  for (const [what, tag] of Object.entries(kinds)) {
    for (const [into, before] of [[body, h1], [body, null], [div, null]]) {
      const change = source.insertAt({ into: into!, before }, what as keyof typeof kinds);
      const now = after(html, change)!;
      expect(elements(now).found.find((f) => f.at === change!.at)?.e.tagName, what).toBe(tag);
      expect(after(now, several(new Source(now), [change!.at!], (s, at) => s.remove(at))), what).not.toBeNull();
    }
  }
  expect(after('<p>a</p>', new Source('<p>a</p>').insertAt({ into: null, before: 0 }, 'line'))).toBe('<hr><p>a</p>');
  expect(after('', new Source('').insertAt({ into: null, before: null }, 'line'))).toBe('<hr>');
});

test('several elements are changed as one', () => {
  const html = '<body>\n<p>a</p>\n<p>b</p>\n<p>c</p>\n<div><i>d</i></div>\n</body>';
  const [a, b, c, div, i] = ['<p>a', '<p>b', '<p>c', '<div', '<i>'].map((x) => html.indexOf(x));
  const all = (places: number[], act: (s: Source, at: number) => Change | null) => after(html, several(new Source(html), places, act));
  expect(all([c, a], (s, at) => s.setStyle(at, 'color', 'red'))).toBe(html.replace('<p>a', '<p style="color: red">a').replace('<p>c', '<p style="color: red">c'));
  expect(all([a, b, c], (s, at) => s.remove(at))).toBe('<body>\n\n\n\n<div><i>d</i></div>\n</body>');
  expect(all([a, b], (s, at) => s.copy(at))).toBe(html.replace('<p>a</p>', '<p>a</p>\n<p>a</p>').replace('<p>b</p>', '<p>b</p>\n<p>b</p>'));
  // What stands in another selected one goes with it.
  expect(all([div, i], (s, at) => s.remove(at))).toBe('<body>\n<p>a</p>\n<p>b</p>\n<p>c</p>\n\n</body>');
  // They keep their order, wherever they were.
  const change = several(new Source(html), [c, a], (s, at, _, now) => s.moveTo(at, { into: now(div), before: now(i) }))!;
  expect(after(html, change)).toBe('<body>\n<p>b</p>\n<div><p>a</p><p>c</p><i>d</i></div>\n</body>');
  expect(change.all.map((at) => after(html, change)!.slice(at, at + 4))).toEqual(['<p>a', '<p>c']);
  // All of them or none.
  expect(several(new Source(html), [a, 0], (s, at) => s.remove(at))).toBeNull();
  expect(several(new Source(html), [], (s, at) => s.remove(at))).toBeNull();

  const boxed = new Source(html).wrap([c, b])!;
  expect(after(html, boxed)).toBe('<body>\n<p>a</p>\n<div>\n<p>b</p>\n<p>c</p>\n</div>\n<div><i>d</i></div>\n</body>');
  expect(after(html, boxed)!.slice(boxed.at!, boxed.at! + 8)).toBe('<div>\n<p');
  expect(new Source(html).wrap([a, c])).toBeNull();
  expect(new Source(html).wrap([a, i])).toBeNull();
  expect(new Source(html).wrap([0])).toBeNull();
  expect(new Source('<ul><li>a</ul>').wrap([4])).toBeNull();
  // And out of it again.
  const box = after(html, boxed)!;
  expect(after(box, new Source(box).unwrap(boxed.at!))).toBe('<body>\n<p>a</p>\n\n<p>b</p>\n<p>c</p>\n\n<div><i>d</i></div>\n</body>');
  expect(new Source(html).unwrap(a)).toBeNull();
});

test('several elements get the same look, whatever some of them have', () => {
  const html = '<p>1</p><p style="text-align: center">2</p><p>3</p>';
  const places = [0, 8, html.lastIndexOf('<p')];
  const centre = several(new Source(html), places, same((s, at) => s.setStyle(at, 'text-align', 'center')))!;
  expect(after(html, centre)).toBe('<p style="text-align: center">1</p><p style="text-align: center">2</p><p style="text-align: center">3</p>');
  expect(after(html, several(new Source(html), places, same((s, at) => s.setStyle(at, 'text-align', null))))).toBe('<p>1</p><p>2</p><p>3</p>');
});

test('elements in tables without all of their tags move, too', () => {
  const html = '<table><tr><td>a<tr><td>b</table>';
  const [a, b] = [html.indexOf('<tr>'), html.lastIndexOf('<tr>')];
  // What is around the rows has no tag in the text.
  expect(after(html, new Source(html).moveTo(b, { into: null, beside: a, before: a }))).toBe('<table><tr><td>b<tr><td>a</table>');
  expect(after(html, new Source(html).moveTo(a, { into: null, beside: b, before: null }))).toBe('<table><tr><td>b<tr><td>a</table>');
  expect(new Source(html).moveTo(a, { into: null, before: null })).toBeNull();
});

test('several changes of one element are one', () => {
  const html = '<p>a</p><img src="a.png" width="10">';
  const at = html.indexOf('<img');
  const change = chain(new Source(html), at, [(s, at) => s.setStyles(at, { width: '20px', height: 'auto', color: null }), (s, at) => s.setAttribute(at, 'width', '20')]);
  expect(after(html, change)).toBe('<p>a</p><img src="a.png" width="20" style="width: 20px; height: auto">');
  expect(chain(new Source(html), at, [(s, at) => s.setAttribute(at, 'alt', 'x'), (s, at) => s.setText(at, 'x')])).toBeNull();
});

test('what was copied can be put on any page', () => {
  const from = '<ul>\n<li id="a">One <input name="n"><li>Two</ul>';
  const li = { tag: 'li', html: new Source(from).textOf(from.indexOf('<li'))! };
  expect(li.html).toBe('<li id="a">One <input name="n"></li>');
  const put = (html: string, at: number, what = li) => after(html, chain(new Source(html), at, [(s, at) => s.paste(at, what.tag, what.html), (s, at) => s.ownNames(at)]));
  expect(put('<ul><li>x</li></ul>', 4)).toBe('<ul><li>x</li><li id="a">One <input name="n"></li></ul>');
  // Its names become others only where they are taken.
  expect(put('<ul><li id="a">x</li></ul><input name="b">', 4)).toBe('<ul><li id="a">x</li><li id="a-2">One <input name="n"></li></ul><input name="b">');
  expect(put('<ul><li>x</li></ul><input name="n">', 4)).toContain('<li id="a">One <input name="n-2"></li>');
  expect(put('<ul><li>x <b>y</b></li></ul>', 10)).toContain('</li><li id="a">');
  expect(put('<p>x</p>', 0)).toBeNull();
  expect(put('<p>x</p>', 0, { tag: 'p', html: '<p>y</p>' })).toBe('<p>x</p><p>y</p>');
  expect(put('<p>x</p>', -1, { tag: 'p', html: '<p>y</p>' })).toBe('<p>x</p><p>y</p>');
});

test('a copied question has answers of its own', () => {
  const question = '<fieldset><legend>VPN?</legend><label><input type="radio" name="vpn" value="y">Yes</label><label><input type="radio" name="vpn" value="n">No</label></fieldset>';
  const html = `<form>${question}</form>`;
  const source = new Source(html);
  const now = after(html, chain(new Source(html), 6, [(s, at) => s.paste(at, 'fieldset', source.textOf(6)!), (s, at) => s.ownNames(at)]))!;
  expect(now).toBe(`<form>${question}${question.replaceAll('name="vpn"', 'name="vpn-2"')}</form>`);
  // One more answer belongs to its question.
  const answer = html.indexOf('<label>');
  const more = after(html, chain(new Source(html), answer, [(s, at) => s.paste(at, 'label', source.textOf(answer)!), (s, at) => s.ownNames(at)]))!;
  expect(more.match(/name="vpn"/g)).toHaveLength(3);
  // A question without its answers, or the other way round, is no question.
  expect(source.wrap([html.indexOf('<legend>')])).toBeNull();
});

test('the layers are what people see on the page', () => {
  const html = '<html><head><title>T</title><style>p{}</style></head><body>\n<h1>Sign in</h1><form><label>User <input name="user"></label><img alt="Logo"><script>x</script></form><br></body></html>';
  expect(new Source(html).layers().map((x) => [x.depth, x.tag, x.inside, x.text])).toEqual([
    [0, 'h1', 0, 'Sign in'],
    [0, 'form', 2, ''],
    [1, 'label', 1, 'User'],
    [2, 'input', 0, 'user'],
    [1, 'img', 0, 'Logo'],
  ]);
  expect(new Source(MESSY['only text']).layers()).toEqual([]);
  expect(new Source('<p>  a\n b </p>').layers()[0]).toMatchObject({ at: 0, text: 'a b' });
  const many = new Source(`<body>${'<div>'.repeat(8000)}x`).layers();
  expect(many.length).toBe(8000);
  expect(many.at(-1)!.depth).toBe(7999);
});

test('working on the page stays quick on a large one', () => {
  const html = `<body>${'<div class="row"><p>Text and <b>more</b> text</p><input name="n" value="1"></div>\n'.repeat(9000)}</body>`;
  const source = new Source(html);
  const at = source.around(html.length / 2)!.path[1].at;
  const p = source.find(at)!.inside!;
  const before = performance.now();
  source.layers();
  expect(after(html, source.type(p, [['New']]))).not.toBeNull();
  expect(after(html, source.moveTo(at, { into: 0, before: 6 }))).not.toBeNull();
  expect(performance.now() - before).toBeLessThan(3000);
});
