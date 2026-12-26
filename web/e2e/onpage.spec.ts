// What people do on the page itself, in Design: type, drag, resize, select several.
import type { Page } from '@playwright/test';
import { block, button, code, DESIGN, drag, enter, frame, htmlOf, type Made, panel, part, save, select, still, tab, view, world, write } from './editing';
import { api, checkPhone, expect, largeWindow, login, newAccounts, newCompany, newScenario, png, test } from './helpers';

const design = (made: Made) => made.url.replace('?view=code', '');
const writing = (page: Page) => frame(page).locator('[contenteditable=true]');
const bar = (page: Page) => page.getByRole('toolbar', { name: 'The selected element' });
const layers = (page: Page) => page.getByRole('tree', { name: 'Layers' });
const layer = (page: Page, name: string | RegExp) => layers(page).getByRole('treeitem', { name });
const inBody = (page: Page) => frame(page).locator('body > *:not(style)').evaluateAll((list) => list.map((e) => e.localName + (e.id ? `#${e.id}` : '')).join(' '));
/** The body of the saved page. */
const body = async (page: Page, made: Made) => /<body>\n?([\s\S]*?)\n?<\/body>/.exec(await htmlOf(page, made))![1];

test('people type on the page', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  const before = await htmlOf(page, made);
  await page.goto(design(made));
  await write(page, frame(page).getByText('Please'));
  await expect(page.getByRole('toolbar', { name: 'The words' })).toBeVisible();
  await page.keyboard.type(' Now');
  await expect(button(page, 'Save')).toBeEnabled();
  // One word becomes bold, another one a link.
  await page.keyboard.press('Control+Shift+ArrowLeft');
  await button(page, 'Bold').click();
  await expect(button(page, 'Bold')).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Control+b');
  await page.keyboard.type(' or later');
  await page.keyboard.press('Control+Shift+ArrowLeft');
  await button(page, 'Link').click();
  await page.getByLabel('Leads to').fill('https://example.com/?a=1&b=2');
  await checkPhone(page);
  await button(page, 'Set link').click();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Second');
  await page.keyboard.press('Shift+Enter');
  await page.keyboard.type('line');
  // Whoever changes their mind about a link goes on typing.
  await page.keyboard.press('Control+Shift+ArrowLeft');
  await page.keyboard.press('Control+k');
  await expect(page.getByLabel('Leads to')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByLabel('Leads to')).toBeHidden();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.type('s');
  await page.keyboard.press('Escape');
  await expect(writing(page)).toHaveCount(0);
  await expect(frame(page).getByText('Second')).toBeVisible();
  await expect(panel(page)).toContainText('Selected: text');
  await save(page);
  expect(await htmlOf(page, made)).toBe(
    before.replace('{{first_name}}.</p>', '{{first_name}}. <b>Now</b> or <a href="https://example.com/?a=1&amp;b=2">later</a></p>\n<p>Second<br>lines</p>'),
  );
  // All of it is one step.
  await button(page, 'Undo').click();
  await expect(frame(page).getByText('Second')).toHaveCount(0);
  await save(page);
  expect(await htmlOf(page, made)).toBe(before);
});

