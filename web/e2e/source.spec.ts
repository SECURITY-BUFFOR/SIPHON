// Changes to single elements of a page. This runs without a browser.
import { expect, test } from '@playwright/test';
import { serialize } from 'parse5';
import { apply, Source, type Change } from '../app/src/editor/source';
import { written } from '../app/src/util/files';
import { elements, everywhere, inside, MESSY, read, words, type Element } from './pages';

const at = (html: string, place: number) => elements(html).found.find((f) => f.at === place)?.e;
const strange = `"It's" <b>1 & 2</b> &lt; {{first_name}} > żółć 😀`;

test('every element is found with what it is', () => {
  let count = 0;
  everywhere((html, { at, e }, source, name) => {
    const found = source.find(at);
    expect(found?.tag, name).toBe(e.tagName);
    expect(Object.values(found!.attributes), name).toEqual(e.attrs.map((a) => a.value));
    expect(found!.path.at(-1), name).toEqual({ at, tag: e.tagName });
    count++;
  });
  expect(count).toBeGreaterThan(200);
  const html = '<form><p>Name: <input name=a> <small>x</small></p></form>';
  const source = new Source(html);
  const input = source.around(html.indexOf('name=a'));
  expect(input).toMatchObject({ tag: 'input', attributes: { name: 'a' }, texts: [], before: null, after: html.indexOf('<small'), inside: null });
  expect(input!.path.map((p) => p.tag)).toEqual(['form', 'p', 'input']);
  expect(source.find(6)).toMatchObject({ tag: 'p', texts: ['Name:'], inside: html.indexOf('<input') });
  expect(source.around(0)?.tag).toBe('form');
  expect(source.find(3)).toBeNull();
  expect(new Source('').around(0)).toBeNull();
});

test('a change touches only its element', () => {
  everywhere((html, { at, end, e }, source, name) => {
    source.find(at)!.texts.forEach((_, part) => inside(source.setText(at, 'New', part), at, end, name));
    for (const attribute of ['title', 'required', 'class', ...e.attrs.map((a) => a.name)]) {
      const tag = html.slice(at).search(/>/) + at + 1;
      for (const value of ['new', '', null]) inside(source.setAttribute(at, attribute, value), at, Math.max(tag, end), `${name}, ${attribute}`);
    }
    inside(source.setStyle(at, 'color', 'blue'), at, end, name);
    const copy = source.copy(at);
    for (const edit of copy?.edits ?? []) expect([edit.from, edit.to], name).toEqual([end, end]);
    inside(source.remove(at), at, end, name);
    // Two neighbours change places, and what is between them stays.
    for (const by of [-1, 1] as const) {
      const other = elements(html).found.find((f) => f.at === source.find(at)![by < 0 ? 'before' : 'after']);
      const change = source.move(at, by);
      if (!other) expect(change, name).toBeNull();
      else inside(change, Math.min(at, other.at), Math.max(end, other.end), name);
    }
  });
});

