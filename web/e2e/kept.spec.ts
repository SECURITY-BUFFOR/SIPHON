// Blocks that somebody keeps, in a real browser but without a server: how they look at home and in another page.
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import type * as Editor from './keeping';

type Files = Record<string, string>;
let code = '';
test.beforeAll(async () => {
  const { build } = await import('vite');
  const entry = join(__dirname, 'keeping.ts');
  const [made] = [await build({ configFile: false, logLevel: 'error', build: { write: false, minify: false, lib: { entry, formats: ['iife'], name: 'Editor', fileName: 'editor' } } })].flat();
  if (!('output' in made)) throw new Error('There is no code.');
  code = made.output[0].code;
});

/** Where the element with this id begins. */
const at = (html: string, id: string) => html.lastIndexOf('<', html.indexOf(`id="${id}"`));
const pageOf = (css: string, body: string) => `<!DOCTYPE html>\n<html><head><style>\n${css}\n</style></head>\n<body>${body}</body></html>`;
async function ready(page: Page) {
  await page.goto('about:blank');
  await page.addScriptTag({ content: code });
}
/** Keeps the element `b` and puts it behind `here` in the other page. */
async function travel(page: Page, home: string, next: string, { files = {}, email = false }: { files?: Files; email?: boolean } = {}) {
  await ready(page);
  const done = await page.evaluate(
    ([home, from, next, to, files, email]) => {
      const { kept, used, Source } = (window as unknown as { Editor: typeof Editor }).Editor;
      const block = kept(home, files, from);
      const put = block && used(new Source(next), {}, block.html, { after: to }, email);
      if (!block || !put) return null;
      let html = '';
      let last = 0;
      for (const e of put.edits) {
        html += next.slice(last, e.from) + e.insert;
        last = e.to;
      }
      return { ...block, page: html + next.slice(last) };
    },
    [home, at(home, 'b'), next, at(next, 'here'), files, email] as const,
  );
  expect(done).not.toBeNull();
  return done!;
}
/** What a browser makes of all elements of the block. */
const looks = (page: Page, css: string[]) =>
  page.locator('[id^=b]').first().evaluate((b, css) => [b, ...b.querySelectorAll('*')].filter((e) => e.localName !== 'style').map((e) => `${e.localName}: ${css.map((name) => getComputedStyle(e).getPropertyValue(name)).join(' | ')}`), css);