test('no letter is lost, whatever is clicked next', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  await page.goto(design(made));
  const heading = frame(page).getByRole('heading');
  await write(page, heading);
  await page.keyboard.type(' A');
  // Saving goes on in the same place.
  await page.keyboard.press('Control+s');
  await expect(button(page, 'Save')).toBeDisabled();
  expect(await htmlOf(page, made)).toContain('<h1>Sign in A</h1>');
  await expect(writing(page)).toBeVisible();
  await page.keyboard.type('B');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();
  expect(await htmlOf(page, made)).toContain('<h1>Sign in AB</h1>');
  await expect(writing(page)).toBeVisible();
  await page.keyboard.type('C');
  await frame(page).getByText('Help').click();
  await expect(panel(page)).toContainText('Selected: link');
  await expect(heading).toHaveText('Sign in ABC');
  await write(page, heading);
  await page.keyboard.type('D');
  await view(page, 'Code');
  await expect(code(page)).toContainText('Sign in ABCD');
  await view(page, 'Design');
  await write(page, heading);
  await page.keyboard.type('E');
  await button(page, 'Undo').click();
  await expect(heading).toHaveText('Sign in ABCD');
  await write(page, heading);
  // Something in the browser that corrects texts writes without a cursor.
  await writing(page).evaluate((e) => {
    getSelection()!.removeAllRanges();
    e.append('E');
    e.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  await view(page, 'Code');
  await expect(code(page)).toContainText('Sign in ABCDE');
  await button(page, 'Undo').click();
  await view(page, 'Design');
  await write(page, heading);
  await page.keyboard.type('F');
  await enter(page, 'Width', '300');
  await expect(heading).toHaveText('Sign in ABCDF');
  await expect(heading).toHaveCSS('width', '300px');
  await write(page, heading);
  await page.keyboard.type('G');
  await page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('link', { name: 'Own pages' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Save' }).click();
  await expect(page).toHaveURL(new RegExp(`${made.scenario}$`));
  expect(await htmlOf(page, made)).toContain('Sign in ABCDFG</h1>');
});

test('undo while typing goes back word by word', async ({ page, newPage }) => {
  const made = await world(page, newPage, '<p>One</p><ul><li>a</li></ul><button>Go on</button>');
  await page.goto(design(made));
  await write(page, frame(page).getByText('One'));
  await page.keyboard.type(' two three');
  await expect(writing(page)).toHaveText('One two three');
  await page.keyboard.press('Control+z');
  await expect(writing(page)).toHaveText(/^One two\s*$/);
  await page.keyboard.press('Control+z');
  await page.keyboard.press('Control+z');
  await expect(writing(page)).toHaveText(/^One\s*$/);
  await page.keyboard.press('Control+Shift+z');
  await expect(writing(page)).toHaveText(/^One two\s*$/);
  // Two paragraphs, and one again.
  await page.keyboard.press('Enter');
  await expect(writing(page)).toHaveCount(2);
  await page.keyboard.type('x');
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('Backspace');
  await expect(writing(page)).toHaveCount(1);
  await page.keyboard.press('Control+z');
  await expect(writing(page)).toHaveCount(2);
  await page.keyboard.press('Control+Shift+z');
  await expect(writing(page)).toHaveCount(1);
  await expect(writing(page)).toHaveText(/^One two\s?x$/);
  // Pasted text loses its look.
  await writing(page).evaluate((e) => {
    const data = new DataTransfer();
    data.setData('text/plain', '1 < 2\nnext');
    data.setData('text/html', '<h1 style="color: red">1</h1>');
    e.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
  });
  await page.keyboard.press('Escape');
  await expect(frame(page).locator('p')).toHaveCount(2);
  // A point is followed by a point, and in a button a space is a space.
  await write(page, frame(page).getByRole('listitem'));
  await page.keyboard.press('Enter');
  await page.keyboard.type('b');
  await write(page, frame(page).getByRole('button'));
  await page.keyboard.type(' now');
  await page.keyboard.press('Escape');
  await save(page);
  expect(await htmlOf(page, made)).toMatch(/^<p>One two ?1 &lt; 2<\/p><p>next ?x<\/p><ul><li>a<\/li><li>b<\/li><\/ul><button>Go on now<\/button>$/);
});

const BOXES = `<!DOCTYPE html>
<html><head><style>body { margin: 0; font: 16px/20px sans-serif } h1, p, div, form { margin: 0 0 20px } .box { padding: 30px; background: #eee }</style></head>
<body>
<h1 id="top">Top</h1>
<div id="box" class="box">
  <p id="one">One</p>
  <p id="two">Two</p>
</div>
<p id="last">Last <b>bold</b></p>
<form id="form"><input name="a" aria-label="A"><button>Go</button></form>
</body></html>
`;

test('a link stays the same one when it leads elsewhere', async ({ page, newPage }) => {
  const html = '<style>body > * { display: block; margin: 50px 0 }</style>\n<p>Read <a class="x" style="color: red" target="_blank" href="/a">our news</a> now</p>\n<a class="y" href="/b">Contact</a>\n<a href="/c"><div>Card words</div></a>\n';
  const made = await world(page, newPage, html);
  await page.goto(design(made));
  const link = async (to: string) => {
    await page.keyboard.press('Control+k');
    await page.getByLabel('Leads to', { exact: true }).last().fill(to);
    await button(page, 'Set link').click();
    await page.keyboard.press('Escape');
    await expect(writing(page)).toHaveCount(0);
  };
  await write(page, frame(page).getByText('Read'));
  await frame(page).getByText('our news').click();
  await expect(button(page, 'Link')).toHaveClass(/v-btn--active/);
  await link('/new');
  // The text can be the link itself.
  await write(page, frame(page).getByText('Contact'));
  await page.keyboard.type(' us');
  await link('/d');
  // No link stands in another one.
  await write(page, frame(page).getByText('Card'));
  await page.keyboard.press('Control+Shift+ArrowLeft');
  await expect(button(page, 'Bold')).toBeVisible();
  await expect(button(page, 'Link')).toBeDisabled();
  await page.keyboard.press('Control+k');
  await expect(page.getByLabel('Leads to', { exact: true })).toHaveCount(0);
  await page.keyboard.type('text');
  await page.keyboard.press('Escape');
  await save(page);
  expect(await htmlOf(page, made)).toBe(html.replace('/a', '/new').replace('"/b">Contact', '"/d">Contact us').replace('words', 'text'));
  await write(page, frame(page).getByText('Contact'));
  await page.keyboard.press('Control+k');
  await button(page, 'Remove link').click();
  await page.keyboard.press('Escape');
  await save(page);
  expect(await htmlOf(page, made)).toContain('\n<a class="y">Contact us</a>\n');
});

test('a field in a text stays when the text goes', async ({ page, newPage }) => {
  const field = '<input type="checkbox" name="c">';
  const made = await world(page, newPage, `<form>\n<label>${field} Remember me</label>\n<p>Name <input name="n" size="4"> (required)</p>\n</form>\n`);
  await page.goto(design(made));
  // Playwright itself would click the field of the label.
  const { x, y, width, height } = await still(frame(page).locator('label'));
  await page.mouse.dblclick(x + width - 12, y + height / 2);
  await expect(writing(page)).toBeVisible();
  await page.keyboard.press('Control+a');
  await page.keyboard.type('Keep me');
  await expect(writing(page)).toHaveText('Keep me');
  for (let i = 0; i < 10; i++) await page.keyboard.press('Backspace');
  await expect(writing(page)).toHaveText('');
  await expect(writing(page).locator('input')).toHaveCount(1);
  await page.keyboard.type('Stay');
  const all = () => writing(page).evaluate((e) => getSelection()!.selectAllChildren(e));
  await all();
  await page.keyboard.press('Delete');
  await all();
  await page.keyboard.type('Known');
  await page.keyboard.press('Control+z');
  await expect(writing(page).locator('input')).toHaveCount(1);
  await page.keyboard.press('Control+Shift+z');
  await page.keyboard.press('Escape');
  // On both sides of it, only the text with the cursor is selected.
  await write(page, frame(page).getByText('(required)'), { x: 10, y: 8 });
  await page.keyboard.press('Control+a');
  await page.keyboard.type('!');
  await all();
  await page.keyboard.press('Enter');
  await page.keyboard.press('Escape');
  await save(page);
  const now = await htmlOf(page, made);
  expect(now).toContain(`<label>${field}Known</label>`);
  expect(now.match(/<input name="n" size="4">/g)).toHaveLength(1);
});

test('bold words become plain, wherever that comes from', async ({ page, newPage }) => {
  const html = '<p>Very <span class="x" style="color: red; font-weight: bold">important</span> news and <b>more</b> of <strong class="k">them</strong></p>\n';
  const made = await world(page, newPage, html);
  await page.goto(design(made));
  await write(page, frame(page).getByText('Very'));
  for (const word of ['important', 'more', 'them']) {
    await frame(page).getByText(word).dblclick();
    await expect(button(page, 'Bold')).toHaveAttribute('aria-pressed', 'true');
    await page.keyboard.press('Control+b');
    await expect(button(page, 'Bold')).toHaveAttribute('aria-pressed', 'false');
  }
  await page.keyboard.press('Escape');
  for (const word of ['important', 'more', 'them']) await expect(frame(page).getByText(word)).toHaveCSS('font-weight', '400');
  await save(page);
  expect(await htmlOf(page, made)).toContain('Very <span class="x" style="color: red">important</span> news and more of ');
});

test('elements are dragged to another place', async ({ page, newPage }) => {
  const made = await world(page, newPage, BOXES);
  await page.goto(design(made));
  const at = (id: string) => frame(page).locator(`#${id}`);
  await select(page, at('last'));
  await expect.poll(() => inBody(page)).toBe('h1#top div#box p#last form#form');
  // Above the heading. Who pulls at one bold word pulls its paragraph.
  await drag(page, at('last').locator('b'), at('top'), [0.5, 0.1]);
  await expect.poll(() => inBody(page)).toBe('p#last h1#top div#box form#form');
  await expect(panel(page)).toContainText('Selected: text');
  // Into the box, between two others.
  await drag(page, at('last'), at('two'), [0.5, 0.2]);
  await expect(at('box').locator('p')).toHaveText(['One', 'Last bold', 'Two']);
  // And out of it again.
  await drag(page, at('last'), at('form'), [0.5, 0.05]);
  await expect.poll(() => inBody(page)).toBe('h1#top div#box p#last form#form');
  await button(page, 'Undo').click();
  await expect(at('box').locator('p')).toHaveCount(3);
  await button(page, 'Redo').click();
  await expect(at('box').locator('p')).toHaveCount(2);
  // Outside of the page nothing happens, nor after Escape.
  await drag(page, at('top'), [5, 5]);
  await drag(page, at('top'), at('form'), [0.5, 0.5], false);
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await expect(frame(page).locator('[data-dragged]')).toHaveCount(0);
  await expect.poll(() => inBody(page)).toBe('h1#top div#box p#last form#form');
  // With the handle of the bar: it is the whole box, wherever the page would have been pulled.
  await at('one').click();
  await button(page, 'Select what is around it').click();
  await expect(panel(page)).toContainText('Selected: box');
  await drag(page, bar(page).getByTitle('Drag it to another place'), at('top'), [0.5, 0.1]);
  await expect.poll(() => inBody(page)).toBe('div#box h1#top p#last form#form');
  await save(page);
  expect(await body(page, made)).toBe(
    '<div id="box" class="box">\n  <p id="one">One</p>\n  <p id="two">Two</p>\n</div>\n<h1 id="top">Top</h1>\n<p id="last">Last <b>bold</b></p>\n<form id="form"><input name="a" aria-label="A"><button>Go</button></form>',
  );
});

test('pictures and boxes are resized', async ({ page, newPage }) => {
  const picture = `data:image/png;base64,${png.toString('base64')}`;
  const made = await world(page, newPage, `<style>body { margin: 0 } div { width: 400px; height: 100px; padding: 10px; background: #eee }</style><img src="${picture}" width="200" height="100" alt="Logo"><div>Box</div>`);
  await page.goto(design(made));
  const handle = (side: string) => frame(page).locator(`.handle[data-side=${side}]`);
  const by = async (side: string, x: number, y: number) => {
    const start = (await handle(side).boundingBox())!;
    const scale = (await page.locator('iframe').boundingBox())!.width / 1280;
    await page.mouse.move(start.x + start.width / 2, start.y + start.height / 2);
    await page.mouse.down();
    await page.mouse.move(start.x + start.width / 2 + x * scale, start.y + start.height / 2 + y * scale, { steps: 5 });
    await page.mouse.up();
  };
  const img = frame(page).getByRole('img');
  await select(page, img);
  await expect(handle('y')).toBeHidden();
  await by('xy', -100, 0);
  await expect(img).toHaveCSS('width', '100px');
  const box = frame(page).getByText('Box');
  await box.click();
  await by('y', 0, 60);
  await expect(box).toHaveCSS('height', '160px');
  await by('x', 50, 40);
  await expect(box).toHaveCSS('width', '450px');
  await expect(box).toHaveCSS('height', '160px');
  await tab(page, 'Style');
  await expect(panel(page).getByLabel('Width', { exact: true })).toHaveValue('450px');
  await save(page);
  const html = await htmlOf(page, made);
  expect(html).toContain('width="100" alt="Logo" style="width: 100px; max-width: 100%; height: auto">');
  expect(html).toContain('<div style="height: 160px; width: 450px; max-width: 100%">');
});

test('several elements are changed at once, also with the keyboard', async ({ page, newPage }) => {
  const made = await world(page, newPage, BOXES);
  await page.goto(design(made));
  const at = (id: string) => frame(page).locator(`#${id}`);
  await select(page, at('top'));
  await at('last').click({ modifiers: ['Shift'] });
  await expect(panel(page)).toContainText('Selected: 2 elements');
  await expect(frame(page).locator('[data-picked]')).toHaveCount(2);
  await tab(page, 'Style');
  await panel(page).getByLabel('Text colour', { exact: true }).fill('#ff0000');
  await expect(at('top')).toHaveCSS('color', 'rgb(255, 0, 0)');
  await expect(at('last')).toHaveCSS('color', 'rgb(255, 0, 0)');
  await checkPhone(page);
  await button(page, 'Undo').click();
  await expect(at('last')).toHaveCSS('color', 'rgb(0, 0, 0)');
  await expect(frame(page).locator('[data-picked]')).toHaveCount(2);
  await button(page, 'Remove').click();
  await expect.poll(() => inBody(page)).toBe('div#box form#form');
  await button(page, 'Undo').click();
  await expect.poll(() => inBody(page)).toBe('h1#top div#box p#last form#form');

  // Only neighbours go into one box.
  await button(page, 'Put into a box').click();
  await expect(page.getByText('Only elements that stand side by side can go into one box.')).toBeVisible();
  await at('one').click();
  await at('two').click({ modifiers: ['Shift'] });
  await button(page, 'Put into a box').click();
  await expect(at('box').locator('> div > p')).toHaveCount(2);
  await expect(panel(page)).toContainText('Selected: box');
  await button(page, 'Take the box away').click();
  await expect(at('box').locator('> p')).toHaveCount(2);

  // The same without a mouse.
  await at('top').click();
  await page.keyboard.press('ArrowDown');
  await expect(panel(page)).toContainText('Selected: box');
  await page.keyboard.press('ArrowRight');
  await expect(frame(page).locator('[data-picked]')).toHaveText('One');
  await page.keyboard.press('Alt+ArrowDown');
  await expect(at('box').locator('p')).toHaveText(['Two', 'One']);
  await page.keyboard.press('Control+d');
  await expect(at('box').locator('p')).toHaveText(['Two', 'One', 'One']);
  await page.keyboard.press('Delete');
  await expect(at('box').locator('p')).toHaveText(['Two', 'One']);
  await expect(frame(page).locator('[data-picked]')).toHaveAttribute('id', 'box');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Control+x');
  await expect(at('box').locator('p')).toHaveText(['One']);
  await at('last').click();
  await page.keyboard.press('Control+v');
  await expect.poll(() => inBody(page)).toBe('h1#top div#box p#last p#two form#form');
  await page.keyboard.press('Control+z');
  await expect.poll(() => inBody(page)).toBe('h1#top div#box p#last form#form');
  // A key counts, too, when it was pressed while the page was being shown anew.
  await page.frames().find((f) => f.parentFrame())!.evaluate(() => parent.postMessage({ key: 'z', ctrl: true, page: 0 }, '*'));
  await expect(at('box').locator('p')).toHaveText(['Two', 'One']);
  await page.keyboard.press('Enter');
  await expect(writing(page)).toHaveCount(1);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(panel(page)).toContainText('Selected: box');
});

test('several elements are selected and sized with the keyboard', async ({ page, newPage }) => {
  const made = await world(page, newPage, '<p style="text-align: center">One</p>\n<p>Two</p>\n<p>Three</p>\n<ul><li>a</li><li>b</li></ul>\n');
  await page.goto(design(made));
  const text = (name: string) => frame(page).getByText(name, { exact: true });
  await select(page, text('Two'));
  await page.keyboard.press('Shift+ArrowDown');
  await expect(panel(page)).toContainText('Selected: 2 elements');
  await page.keyboard.press('Shift+ArrowUp');
  await expect(panel(page)).toContainText('Selected: text');
  await page.keyboard.press('Shift+ArrowDown');
  await page.keyboard.press('Shift+ArrowUp');
  await page.keyboard.press('Shift+ArrowUp');
  await expect(panel(page)).toContainText('Selected: 2 elements');
  // The main one is that way already.
  await tab(page, 'Style');
  await panel(page).getByLabel('Align', { exact: true }).press('Enter');
  await page.getByRole('option', { name: 'Centre' }).click();
  await expect(text('Two')).toHaveCSS('text-align', 'center');
  await enter(page, 'Height', '80');
  for (const name of ['One', 'Two']) await expect(text(name)).toHaveCSS('height', '80px');
  await page.getByRole('tab', { name: 'Layers' }).click();
  await layer(page, 'Two').click();
  await layers(page).press('Shift+ArrowDown');
  await expect(panel(page)).toContainText('Selected: 2 elements');
  await expect(layers(page).locator('[aria-selected=true]')).toHaveText([/Two/, /Three/]);
  // At the end there is nothing to say.
  await layer(page, 'One').click();
  await layers(page).press('Alt+ArrowUp');
  await expect(page.getByText('cannot be changed here')).toHaveCount(0);
  await select(page, text('a'));
  await button(page, 'Put into a box').click();
  await expect(page.getByText('There can be no box at this place.')).toBeVisible();
  // A copy beside it is not what Ctrl+V brings.
  await select(page, text('One'));
  await page.keyboard.press('Control+c');
  await text('Two').click();
  await text('Three').click({ modifiers: ['Shift'] });
  await page.keyboard.press('Control+d');
  await expect(text('Three')).toHaveCount(2);
  await page.keyboard.press('Control+v');
  await expect(text('One')).toHaveCount(2);
});

test('what was copied goes to other pages, but not to somebody else', async ({ page, newPage }) => {
  const made = await world(page, newPage, '<p>Mine</p>\n');
  await page.goto(design(made));
  const words = frame(page).getByText('Mine');
  await select(page, words);
  await page.keyboard.press('Control+c');
  await page.keyboard.press('Control+v');
  await expect(words).toHaveCount(2);
  await save(page);
  await page.getByRole('button', { name: /^Account menu/ }).click();
  await page.getByText('Log out').click();
  const company = await newCompany(made.admin, ['operator']);
  const [other] = company.people;
  await page.getByLabel('Username').fill(other.username);
  await page.getByLabel('Password').fill(other.password);
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page).not.toHaveURL(/\/login/);
  const scenario = await newScenario(page, company, 'Theirs');
  const stage = await api(page, 'POST', `/api/v1${scenario}/import`, { name: 'Page', html: '<p>Theirs</p>\n' });
  // Without loading SIPHON anew.
  await page.evaluate((to) => { history.pushState({}, '', to); dispatchEvent(new PopStateEvent('popstate', { state: {} })); }, `${scenario}/pages/${stage.id}`);
  const theirs = frame(page).getByText('Theirs');
  await select(page, theirs);
  await page.keyboard.press('Control+v');
  await page.keyboard.press('Control+d');
  await expect(theirs).toHaveCount(2);
  await expect(words).toHaveCount(0);
});

test('fields on the page are selected and left with the keyboard', async ({ page, newPage }) => {
  const made = await world(page, newPage, '<form><input name="children" aria-label="Children"><p>In the form</p><button>Go on</button></form>\n<p>Behind it</p>\n');
  await page.goto(design(made));
  await write(page, frame(page).getByText('Behind it'));
  await page.keyboard.type('!');
  await page.keyboard.press('Tab');
  await expect(writing(page)).toHaveCount(0);
  await expect(frame(page).getByText('Behind it!')).toBeVisible();
  await frame(page).getByLabel('Children').focus();
  await page.keyboard.type('x');
  await expect(frame(page).getByLabel('Children')).toHaveValue('');
  await page.keyboard.press('Enter');
  await expect(panel(page).getByLabel('Name', { exact: true })).toHaveValue('children');
  await drag(page, frame(page).getByText('Behind it!'), frame(page).getByText('In the form'), [0.5, 0.1]);
  await expect(frame(page).locator('form p')).toHaveText(['Behind it!', 'In the form']);
});

test('blocks are clicked or dragged onto the page', async ({ page, newPage }) => {
  const made = await world(page, newPage, BOXES);
  await page.goto(design(made));
  const at = (id: string) => frame(page).locator(`#${id}`);
  await select(page, at('top'));
  await block(page, 'Text').click();
  // Its words are there to be written over.
  await expect(writing(page)).toHaveText('New text');
  await page.keyboard.type('Hello');
  await page.keyboard.press('Escape');
  await expect(frame(page).locator('#top + p')).toHaveText('Hello');
  await drag(page, block(page, 'Password'), at('two'), [0.5, 0.2]);
  await expect(at('box').locator('> *').nth(1).locator('input')).toHaveAttribute('type', 'password');
  await expect(part(page, 'Fields on this page')).toContainText('password');
  await expect(panel(page)).toContainText('Selected: field');
  // Beside the page it goes nowhere, and a drag is no click.
  const count = await frame(page).locator('body *').count();
  await drag(page, block(page, 'Line'), block(page, 'Text'));
  await drag(page, block(page, 'Line'), at('two'), [0.5, 0.2], false);
  await expect(page.getByTestId('pulled')).toHaveText('Line');
  await page.keyboard.press('Escape');
  await expect(page.getByTestId('pulled')).toHaveCount(0);
  await page.mouse.up();
  await page.waitForTimeout(200);
  expect(await frame(page).locator('body *').count()).toBe(count);
  // An empty page takes one, too.
  await view(page, 'Code');
  await code(page).focus();
  await page.keyboard.press('Control+a');
  await page.keyboard.press('Delete');
  await view(page, 'Design');
  await expect(frame(page).locator('h1')).toHaveCount(0);
  await drag(page, block(page, 'Two columns'), page.locator('iframe'));
  await expect(frame(page).getByText('Right')).toBeVisible();
  await checkPhone(page);
});

test('the layers show what stands in what', async ({ page, newPage }) => {
  const made = await world(page, newPage, BOXES);
  await page.goto(design(made));
  const at = (id: string) => frame(page).locator(`#${id}`);
  await select(page, at('two'));
  await page.getByRole('tab', { name: 'Layers' }).click();
  await expect(layers(page).getByRole('treeitem')).toHaveCount(9);
  await expect(layer(page, /Two/)).toHaveAttribute('aria-selected', 'true');
  await expect(layer(page, /Two/)).toHaveAttribute('aria-level', '2');
  await layer(page, /Top/).click();
  await expect(panel(page)).toContainText('Selected: heading');
  await layer(page, /Last/).click({ modifiers: ['Control'] });
  await expect(frame(page).locator('[data-picked]')).toHaveCount(2);
  await drag(page, layer(page, /Top/), layer(page, /Two/), [0.5, 0.1]);
  await expect(at('box').locator('> *')).toHaveText(['One', 'Top', 'Two']);
  await drag(page, layer(page, /Last/), layer(page, /^box/));
  await expect(at('box').locator('> *')).toHaveText(['One', 'Top', 'Two', 'Last bold']);
  // Where it cannot stand, it says so.
  await drag(page, layer(page, /^box/), layer(page, /form/), [0.5, 0.95]);
  await expect.poll(() => inBody(page)).toBe('form#form div#box');
  // With the keyboard: fold, go on, move.
  await layer(page, /^box/).click();
  await page.keyboard.press('ArrowLeft');
  await expect(layers(page).getByRole('treeitem')).toHaveCount(4);
  await page.keyboard.press('ArrowUp');
  await expect(panel(page)).toContainText('Selected: button');
  await layers(page).press('ArrowDown');
  await layers(page).press('Alt+ArrowUp');
  await expect.poll(() => inBody(page)).toBe('div#box form#form');
  // It stays folded until something in it is selected.
  await expect(layers(page).getByRole('treeitem')).toHaveCount(4);
  await at('one').click();
  await expect(layers(page).getByRole('treeitem')).toHaveCount(9);
  // A long text is cut, and the name before it stays readable.
  await enter(page, 'Text', 'A sentence that is much longer than the room there is');
  const name = layer(page, /A sentence/).locator('.name');
  expect(await name.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
  await checkPhone(page);
});

test('very large pages can be worked on', async ({ page, newPage }) => {
  const made = await world(page, newPage, `<h1>Start</h1><div id="many">${'<p>Text</p>\n'.repeat(5000)}</div>${'<div>'.repeat(3000)}<h2>Deep</h2>${'</div>'.repeat(3000)}`);
  await page.goto(design(made));
  await page.getByRole('tab', { name: 'Layers' }).click();
  await select(page, frame(page).getByRole('heading', { name: 'Start' }));
  expect(await layers(page).getByRole('treeitem').count()).toBeLessThan(80);
  await write(page, frame(page).getByRole('heading', { name: 'Start' }));
  await page.keyboard.type(' again');
  const before = Date.now();
  await page.keyboard.press('Escape');
  await expect(frame(page).getByRole('heading', { level: 1 })).toHaveText('Start again');
  await expect(writing(page)).toHaveCount(0);
  // A click on the page as it was before the change does not count: there everything stands somewhere else.
  const fourth = frame(page).locator('p').nth(3);
  await expect(fourth).toHaveAttribute('data-at', String('<h1>Start again</h1><div id="many">'.length + 3 * '<p>Text</p>\n'.length));
  await fourth.click();
  await expect(layer(page, /Text/).and(page.locator('[aria-selected=true]'))).toHaveCount(1);
  expect(Date.now() - before).toBeLessThan(6000);
});

test('a page is as wide as somebody wants, and fits in', async ({ page, newPage }) => {
  const made = await world(page, newPage, '<style>body { margin: 0 }</style><h1>Hello</h1>');
  await page.goto(design(made));
  // Another view brings another frame. While they change places there is none to ask.
  const wide = () => frame(page).locator('html').evaluate(() => innerWidth).catch(() => 0);
  await expect.poll(wide).toBe(1280);
  const room = (await page.locator('.canvas').boundingBox())!;
  const shown = (await page.locator('iframe').boundingBox())!;
  expect(shown.width).toBeLessThanOrEqual(room.width);
  await button(page, 'Tablet').click();
  await expect.poll(wide).toBe(768);
  await page.getByLabel('Width in pixels').fill('500');
  await page.getByLabel('Width in pixels').press('Tab');
  await expect.poll(wide).toBe(500);
  // Smaller than it is, everything is still where people see it.
  await button(page, 'Desktop').click();
  await page.setViewportSize({ width: 1280, height: 800 });
  await expect.poll(wide).toBe(1280);
  const small = await still(page.locator('iframe'));
  expect(small.width).toBeLessThan(800);
  const scale = small.width / 1280;
  await page.mouse.click(small.x + 60 * scale, small.y + 18 * scale);
  await expect(panel(page)).toContainText('Selected: heading');
  // The bar hides nothing of the first element.
  const there = await still(bar(page));
  expect(there.y + there.height).toBeLessThanOrEqual(small.y);
  const line = await still(block(page, 'Line'));
  await page.mouse.move(line.x + 10, line.y + 10);
  await page.mouse.down();
  await page.mouse.move(small.x + 200 * scale, small.y + 32 * scale, { steps: 8 });
  await page.waitForTimeout(50);
  await page.mouse.up();
  await expect(frame(page).locator('h1 + hr')).toHaveCount(1);
  await page.setViewportSize({ width: 1960, height: 1000 });
  await page.getByLabel('Width in pixels').fill('500');
  await page.getByLabel('Width in pixels').press('Tab');
  // A phone has no room for a choice.
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByLabel('Width in pixels')).toBeHidden();
  await expect.poll(wide).toBeLessThan(391);
  await page.setViewportSize({ width: 1960, height: 1000 });
  // The same for the preview and for the next page.
  await view(page, 'Preview');
  await expect.poll(wide).toBe(500);
  await page.getByLabel('Width in pixels').fill('5');
  await page.getByLabel('Width in pixels').press('Tab');
  await expect.poll(wide).toBe(240);
});

test('whoever may not change a page reads why', async ({ page, newPage }) => {
  const accounts = await newAccounts(newPage);
  const viewer = await newPage();
  for (const p of [page, viewer, accounts.admin]) await largeWindow(p);
  const made = await (async () => {
    await login(page, accounts.operator.username, accounts.operator.password);
    const scenario = await newScenario(page, accounts.company, 'Own pages');
    const { id } = await api(page, 'POST', `/api/v1${scenario}/import`, { name: 'Sign in', html: DESIGN });
    return { scenario, url: `${scenario}/pages/${id}`, api: `/api/v1${scenario}/stages/${id}` };
  })();
  await login(viewer, accounts.viewer.username, accounts.viewer.password);
  await viewer.goto(made.url);
  const note = (p: Page) => p.getByRole('note');
  await expect(note(viewer)).toContainText('You can only look at this page.');
  await expect(note(viewer)).toContainText('Only operators of');
  await expect(part(viewer, 'Blocks and layers')).toHaveCount(0);
  await frame(viewer).getByRole('heading').dblclick();
  await expect(writing(viewer)).toHaveCount(0);
  await expect(frame(viewer).locator('[data-picked]')).toHaveCount(0);
  await checkPhone(viewer);

  // A page of the library, for an administrator and for an operator.
  const { admin } = accounts;
  const self = await api(admin, 'GET', '/api/v1/users/self');
  await api(admin, 'PUT', `/api/v1/companies/${accounts.company.id}/members/${self.id}`, { roles: ['operator'] });
  const { id: entry } = await api(admin, 'POST', '/api/v1/library', { name: `Look only ${Date.now()}` });
  const { id } = await api(admin, 'POST', `/api/v1/scenarios/${entry}/import`, { name: 'Sign in', html: DESIGN });
  await page.goto(`/scenarios/${entry}/pages/${id}`);
  await expect(note(page)).toContainText('Press “Use” in its scenario');
  await note(page).getByRole('link', { name: 'Go to the scenario' }).click();
  await expect(button(page, 'Use')).toBeVisible();
  await api(admin, 'POST', '/api/v1/users/self/admin/disable', {});
  await admin.goto(`/scenarios/${entry}/pages/${id}`);
  await expect(note(admin)).toContainText('administrators and library editors');
  await note(admin).getByRole('button', { name: 'Switch on administrator mode' }).click();
  await expect(note(admin)).toHaveCount(0);
  await select(admin, frame(admin).getByRole('heading'));
  await expect(bar(admin)).toBeVisible();
});

test('an email is written on the page, and stays right for old mail programs', async ({ page, newPage }) => {
  const { operator, company } = await newAccounts(newPage);
  await largeWindow(page);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'Questionnaire');
  await page.goto(scenario);
  await button(page, 'Write an email').click();
  await write(page, frame(page).getByText('Hello'));
  await page.keyboard.type(' Please answer');
  await page.keyboard.press('Control+Shift+ArrowLeft');
  // Its links can lead to the pages of the campaign.
  await page.keyboard.press('Control+k');
  await button(page, 'To the campaign').click();
  await page.keyboard.press('Escape');
  await expect(frame(page).getByRole('link', { name: 'answer' })).toBeVisible();
  await block(page, 'Picture').click();
  await expect(panel(page)).toContainText('Selected: picture');
  await panel(page).getByLabel('New picture').setInputFiles({ name: 'logo.png', mimeType: 'image/png', buffer: png });
  await expect(frame(page).getByRole('img')).toHaveAttribute('src', /^data:image\/png/);
  await enter(page, 'Width', '');
  const corner = await still(frame(page).locator('.handle[data-side=xy]'));
  await page.mouse.move(corner.x + corner.width / 2, corner.y + corner.height / 2);
  await page.mouse.down();
  await page.mouse.move(corner.x + 60, corner.y + 10, { steps: 4 });
  await page.mouse.up();
  await expect(frame(page).getByRole('img')).toHaveAttribute('width', /^\d+$/);
  await save(page);
  const { html } = await api(page, 'GET', `/api/v1${scenario}/email`);
  expect(html).toMatch(/Please <a href="\{\{ link \}\}">answer<\/a>/);
  const [, width] = /<img[^>]* width="(\d+)"/.exec(html)!;
  expect(html).toContain(`width: ${width}px`);
});

test('whatever a page says, it changes at most its own text', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  const before = await htmlOf(page, made);
  await page.goto(design(made));
  await select(page, frame(page).getByRole('heading'));
  const inside = page.frames().find((f) => f.parentFrame())!;
  const say = (messages: object[]) =>
    inside.evaluate((list) => {
      // It does not know which page this is, so it tries them.
      for (let page = 0; page < 30; page++) for (const m of list) parent.postMessage({ ...m, page }, '*');
    }, messages);
  await say([
    { picked: -5 }, { picked: 1e12 }, { picked: 2.5 }, { picked: 'x' }, { box: [1, 2, 3, 'x'] }, { box: 7 }, { look: 7 }, { look: { color: 5, width: {} } }, { marks: 3 }, { marks: { b: {}, href: 5, words: 'x' } }, { marks: null }, { look: null }, { typing: null }, { sent: [null, 5] },
    { type: { at: 1e12 } }, { type: { at: {} } }, { typing: 5 }, { typing: { at: 'x', parts: [null, 5, ['a', { at: 'b', words: 3 }]], caret: null } }, { typing: { at: 0, parts: [['x']], href: {} } }, { typing: { at: 0, parts: ['x', 5] } },
    { drop: { at: [1e12], into: 'x', before: {}, beside: [] } }, { drop: { at: [], into: 1, before: 2 } }, { drop: { at: ['a'], into: null, before: null } },
    { sized: { at: 3, width: 'abc', height: {} } }, { sized: { at: -1, width: 1e99 } },
    { writes: true }, { typing: { at: 1e12, parts: [[{ at: -4, words: ['a'] }]], caret: ['a', {}] } }, { writes: false }, { busy: true }, { busy: false }, { key: 'F13' }, { picked: null },
  ]);
  // The editor goes on as if nothing had been said.
  await select(page, frame(page).getByText('Please'));
  await expect(panel(page)).toContainText('Selected: text');
  await enter(page, 'Text 1', 'Be quick:');
  await expect(frame(page).getByText('Be quick: hurry')).toBeVisible();
  await save(page);
  expect(await htmlOf(page, made)).toBe(before.replace('Please ', 'Be quick: '));
  // Nor does it reach another part of SIPHON.
  await say([{ ready: true, show: '<h1>Mine</h1>' }, { save: true }, { edits: [] }]);
  await expect(frame(page).getByText('Be quick: hurry')).toBeVisible();
  await expect(page).toHaveURL(new RegExp(`${design(made)}$`));
});