test('a changed page is read as meant', () => {
  const done: Record<string, number> = {};
  const does = (what: string, change: Change | null) => {
    if (change) done[what] = (done[what] ?? 0) + 1;
    return change;
  };
  everywhere((html, { at: place, e }, source, name) => {
    const found = source.find(place)!;
    // Texts. Everything but this text is the same.
    found.texts.forEach((_, part) => {
      const marked = (text: string) => does('text', source.setText(place, text, part));
      const one = marked('MARK');
      expect(one, name).not.toBeNull();
      const two = marked(strange)!;
      const [first, second] = [apply(html, one!.edits), apply(html, two.edits)];
      expect(new Source(second).find(place)!.texts[part], name).toBe(strange);
      const escaped = strange.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
      expect(read(first).replace('MARK', words(escaped)), name).toBe(read(second));
      if (found.texts[part]) expect(source.setText(place, found.texts[part], part), `${name}: nothing to do`).toBeNull();
    });
    // Attributes. All others are the same.
    for (const attribute of new Set(['title', ...e.attrs.filter((a) => !a.prefix).map((a) => a.name)])) {
      const others = (x: Element) => x.attrs.filter((a) => a.name !== attribute).map((a) => [a.name, a.value]);
      const value = (x: Element) => x.attrs.find((a) => a.name === attribute)?.value ?? null;
      for (const wanted of [strange, '', null]) {
        const change = source.setAttribute(place, attribute, wanted);
        if (value(e) === wanted) expect(change, name).toBeNull();
        const now = at(apply(html, change?.edits ?? []), place)!;
        expect([value(now), others(now)], `${name}: ${attribute}`).toEqual([wanted, others(e)]);
      }
    }
    // Places.
    const siblings = (x: Element) => x.parentNode!.childNodes.filter((c): c is Element => 'tagName' in c);
    const removed = does('remove', source.remove(place));
    if (removed) {
      const { doc, found: all } = elements(html);
      const gone = all.find((f) => f.at === place)!.e;
      gone.parentNode!.childNodes.splice(gone.parentNode!.childNodes.indexOf(gone), 1);
      expect(read(apply(html, removed.edits)), name).toBe(words(serialize(doc, { scriptingEnabled: false })));
    }
    for (const by of [-1, 1] as const) {
      const moved = does('move', source.move(place, by));
      if (!moved) continue;
      const now = apply(html, moved.edits);
      const list = siblings(e).filter((x) => x.sourceCodeLocation?.startTag);
      const number = list.indexOf(e);
      const outer = (x: Element) => words(serialize({ nodeName: '#document-fragment', childNodes: [x] } as never));
      const other = at(now, moved.at!)!;
      expect(outer(other), name).toBe(outer(e));
      const after = siblings(other).filter((x) => x.sourceCodeLocation?.startTag);
      expect(after.indexOf(other), name).toBe(number + by);
      expect(after.map(outer).sort(), name).toEqual(list.map(outer).sort());
      // There and back again.
      const back = new Source(now).move(moved.at!, by === 1 ? -1 : 1);
      expect(read(apply(now, back?.edits ?? [])), `${name}: and back`).toBe(read(html));
    }
    const copied = does('copy', source.copy(place));
    if (copied) {
      const now = apply(html, copied.edits);
      expect(at(now, copied.at!)?.tagName, name).toBe(e.tagName);
      const removed = new Source(now).remove(copied.at!);
      expect(read(apply(now, removed!.edits)), name).toBe(read(html));
    }
    for (const what of ['text', 'link', 'image', 'button', 'input', 'choice', 'checkbox', 'list'] as const) {
      const added = does('insert', source.insert(place, what));
      if (!added) continue;
      const now = apply(html, added.edits);
      const tag = { text: 'p', link: 'a', image: 'img', button: 'button', input: 'input', choice: 'fieldset', checkbox: 'input', list: 'select' }[what];
      expect(at(now, added.at!)?.tagName, `${name}: ${what}`).toBe(tag);
      expect(elements(now).found.length, `${name}: ${what}`).toBeGreaterThan(elements(html).found.length);
    }
  });
  // It says no only where the text is too crossed to be sure.
  expect(done.remove).toBeGreaterThan(170);
  expect(done.copy).toBeGreaterThan(170);
  expect(done.move).toBeGreaterThan(200);
  expect(done.insert).toBeGreaterThan(1200);
});