type Case = {
  title: string;
  css?: string;
  block: string;
  next?: string;
  /** What has to be the same. */
  same: string[];
  /** What somebody does with it before that is compared. */
  act?: (page: Page) => Promise<unknown>;
  width?: number;
  files?: Files;
};
const NAVY = 'rgb(0, 0, 128)';
const cases: Case[] = [
  {
    title: 'spaces in the direction of the text stay, whatever the page says about its sides',
    css: '.c { padding-inline: 24px; margin: 5px 0 } .d { padding: 3px }',
    block: '<div id="b" class="c"><p class="d">Text</p></div>',
    next: '* { padding: 0; margin-block: 40px } p { padding-inline: 50px }',
    same: ['padding', 'margin'],
  },
  {
    title: 'a page that sets everything back does not do that to a block',
    css: '.btn { padding: 10px 24px; background: navy; color: white; border: 0 }',
    block: '<div id="b"><button class="btn">Go</button></div>',
    next: 'button { all: unset }',
    same: ['padding', 'background-color', 'color', 'display', 'cursor'],
  },
  {
    title: 'what attributes say about size and colour stays',
    block: `<div id="b"><img alt="" width="40" height="30" src="data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==">
      <svg width="20" height="10" fill="#00aa00"><path fill="#0a0" stroke-width="3" d="M0 0h9v9z"/><g><path d="M0 0h9v9z"/></g></svg>
      <table cellpadding="7"><tr><td width="80" bgcolor="eeeeee" valign="bottom">Cell</td></tr></table></div>`,
    next: 'img { max-width: 100%; height: auto; width: auto } svg { width: 1em; height: 1em } path { fill: red; stroke-width: 1px } td { padding: 0; width: auto; background: red; vertical-align: top }',
    same: ['width', 'height', 'fill', 'stroke-width', 'padding', 'background-color', 'vertical-align'],
  },
  {
    title: 'a drawing with styles of its own has its colours',
    block: '<div id="b"><svg width="20" height="20"><defs><style><![CDATA[.cls-1 { fill: #e30613 } .cls-2 { opacity: .5 }]]></style></defs><path class="cls-1" d="M0 0h9v9z"/><path class="cls-1 cls-2" d="M0 0h9v9z"/></svg></div>',
    same: ['fill', 'opacity'],
  },
  {
    title: 'what the block says about its texts counts for all in it',
    css: '.card { background: #003; color: #fff; font-size: 20px; text-align: center; line-height: 30px; visibility: visible }',
    block: '<div id="b" class="card"><h2>Title</h2><p>Text <b>bold</b> <a href="#x">link</a></p></div>',
    next: 'p { color: #333; font-size: 11px; text-align: right; line-height: 1 } h2 { font-size: 50px; color: red } a { color: #333 } b { color: red }',
    same: ['color', 'font-size', 'text-align', 'line-height'],
  },
  {
    title: 'under the mouse the same rule counts as at home',
    css: '.card:hover .btn { background: #eee } .card .btn:hover { background: navy }',
    block: '<div id="b" class="card"><button class="btn">Go</button></div>',
    same: ['background-color'],
    act: (page) => page.locator('button').hover(),
  },
  {
    title: 'a rule for phones counts more than one for the mouse when it did at home',
    css: '.c:hover { padding: 9px } @media (max-width: 600px) { #b { padding: 3px } }',
    block: '<div id="b" class="c">Text</div>',
    same: ['padding'],
    act: (page) => page.locator('[id^=b]').hover(),
    width: 400,
  },
  {
    title: 'a label that makes room for what was typed',
    css: 'label { top: 9px; position: relative } input:focus + label, input:not(:placeholder-shown) + label { top: -8px }',
    block: '<div id="b"><input placeholder=" "><label>Name</label></div>',
    same: ['top'],
    act: async (page) => {
      await page.locator('input').fill('typed');
      await page.locator('input').blur();
    },
  },
  {
    title: 'one rule for several states',
    css: 'a:is(:hover, :focus) { color: navy } a:not(:hover):not(:focus) { padding: 2px }',
    block: '<div id="b"><a href="#x">Link</a></div>',
    same: ['color', 'padding'],
    act: (page) => page.locator('a').focus(),
  },
  {
    title: 'a tick that is drawn inside something beside the field',
    css: '.i { opacity: 0 } input:checked ~ span .i { opacity: 1 } .all:has(input:checked) { padding: 5px }',
    block: '<div id="b" class="all"><label><input type="checkbox"><b>x</b><span><i class="i">v</i></span></label><label><input type="checkbox"><span><i class="i">v</i></span></label></div>',
    same: ['opacity', 'padding'],
    act: (page) => page.locator('input').first().check(),
  },
  {
    title: 'the mouse over one of several boxes in each other',
    css: '.box:hover p { color: navy }',
    block: '<div id="b" class="box" style="padding: 20px"><div class="box"><p>Text</p></div></div>',
    same: ['color'],
    act: (page) => page.locator('[id^=b]').hover({ position: { x: 3, y: 3 } }),
  },
  {
    title: 'variables that change under the mouse',
    css: '.btn { --bg: red; background: var(--bg) } .btn:hover { --bg: navy } .card:hover { --line: 3px } .btn { border: var(--line, 1px) solid }',
    block: '<div id="b" class="card"><button class="btn">Go</button></div>',
    same: ['background-color', 'border-top-width'],
    act: (page) => page.locator('button').hover(),
  },
  {
    title: 'variables that are only there under the mouse',
    css: '.btn { background: red } .btn:hover { --bg: navy; background: var(--bg) }',
    block: '<div id="b"><button class="btn">Go</button></div>',
    same: ['background-color'],
    act: (page) => page.locator('button').hover(),
  },
  {
    title: 'variables that change on phones',
    css: ':root { --pad: 30px; --all: calc(var(--pad) * 2) } .c { padding: var(--all) } @media (max-width: 600px) { :root { --pad: 8px } }',
    block: '<div id="b" class="c">Text</div>',
    same: ['padding'],
    width: 400,
  },
  {
    title: 'variables with a value that was agreed on',
    css: '@property --style { syntax: "*"; inherits: false; initial-value: solid } .c { border-width: 2px; border-style: var(--style) }',
    block: '<div id="b" class="c">Text</div>',
    same: ['border-top-style', 'border-top-width'],
  },
  {
    title: 'a variable that is nowhere takes the older value with it',
    css: '.a { padding: 30px } .a.b { padding: var(--none) }',
    block: '<div id="b" class="a b">Text</div>',
    same: ['padding'],
  },
  {
    title: 'sizes that follow the size of the page',
    css: 'html { font-size: 62.5% } .card { padding: 2rem calc(1rem + 1px); width: 30rem; margin: -.5rem } .card::before { content: "2rem" }',
    block: '<div id="b" class="card">Text</div>',
    same: ['padding', 'width', 'margin'],
  },
  {
    title: 'the mouse does with a block what it did at home',
    css: '.c { padding: 4px }',
    block: '<div id="b" class="c"><p>Text</p></div>',
    next: 'p:hover { border: 1px solid red; padding: 30px }',
    same: ['border-top-width', 'padding'],
    act: (page) => page.locator('[id^=b] p').hover(),
  },
];
for (const { title, css = '', block, next = '', same, act, width = 1280, files } of cases) {
  test(title, async ({ page }) => {
    const home = pageOf(css, `<main>${block}</main>`);
    const done = await travel(page, home, pageOf(next, '<p id="here">Here</p>'), { files });
    const seen: string[][] = [];
    await page.setViewportSize({ width, height: 700 });
    for (const html of [home, done.page]) {
      await page.goto('about:blank');
      await page.setContent(html);
      await page.mouse.move(1, 690);
      await act?.(page);
      seen.push(await looks(page, same));
    }
    expect(seen[1]).toEqual(seen[0]);
    expect(done.lost).toEqual([]);
    expect(done.html).not.toMatch(/var\(|\drem\b.*:/);
  });
}

test('fonts and the colour of texts come from the page where the block says nothing', async ({ page }) => {
  const { page: html } = await travel(page, pageOf('.c { padding: 4px } h2 { color: navy }', '<div id="b" class="c"><h2>Title</h2><p>Text</p></div>'), pageOf('p, h2 { font-family: Courier; color: rgb(1, 2, 3) }', '<p id="here">Here</p>'));
  await page.setContent(html);
  await expect(page.locator('[id^=b] p')).toHaveCSS('color', 'rgb(1, 2, 3)');
  await expect(page.locator('[id^=b] p')).toHaveCSS('font-family', 'Courier');
  await expect(page.locator('h2')).toHaveCSS('color', NAVY);
  await expect(page.locator('h2')).toHaveCSS('font-family', 'Courier');
});

test('a drawing in a block changes nothing on the page, and has what belongs to it', async ({ page }) => {
  const drawing = (id: string, colour: string) => `<svg id="${id}" width="20" height="20"><style>.cls-1 { stroke: ${colour} }</style><defs><linearGradient id="a"><stop stop-color="${colour}"/></linearGradient></defs><path class="cls-1" fill="url(#a)" style="clip-path: url('#a')" d="M0 0h9v9z"/><use xlink:href="#a"/></svg>`;
  const next = pageOf('', `<p id="here">Here</p>${drawing('old', 'red')}`);
  const done = await travel(page, pageOf('', drawing('b', 'navy')), next);
  await page.setContent(done.page);
  await expect(page.locator('#old path')).toHaveCSS('stroke', 'rgb(255, 0, 0)');
  const path = page.locator('#b path');
  await expect(path).toHaveCSS('stroke', NAVY);
  await expect(page.locator('#b linearGradient')).toHaveAttribute('id', 'a-2');
  await expect(path).toHaveAttribute('fill', 'url(#a-2)');
  await expect(path).toHaveCSS('clip-path', 'url("#a-2")');
  await expect(page.locator('#b use')).toHaveAttribute('xlink:href', '#a-2');
  await expect(page.locator('style')).toHaveCount(2);
});

test('a block says what could not come along', async ({ page }) => {
  const css = `.card:has(.on:checked) { padding: 1px }
@container (width > 1px) { .card { padding: 2px } }
.card { margin: 3px; h2 { color: red } }
.card:hover input:checked + b { color: red }
.other:has(.on:checked) { padding: 1px }
main:hover .card { padding: 5px }`;
  const { html, lost } = await travel(page, pageOf(css, '<main><div id="b" class="card"><h2>Title</h2><input type="checkbox" class="on"><b>On</b></div></main>'), pageOf('', '<p id="here">Here</p>'));
  expect(lost).toEqual(['.card:has(.on:checked)', '.card', '.card:hover input:checked + b']);
  expect(html).toContain('margin: 3px');
});

test('the logo of a company stays in a block, and emails get no words that mail programs do not know', async ({ page }) => {
  const home = pageOf('.logo { background: url({{ company.logo }}) no-repeat } #b.logo { background-size: contain }', '<div id="b" class="logo">Text</div>');
  const { html } = await travel(page, home, pageOf('', '<p id="here">Here</p>'));
  expect(html).toContain('background: url({{ company.logo }}) no-repeat; background-size: contain');
  const { page: email } = await travel(page, home, pageOf('div { margin: 9px }', '<p id="here">Here</p>'), { email: true });
  expect(email).not.toContain('revert');
});

test('a block that would be far too large is refused before the browser stands still', async ({ page }) => {
  await ready(page);
  const home = pageOf('tr:hover ~ tr { color: red }', `<table id="b">${'<tr><td>Row</td></tr>'.repeat(3000)}</table>`);
  const said = await page.evaluate(([html, from]) => {
    const start = performance.now();
    try {
      (window as unknown as { Editor: typeof Editor }).Editor.kept(html, {}, from);
      return 'kept';
    } catch (e) {
      return performance.now() - start < 3000 ? String(e) : 'slow';
    }
  }, [home, at(home, 'b')] as const);
  expect(said).toContain('This part is too large to be kept. Keep a smaller part.');
});

test('large parts of large pages are kept and used in a moment', async ({ page }) => {
  await ready(page);
  const rules = Array.from({ length: 1500 }, (_, i) => `.c${i % 400} .t${i % 7}, .card > .t${i % 9}:hover { padding: ${i % 30}px; color: rgb(${i % 255}, 0, 0); border: 1px solid }`).join('\n');
  const rows = (n: number) => Array.from({ length: n }, (_, i) => `<div class="c${i % 400}"><p class="t${i % 7}">Row ${i} with some text that is long enough to be usual</p></div>`).join('\n');
  const wide = pageOf(`${rules}\n:root { --a: 1px } @media (max-width: 600px) { :root { --a: 2px } } p { margin: var(--a) }`, `<div class="card" id="b">${rows(1000)}</div><p id="here">Here</p>${rows(7000)}`);
  const deep = pageOf('div:hover > p { color: red } * { margin: 0 }', `<div id="b"><p>One</p></div><p id="here">Here</p>${'<div>'.repeat(8000)}<h1>Deep</h1>${'</div>'.repeat(8000)}`);
  for (const html of [wide, deep]) {
    const times = await page.evaluate(([html, from, to]) => {
      const { kept, used, Source } = (window as unknown as { Editor: typeof Editor }).Editor;
      const start = performance.now();
      const block = kept(html, {}, from)!;
      const between = performance.now();
      if (!used(new Source(html), {}, block.html, { after: to }, false)) throw new Error('It cannot stand there.');
      return [between - start, performance.now() - between];
    }, [html, at(html, 'b'), at(html, 'here')] as const);
    // Many times what it usually takes, so that a busy computer does not matter.
    for (const time of times) expect(time).toBeLessThan(6000);
  }
});