test('styles are changed one by one', () => {
  const style = (before: string, property: string, value: string | null) => {
    const html = `<p style="${before}">x</p>`;
    const change = new Source(html).setStyle(0, property, value);
    return change?.edits.length ? (at(apply(html, change.edits), 0)!.attrs.find((a) => a.name === 'style')?.value ?? null) : 'same';
  };
  expect(style('color: red; margin: 0', 'color', 'blue')).toBe('color: blue; margin: 0');
  expect(style('margin: 0', 'color', 'blue')).toBe('margin: 0; color: blue');
  expect(style('margin: 0;', 'color', 'blue')).toBe('margin: 0; color: blue;');
  expect(style('', 'color', 'blue')).toBe('color: blue');
  expect(style('color: red', 'color', null)).toBeNull();
  expect(style('color: red; margin: 0', 'color', null)).toBe('margin: 0');
  expect(style('margin: 0', 'color', null)).toBe('same');
  expect(style('color: red', 'color', 'red')).toBe('same');
  expect(style("background: url('a;color:b.png'); COLOR: red !important", 'color', 'blue')).toBe("background: url('a;color:b.png'); COLOR: blue !important");
  expect(style('background-color: red', 'color', 'blue')).toBe('background-color: red; color: blue');
  // A value stays a value.
  expect(style('margin: 0', 'color', 'red; background: blue')).toBe('same');
  expect(style('margin: 0', 'color', '}"')).toBe('same');
  const plain = '<p>x</p>';
  expect(apply(plain, new Source(plain).setStyle(0, 'color', 'blue')!.edits)).toBe('<p style="color: blue">x</p>');
});

test('the text around a change stays as it is written', () => {
  const html = MESSY['lines and letters'];
  const source = new Source(html);
  const to = (text: string) => html.indexOf(text);
  const after = (change: Change | null) => apply(html, change!.edits);
  expect(after(source.setText(to('<P '), 'New'))).toBe(html.replace('Zażółć 😀', 'New'));
  expect(after(source.setAttribute(to('<IMG'), 'src', 'b.png'))).toBe(html.replace('SRC=a.png', 'SRC="b.png"'));
  expect(after(source.setAttribute(to('<IMG'), 'alt', null))).toBe(html.replace(' ALT="x"/>', ' />'));
  expect(after(source.setAttribute(to('<Body'), 'id', 'top'))).toBe(html.replace('CLASS=x>', 'CLASS=x id="top">'));
  expect(after(source.setAttribute(to('<Ul'), 'hidden', ''))).toBe(html.replace('<Ul>', '<Ul hidden>'));
  // A copy begins like its original, on a line of its own.
  expect(after(source.copy(to('<IMG')))).toBe(html.replace('<IMG SRC=a.png ALT="x"/>', '<IMG SRC=a.png ALT="x"/>\r\n\t<IMG SRC=a.png ALT="x"/>'));
  expect(after(source.insert(to('<IMG'), 'text'))).toContain('\r\n\t<p>New text</p>');
});

test('a copy gets names and ids of its own', () => {
  const html = '<form><div id="a"><label for="u">U</label><input id="u" name="user"><a href="#u">x</a><p aria-describedby="u z">y</p></div>\n'
    + '<fieldset><label><input type="radio" name="vpn" value="1">1</label><label><input type="radio" name="vpn" value="2">2</label></fieldset><i id="u-2"></i></form>';
  const source = new Source(html);
  const copied = (text: string) => {
    const change = source.copy(html.indexOf(text))!;
    const now = apply(html, change.edits);
    return now.slice(change.at!, now.indexOf(text === '<label><' ? '</label>' : text === '<fieldset' ? '</fieldset>' : '</div>', change.at!));
  };
  expect(copied('<div')).toBe('<div id="a-2"><label for="u-3">U</label><input id="u-3" name="user-2"><a href="#u-3">x</a><p aria-describedby="u-3 z">y</p>');
  // One more answer to the same question, but a question of its own.
  expect(copied('<label><')).toBe('<label><input type="radio" name="vpn" value="1">1');
  expect(copied('<fieldset')).toBe('<fieldset><label><input type="radio" name="vpn-2" value="1">1</label><label><input type="radio" name="vpn-2" value="2">2</label>');
});

test('new elements go where they work', () => {
  const put = (html: string, after: string, what: 'text' | 'input') => {
    const change = new Source(html).insert(html.indexOf(after), what);
    return apply(html, change!.edits);
  };
  const p = '<p>New text</p>';
  expect(put('<form><p>a <b>c</b></p>\n</form>', '<b', 'text')).toBe(`<form><p>a <b>c</b></p>${p}\n</form>`);
  expect(put('<ul><li>a</li></ul><i>x</i>', '<li', 'text')).toBe(`<ul><li>a</li></ul>${p}<i>x</i>`);
  // A form and the page itself take it in.
  expect(put('<body><form>\n <input name="field">\n</form></body>', '<form', 'input')).toBe(
    '<body><form>\n <input name="field">\n <div><label for="field-2">New field</label> <input type="text" id="field-2" name="field-2"></div>\n</form></body>',
  );
  expect(put('<body>\n</body>', '<body', 'text')).toContain(p);
  expect(put('<p>one<div>two</div>', '<p', 'text')).toBe(`<p>one${p}<div>two</div>`);
});

test('elements are found by what they are', () => {
  const html = '<html><head><title>T</title></head><body><style>p{}</style>\n<script>x</script><p>a</p><input name="b"><a name="c">d</a></body></html>';
  expect(new Source(html).first()?.at).toBe(html.indexOf('<p>'));
  expect(new Source('<title>T</title>text<b>x</b>').first()?.tag).toBe('b');
  expect(new Source('text').first()).toBeNull();
  expect(new Source(html).control('b')?.tag).toBe('input');
  expect(new Source(html).control('c')).toBeNull();
});

test('a field gets another name everywhere', () => {
  const html = '<input type=radio name=vpn value=1> <a name="vpn">x</a> <input type="radio" NAME="vpn" value="2"><input name="other">';
  const second = html.lastIndexOf('<input type');
  const change = new Source(html).rename(second, 'a "b"')!;
  const now = apply(html, change.edits);
  expect(now).toBe('<input type=radio name="a &quot;b&quot;" value=1> <a name="vpn">x</a> <input type="radio" NAME="a &quot;b&quot;" value="2"><input name="other">');
  expect(now.slice(change.at!)).toMatch(/^<input type="radio" NAME/);
  expect(new Source(html).rename(second, 'vpn')).toBeNull();
  expect(new Source(html).rename(second, '')).toBeNull();
  // An input without a name gets one.
  expect(apply('<input><input>', new Source('<input><input>').rename(7, 'x')!.edits)).toBe('<input><input name="x">');
  // Somebody who selects nothing adds to the end of the page.
  expect(apply('<body><p>a</p></body>', new Source('<body><p>a</p></body>').insert(-1, 'text')!.edits)).toBe('<body><p>a</p><p>New text</p></body>');
  expect(apply('', new Source('').insert(-1, 'text')!.edits)).toBe('<p>New text</p>');
});

test('a page with very many elements inside each other can be changed', () => {
  const html = `<body>${'<div>'.repeat(8000)}<p>One</p><p>Two</p>${'</div>'.repeat(8000)}<h1>End</h1></body>`;
  const source = new Source(html);
  const one = html.indexOf('<p>');
  expect(source.find(one)?.texts).toEqual(['One']);
  const now = (change: Change | null) => apply(html, change!.edits).replace(/(<\/?div>)+/g, '|');
  expect(now(source.setText(one, 'New'))).toBe('<body>|<p>New</p><p>Two</p>|<h1>End</h1></body>');
  expect(now(source.copy(one))).toBe('<body>|<p>One</p><p>One</p><p>Two</p>|<h1>End</h1></body>');
  expect(now(source.move(one, 1))).toBe('<body>|<p>Two</p><p>One</p>|<h1>End</h1></body>');
  expect(now(source.remove(one))).toBe('<body>|<p>Two</p>|<h1>End</h1></body>');
  expect(now(source.insert(html.indexOf('<h1>'), 'text'))).toBe('<body>|<p>One</p><p>Two</p>|<h1>End</h1><p>New text</p></body>');
});

test('a large page stays quick', () => {
  const html = `<body>${'<div class="row"><p>Text and <b>more</b> text</p><input name="n" value="1"></div>\n'.repeat(9000)}</body>`;
  const before = performance.now();
  const source = new Source(html);
  source.around(html.length / 2);
  source.setText(source.around(html.length / 2)!.at, 'New');
  expect(performance.now() - before).toBeLessThan(2000);
});

const READY = ['header', 'card', 'three', 'question', 'scale', 'contact', 'signin', 'sentcode', 'notice', 'footer'] as const;
const MAILED = ['mailheader', 'mailbutton', 'mailcolumns', 'mailnotice', 'signature', 'mailfooter'] as const;
const all = (e: Element) => [e, ...elements(serialize({ nodeName: '#document-fragment', childNodes: [e] } as never)).found.map((f) => f.e).slice(1)];
const attribute = (e: Element, name: string) => e.attrs.find((a) => a.name === name)?.value;
const above = (e: Element | undefined): string[] => (e && 'tagName' in e ? [e.tagName, ...above(e.parentNode as Element)] : []);

test('ready-made parts stand everywhere as they were made, or nowhere', () => {
  const count: Record<string, number> = {};
  everywhere((html, { at: place }, source, name) => {
    for (const what of [...READY, ...MAILED]) {
      const change = source.insert(place, what);
      if (!change) continue;
      count[what] = (count[what] ?? 0) + 1;
      const [now, about] = [apply(html, change.edits), `${name}: ${what}`];
      const made = at(now, change.at!)!;
      expect(made.tagName, about).not.toBe('p');
      const own = all(made);
      const others = elements(now).found.map((f) => f.e);
      // Nothing in it is called like something else.
      for (const e of own) {
        const [id, called] = [attribute(e, 'id'), attribute(e, 'name')];
        if (id) expect(others.filter((x) => attribute(x, 'id') === id).length, `${about}: ${id}`).toBe(1);
        if (called) expect(others.filter((x) => attribute(x, 'name') === called).length, `${about}: ${called}`).toBe(own.filter((x) => attribute(x, 'name') === called).length);
        if (e.tagName === 'label' && attribute(e, 'for')) expect(own.some((x) => attribute(x, 'id') === attribute(e, 'for')), about).toBe(true);
      }
      // What people fill in stands in exactly one form that can be sent.
      const forms = own.filter((e) => e.tagName === 'form').length + above(made.parentNode as Element).filter((t) => t === 'form').length;
      const asks = own.some((e) => ['input', 'textarea'].includes(e.tagName));
      expect(forms, about).toBeLessThan(2);
      if (asks && forms) expect(others.some((e) => e.tagName === 'button' || attribute(e, 'type') === 'submit'), about).toBe(true);
      expect(read(apply(now, new Source(now).remove(change.at!)!.edits)), about).toBe(read(html));
    }
  });
  for (const what of [...READY, ...MAILED]) expect(count[what], what).toBeGreaterThan(150);
});

test('ready-made parts take on what is around them', () => {
  const put = (html: string, after: string, what: (typeof READY | typeof MAILED)[number]) => apply(html, new Source(html).insert(html.indexOf(after), what)!.edits);
  // A form only where there is none, and one button for each.
  const bare = put('<body><p>a</p></body>', '<p', 'signin');
  expect(bare.match(/<form method="post"/g)).toHaveLength(1);
  expect(bare.match(/<button/g)).toHaveLength(1);
  const within = put('<body><form><p>a</p><button>Go</button></form></body>', '<p', 'question');
  expect(within.match(/<form/g)).toHaveLength(1);
  expect(within.match(/<button/g)).toHaveLength(1);
  expect(put('<body><form><p>a</p></form></body>', '<p', 'question')).toMatch(/<\/fieldset>\s*<button type="submit"/);
  // Lines begin like those around them.
  expect(put('<body>\r\n\t<p>a</p>\r\n</body>', '<p', 'notice')).toMatch(/^<body>\r\n\t<p>a<\/p>\r\n\t<div style="[^"]*">\r\n\t<p style="[^"]*">.*<\/p>\r\n\t<\/div>\r\n<\/body>$/);
  // The place for "wrong password" is there once.
  expect(bare.match(/data-message/g)).toHaveLength(1);
  expect(put('<body><p data-message></p></body>', '<p', 'signin').match(/data-message/g)).toHaveLength(1);
  // What the page says about fields, labels and buttons counts.
  const looks = (html: string, tag: string) => [...html.matchAll(new RegExp(`<${tag}\\b[^>]*>`, 'g'))].map(([t]) => t.includes('style='));
  expect([looks(bare, 'input'), looks(bare, 'label'), looks(bare, 'button')]).toEqual([[true, true], [true, true], [true]]);
  const styled = put('<style>main input, .x > label:hover { a: b } button.big { a: b } inputs, label b { a: b }</style><p>a</p>', '<p>', 'signin');
  expect([looks(styled, 'input'), looks(styled, 'label'), looks(styled, 'button')]).toEqual([[false, false], [false, false], [false]]);
  expect(looks(put('<link rel="stylesheet" href="a.css"><p>a</p>', '<p', 'signin'), 'input')).toEqual([false, false]);
  expect(looks(put('<style>label b { a: b }</style><p>a</p>', '<p', 'signin'), 'label')).toEqual([true, true]);
  // An answer to choose is never as wide as a field.
  for (const what of ['question', 'scale'] as const) for (const [input] of put('<style>input { width: 100% }</style><p>a</p>', '<p', what).matchAll(/<input[^>]*>/g)) expect(input).toContain('width: auto');
});

test('questions go into a selected form, and whole parts behind it', () => {
  const html = '<body><form>\n<p>a</p>\n<div><button>Go</button></div></form><i>x</i></body>';
  const put = (what: (typeof READY)[number] | 'input' | 'text' | 'button', page = html) => apply(page, new Source(page).insert(page.indexOf('<form'), what)!.edits);
  for (const what of ['question', 'scale', 'input', 'text'] as const) {
    // In front of the button, which stays the last one.
    const now = put(what);
    expect(now, what).toMatch(/<form>\n<p>a<\/p>\n<(p|div|fieldset)[\s\S]*\n<div><button>Go<\/button><\/div><\/form><i>/);
    expect(now.match(/<button/g), what).toHaveLength(1);
  }
  expect(put('button')).toContain('<div><button>Go</button></div>\n<button type="submit">Send</button></form>');
  expect(put('input', html.replace('<div><button>Go</button></div>', '<p>b</p>'))).toMatch(/<p>b<\/p>\n<div>.*<\/div><\/form>/);
  // What else is in the box of a button is no reason to stand in front of it.
  expect(put('text', html.replace('</button></div>', '</button> or not</div>'))).toContain('or not</div>\n<p>New text</p></form>');
  for (const what of ['header', 'card', 'three', 'contact', 'signin', 'sentcode', 'notice', 'footer'] as const) {
    expect(put(what), what).toMatch(/Go<\/button><\/div><\/form>\s*<(header|div|form|footer)/);
  }
  expect(put('contact').match(/<form/g)).toHaveLength(2);
});

test('parts of emails are tables that say themselves how they look', () => {
  const put = (html: string, after: string, what: (typeof MAILED)[number]) => apply(html, new Source(html).insert(html.indexOf(after), what)!.edits);
  const mail = '<body style="color: red; font-size: 9px"><table><tr><td style="font: 14px/1.4 \'Open Sans\', sans-serif; font-weight: bold; color: #123456"><p>a</p></td></tr></table></body>';
  for (const what of MAILED) {
    const now = put(mail, '<p', what);
    for (const [table] of now.slice(now.indexOf('</p>')).matchAll(/<table[^>]*>/g)) expect(table, what).toMatch(/role="presentation".* cellpadding="0" cellspacing="0"/);
    // Outlook takes nothing on from around a table.
    expect(now, what).toContain("font: 14px/1.4 'Open Sans', sans-serif; font-weight: bold; color: #123456");
    expect(now, what).not.toMatch(/flex|grid|<div|<header|<footer/);
    expect(put('<body><p>a</p></body>', '<p', what), what).toContain('font: 16px/1.5 Arial, sans-serif; color: #333333');
  }
  // On its own it is as wide as an email usually is, and in a cell as wide as that.
  expect(put('<body><p>a</p></body>', '<p', 'mailfooter')).toMatch(/<table role="presentation" align="center" width="100%"[^>]* style="max-width: 560px; margin: 0 auto"/);
  expect(put(mail, '<p', 'mailfooter')).not.toContain('max-width: 560px');
  expect(put(mail, '<p', 'mailbutton')).toContain('href="{{ link }}"');
  // Marks in fonts do not end the attribute.
  expect(put('<table><tr><td style=\'font-family: "A & B"\'><p>a</p></td></tr></table>', '<p', 'signature')).toContain('font-family: &quot;A &amp; B&quot;');
});

test('a page loads one more file', () => {
  const loaded = (html: string, path: string) => {
    const done = new Source(html).load(path);
    return done && apply(html, done.edits);
  };
  const html = '<!DOCTYPE html>\n<html><head><title>x</title>\n<style>p{}</style>\n</head>\n<body>\n<p>x</p>\n</body></html>\n';
  expect(loaded(html, 'css/a b.css')).toBe(html.replace('</style>', '</style>\n<link rel="stylesheet" href="css/a%20b.css">'));
  expect(loaded(html, 'js/ż"&.js')).toBe(html.replace('</body>', '<script src="js/%C5%BC%22%26.js"></script>\n</body>'));
  expect(loaded(html.replace('<style>p{}</style>\n', ''), 'a.css')).toBe(html.replace('<style>p{}</style>', '<link rel="stylesheet" href="a.css">'));
  // Whatever is left out, browsers put it into its place.
  expect(loaded('<p>x', 'a.js')).toBe('<p>x\n<script src="a.js"></script>');
  expect(loaded('', 'a.css')).toBe('<link rel="stylesheet" href="a.css">');
  for (const open of ['<p>x<!-- a', '<p>x<textarea>', '<script>x', '<title>x']) expect(loaded(open, 'a.js'), open).toBeNull();
  expect(loaded('<style>x', 'a.css')).toBeNull();
});

test('styles and scripts in the text of a page are found', () => {
  const html = '<!DOCTYPE html>\n<head><!-- <style>no</style> -->\n<style>\np {}\n</style>\n<STYLE media="print">a</STYLE><script src="js/a.js"></script>\n<style></style></head>\n<body><script type=module>\nif (1 < 2) document.write("<style>");\n</script>\n<!-- open <script>x';
  expect(written(html)).toEqual([
    { kind: 'styles', at: html.indexOf('<style>\np'), line: 3 },
    { kind: 'styles', at: html.indexOf('<STYLE'), line: 6 },
    { kind: 'script', at: html.indexOf('<script type'), line: 8 },
  ]);
  expect(written('')).toEqual([]);
  expect(written('<p>x</p>\r\n<script>y')).toEqual([{ kind: 'script', at: 10, line: 2 }]);
  // Also with much text, and while somebody types in it.
  for (const many of ['<style>', '<!--', '<script', '<style>a</style>\n', '<script>x</script><p>']) {
    const start = Date.now();
    written(many.repeat(2_000_000 / many.length));
    expect(Date.now() - start, many).toBeLessThan(400);
  }
});
