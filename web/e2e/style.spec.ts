// The tabs "Style" and "Page" of the page editor.
import type { Page } from '@playwright/test';
import { button, code, enter, frame, htmlOf, panel, openFile, part, save, select, still, tab, view, world, type Made } from './editing';
import { api, apiUpload, checkPhone, expect, pick, png, test } from './helpers';

const SHOP = `<!DOCTYPE html>
<html><head><title>Shop</title><link rel="stylesheet" href="css/site.css"><style>
h1 { color: rgb(1, 2, 3) }
.card { padding: 10px }
.card a { color: rgb(0, 0, 200) }
</style></head>
<body>
<h1>Sign in</h1>
<div class="card"><p>One</p><a href="#">First</a></div>
<div class="card"><p>Two</p><a href="#">Second</a></div>
</body></html>
`;
const SITE = 'p { color: rgb(9, 9, 9); margin: 20px 0; }\n';

const field = (page: Page, name: string) => page.locator('.side').getByLabel(name, { exact: true });
const applies = (page: Page, to: string | RegExp) => pick(field(page, 'Applies to'), to);
const choice = (page: Page, group: string, name: string) => page.getByRole('group', { name: group }).getByRole('button', { name, exact: true }).click();
const colour = async (page: Page, name: string, value: string) => field(page, name).fill(value);
/** Groups that are needed less often are closed as long as nothing is said there. */
const group = (page: Page, name: string) => page.locator('summary').getByText(name, { exact: true }).click();
/** The test browser does not notice when the mouse leaves a frame, so it goes to another element in it. */
const mouseAway = (page: Page) => frame(page).getByText('First').hover();
const undo = (page: Page) => button(page, 'Undo').click();

async function shop(page: Page, newPage: () => Promise<Page>, html = SHOP, files: Record<string, string | Buffer> = { 'css/site.css': SITE }): Promise<Made> {
  const made = await world(page, newPage, html);
  for (const [path, content] of Object.entries(files)) await apiUpload(page, `${made.api}/files?path=${encodeURIComponent(path)}`, path, content);
  await page.goto(made.url.replace('?view=code', ''));
  return made;
}
const fileOf = async (page: Page, made: Made, path: string) => {
  const list = await api(page, 'GET', `${made.api}/files`);
  return (await page.request.get(`${made.api}/files/${list.find((f: { path: string }) => f.path === path).id}`)).text();
};

test('sizes are shown as they are now, and every element is called that', async ({ page, newPage }) => {
  await shop(page, newPage, SHOP.replace('.card {', '* { letter-spacing: 0 }\n.card {').replace('<p>One', '<p style="width: 33.3333%">One'));
  await select(page, frame(page).getByText('One'));
  await tab(page, 'Style');
  await expect(field(page, 'Width')).toHaveValue('33.3333%');
  await expect(field(page, 'Width')).toHaveAttribute('placeholder', /^\d{3}(\.\d)?px$/);
  await applies(page, /^Every element \(\*\) · \d+$/);
});

test('a look is given to one element, to all of its kind or to all with a class', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  const first = frame(page).getByText('First');
  const second = frame(page).getByText('Second');
  await select(page, first);
  await tab(page, 'Style');
  await colour(page, 'Text colour', '#ff0000');
  await expect(first).toHaveCSS('color', 'rgb(255, 0, 0)');
  await expect(second).toHaveCSS('color', 'rgb(0, 0, 200)');

  // The rule that is there already says so for all of them.
  await applies(page, /^\.card a/);
  await expect(field(page, 'Text colour')).toHaveValue('#0000c8');
  await colour(page, 'Text colour', '#008000');
  await expect(second).toHaveCSS('color', 'rgb(0, 128, 0)');
  // This one has a colour of its own, which counts more. That is said where it is changed.
  await expect(first).toHaveCSS('color', 'rgb(255, 0, 0)');
  await expect(panel(page)).toContainText('Its own style counts more');
  await panel(page).getByRole('button', { name: 'Its own style counts more' }).click();
  await expect(field(page, 'Text colour')).toHaveValue('#ff0000');
  await button(page, 'Text colour as before').click();
  await expect(first).toHaveCSS('color', 'rgb(0, 128, 0)');

  await applies(page, /^Every link/);
  await enter(page, 'Text size', '30');
  await expect(second).toHaveCSS('font-size', '30px');
  // Another rule says more about their colour.
  await colour(page, 'Text colour', '#ffff00');
  await expect(panel(page)).toContainText('“.card a” counts more');

  // The class of the box, for both boxes.
  await frame(page).getByText('One').click();
  await tab(page, 'Element');
  await panel(page).getByRole('button', { name: 'div' }).click();
  await tab(page, 'Style');
  await applies(page, /with “card”/);
  await enter(page, 'Space inside', '32');
  await expect(frame(page).locator('.card').nth(1)).toHaveCSS('padding-left', '32px');
  await checkPhone(page);
  await save(page);
  expect(await htmlOf(page, made)).toBe(
    SHOP.replace('padding: 10px', 'padding: 32px').replace('rgb(0, 0, 200) }\n', '#008000 }\na { font-size: 30px; color: #ffff00; }\n'),
  );
  for (let i = 0; i < 6; i++) await undo(page);
  await expect(second).toHaveCSS('color', 'rgb(0, 0, 200)');
  await expect(first).toHaveCSS('font-size', '16px');
});

test('an element looks different under the mouse and when somebody types in it', async ({ page, newPage }) => {
  const made = await shop(page, newPage, SHOP.replace('</body>', '<input name="user"><button>Go on</button></body>').replace('.card a', 'a:hover { text-decoration: none; color: rgb(5, 5, 5) }\n.card a'));
  await select(page, frame(page).getByRole('button', { name: 'Go on' }));
  await tab(page, 'Style');
  await choice(page, 'State', 'Hover');
  await colour(page, 'Background', '#112233');
  // It is shown like that while it is changed.
  await expect(frame(page).getByRole('button', { name: 'Go on' })).toHaveCSS('background-color', 'rgb(17, 34, 51)');
  await choice(page, 'State', 'Normal');
  await mouseAway(page);
  await expect(frame(page).getByRole('button', { name: 'Go on' })).not.toHaveCSS('background-color', 'rgb(17, 34, 51)');

  await frame(page).locator('input').click();
  await tab(page, 'Style');
  await applies(page, /^Every field/);
  await choice(page, 'State', 'Focus');
  await group(page, 'Border and corners');
  await colour(page, 'Border colour', '#ff0000');
  await expect(frame(page).locator('input')).toHaveCSS('border-top-color', 'rgb(255, 0, 0)');
  // Whoever goes to another element begins with how it looks usually.
  await frame(page).getByText('First').click();
  await expect(page.getByRole('group', { name: 'State' }).getByRole('button', { name: 'Normal' })).toHaveAttribute('aria-pressed', 'true');
  await expect(frame(page).getByText('First')).toHaveCSS('color', 'rgb(0, 0, 200)');
  // “.card a” counts more than “a:hover”, so the mouse only takes the line away.
  await choice(page, 'State', 'Hover');
  await expect(frame(page).getByText('First')).toHaveCSS('text-decoration-line', 'none');
  await expect(frame(page).getByText('First')).toHaveCSS('color', 'rgb(0, 0, 200)');
  await save(page);
  const html = await htmlOf(page, made);
  expect(html).toContain('.look-1:hover { background-color: #112233 !important; }');
  expect(html).toContain('<button class="look-1">Go on</button>');
  expect(html).toContain('input:focus { border-color: #ff0000; }');
  // In the real page as well.
  await view(page, 'Preview');
  const shown = page.frameLocator('iframe').getByRole('button', { name: 'Go on' });
  await shown.hover();
  await expect(shown).toHaveCSS('background-color', 'rgb(17, 34, 51)');
});

test('phones get a look of their own', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  const heading = frame(page).getByRole('heading');
  await select(page, heading);
  await tab(page, 'Style');
  await applies(page, /^Every heading/);
  await enter(page, 'Text size', '50');
  await choice(page, 'Screens', 'Phones');
  await expect(page.getByLabel('Width in pixels')).toHaveValue('390');
  await enter(page, 'Text size', '20');
  await expect(heading).toHaveCSS('font-size', '20px');
  await choice(page, 'Screens', 'All');
  await expect(heading).toHaveCSS('font-size', '50px');
  await expect(field(page, 'Text size')).toHaveValue('50px');
  // Whoever makes the page wide again does not change phones any more.
  await choice(page, 'Screens', 'Phones');
  await expect(field(page, 'Text size')).toHaveValue('20px');
  await button(page, 'Desktop').click();
  await expect(field(page, 'Text size')).toHaveValue('50px');
  await save(page);
  expect(await htmlOf(page, made)).toBe(SHOP.replace('rgb(1, 2, 3) }', 'rgb(1, 2, 3); font-size: 50px }').replace('200) }\n', '200) }\n@media (max-width: 600px) {\n  h1 { font-size: 20px; }\n}\n'));
});

test('styles in files are changed in Design, too', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  const one = frame(page).getByText('One');
  await select(page, one);
  await tab(page, 'Style');
  await applies(page, /^Every text/);
  await expect(field(page, 'Text colour')).toHaveValue('#090909');
  await colour(page, 'Text colour', '#ff0000');
  // At once, and not only after saving.
  await expect(one).toHaveCSS('color', 'rgb(255, 0, 0)');
  await undo(page);
  await expect(one).toHaveCSS('color', 'rgb(9, 9, 9)');
  await expect(button(page, 'Save')).toBeDisabled();
  await button(page, 'Redo').click();
  await expect(one).toHaveCSS('color', 'rgb(255, 0, 0)');

  // Code shows the same text. What is changed there stays when Design goes back.
  await view(page, 'Code');
  await openFile(page, 'css/site.css');
  await expect(code(page, 'css/site.css')).toContainText('p { color: #ff0000; margin: 20px 0; }');
  await code(page, 'css/site.css').press('Control+End');
  await page.keyboard.insertText('h1 { color: rgb(7, 7, 7) !important }');
  await view(page, 'Design');
  await expect(frame(page).getByRole('heading')).toHaveCSS('color', 'rgb(7, 7, 7)');
  await undo(page);
  await expect(one).toHaveCSS('color', 'rgb(9, 9, 9)');
  await expect(frame(page).getByRole('heading')).toHaveCSS('color', 'rgb(7, 7, 7)');
  await button(page, 'Redo').click();
  await expect(one).toHaveCSS('color', 'rgb(255, 0, 0)');
  await save(page);
  expect(await htmlOf(page, made)).toBe(SHOP);
  expect(await fileOf(page, made, 'css/site.css')).toBe('p { color: #ff0000; margin: 20px 0; }\nh1 { color: rgb(7, 7, 7) !important }');
  await page.reload();
  await expect(one).toHaveCSS('color', 'rgb(255, 0, 0)');
});

test('space, size, border, corners, shadow and columns are set', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  const box = frame(page).locator('.card').first();
  await select(page, frame(page).getByText('One'));
  await page.keyboard.press('Escape');
  await tab(page, 'Style');
  // One side alone.
  await panel(page).getByRole('button', { name: 'Space inside for each side' }).click();
  await enter(page, 'Space inside: left', '50');
  await expect(box).toHaveCSS('padding-left', '50px');
  await expect(box).toHaveCSS('padding-right', '10px');
  await enter(page, 'At most this wide', '400');
  await expect(box).toHaveCSS('max-width', '400px');

  await group(page, 'Border and corners');
  await enter(page, 'Border width', '3');
  await expect(box).toHaveCSS('border-top-width', '3px');
  await expect(box).toHaveCSS('border-top-style', 'solid');
  await pick(field(page, 'Side'), 'Left');
  await colour(page, 'Border colour', '#ff0000');
  await expect(box).toHaveCSS('border-left-color', 'rgb(255, 0, 0)');
  await expect(box).not.toHaveCSS('border-right-color', 'rgb(255, 0, 0)');
  await enter(page, 'Corners', '12');
  await expect(box).toHaveCSS('border-top-left-radius', '12px');
  await group(page, 'Shadow');
  await pick(field(page, 'Shadow'), 'Medium');
  await expect(box).toHaveCSS('box-shadow', /12px/);

  await group(page, 'Arrangement');
  await pick(field(page, 'What stands in it'), 'In columns');
  await expect(box).toHaveCSS('display', 'grid');
  for (const wrong of ['2.5', 'inherit', '0']) {
    await field(page, 'Columns').fill(wrong);
    await page.keyboard.press('Enter');
    await expect(page.getByText('Write a whole number from 1 to 12.')).toBeVisible();
  }
  await enter(page, 'Columns', '3');
  await enter(page, 'Space between', '24');
  await expect(box).toHaveCSS('grid-template-columns', /^\S+ \S+ \S+$/);
  await pick(field(page, 'What stands in it'), 'Side by side');
  await expect(box).toHaveCSS('display', 'flex');
  await pick(field(page, 'Up and down'), 'Middle');
  await expect(box).toHaveCSS('align-items', 'center');
  await frame(page).getByText('One').click();
  await enter(page, 'Order', '2');
  await expect(frame(page).getByText('One')).toHaveCSS('order', '2');
  await checkPhone(page);
  await save(page);
  expect(await htmlOf(page, made)).toBe(
    SHOP.replace(
      '<div class="card"><p>One',
      '<div class="card" style="padding-left: 50px; max-width: 400px; border-width: 3px; border-style: solid; border-left-color: #ff0000; border-radius: 12px; box-shadow: 0 4px 12px rgba(0, 0, 0, 0.2); display: flex; gap: 24px; align-items: center"><p style="order: 2">One',
    ),
  );
});

test('a background has two colours or a picture', async ({ page, newPage }) => {
  const made = await shop(page, newPage, SHOP, { 'css/site.css': `${SITE}.card { background: #eeeeee }`, 'img/back 1.png': png });
  const box = frame(page).locator('.card').first();
  await select(page, frame(page).getByText('One'));
  await page.keyboard.press('Escape');
  await tab(page, 'Style');
  await colour(page, 'Second colour', '#0000ff');
  await expect(box).toHaveCSS('background-image', 'linear-gradient(rgb(238, 238, 238), rgb(0, 0, 255))');
  await pick(field(page, 'Goes over'), 'To the right');
  await expect(box).toHaveCSS('background-image', 'linear-gradient(to right, rgb(238, 238, 238), rgb(0, 0, 255))');
  await colour(page, 'Background', '#ff0000');
  await expect(box).toHaveCSS('background-image', 'linear-gradient(to right, rgb(255, 0, 0), rgb(0, 0, 255))');
  await pick(field(page, 'Picture behind it'), 'img/back 1.png');
  await expect(box).toHaveCSS('background-image', /^url\("data:image\/png/);
  await expect(box).toHaveCSS('background-size', 'cover');
  // In a file, the address begins at that file.
  await applies(page, /with “card”/);
  await pick(field(page, 'Picture behind it'), 'img/back 1.png');
  await expect(frame(page).locator('.card').nth(1)).toHaveCSS('background-image', /^url\("data:image\/png/);
  await save(page);
  expect(await htmlOf(page, made)).toContain('<div class="card" style="background-image: url(img/back%201.png); background-color: #ff0000; background-size: cover; background-position: center">');
  expect(await fileOf(page, made, 'css/site.css')).toBe(`${SITE}.card { background: #eeeeee; background-image: url(../img/back%201.png); background-size: cover; background-position: center }`);
});

test('the look of one element is given to others', async ({ page, newPage }) => {
  const made = await shop(page, newPage, SHOP.replace('</style>', 'a:hover { color: rgb(0, 100, 0) !important }\n</style>').replace('</body>', '<button>Go on</button><em>More</em></body>'));
  await select(page, frame(page).getByText('First'));
  await tab(page, 'Style');
  await enter(page, 'Text size', '30');
  await enter(page, 'Space inside', '8');
  await enter(page, 'Width', '300');
  await panel(page).getByRole('button', { name: 'Copy style' }).click();
  await frame(page).getByRole('button', { name: 'Go on' }).click();
  await frame(page).getByText('More').click({ modifiers: ['Shift'] });
  await panel(page).getByRole('button', { name: 'Paste style' }).click();
  await mouseAway(page);
  for (const element of [frame(page).getByRole('button', { name: 'Go on' }), frame(page).getByText('More')]) {
    await expect(element).toHaveCSS('color', 'rgb(0, 0, 200)');
    await expect(element).toHaveCSS('font-size', '30px');
    await expect(element).toHaveCSS('padding-left', '8px');
    // How large it is and where it stands belongs to each one.
    await expect(element).not.toHaveCSS('width', '300px');
  }
  await undo(page);
  await expect(frame(page).getByText('More')).toHaveCSS('font-size', '16px');
  await button(page, 'Redo').click();
  await save(page);
  const html = await htmlOf(page, made);
  expect(html).toContain('<button style="color: rgb(0, 0, 200); font-size: 30px; padding: 8px" class="look-1">Go on</button>');
  expect(html).toContain('.look-1:hover { color: rgb(0, 100, 0) !important; }');
});

test('a colour and a font are changed on the whole page', async ({ page, newPage }) => {
  const html = SHOP.replace('<h1>', '<h1 style="border-bottom: 1px solid #111111; font-family: Georgia, serif">').replace('rgb(1, 2, 3)', '#111');
  const made = await shop(page, newPage, html, { 'css/site.css': 'p { color: #111111; font: 14px Georgia, serif }' });
  const heading = frame(page).getByRole('heading');
  await expect(heading).toBeVisible();
  // Nothing has to be selected for that.
  await tab(page, 'Page');
  await expect(page.getByLabel('Colour #111111, used 3 times')).toHaveValue('#111111');
  await page.getByLabel('Colour #111111, used 3 times').fill('#aa0000');
  await expect(heading).toHaveCSS('color', 'rgb(170, 0, 0)');
  await expect(heading).toHaveCSS('border-bottom-color', 'rgb(170, 0, 0)');
  await expect(frame(page).getByText('One')).toHaveCSS('color', 'rgb(170, 0, 0)');
  await pick(page.getByLabel('Georgia, used 2 times'), 'Arial');
  await expect(heading).toHaveCSS('font-family', 'Arial, Helvetica, sans-serif');
  await expect(frame(page).getByText('One')).toHaveCSS('font-family', 'Arial, Helvetica, sans-serif');
  // One step each.
  await undo(page);
  await expect(frame(page).getByText('One')).toHaveCSS('font-family', 'Georgia, serif');
  await expect(heading).toHaveCSS('color', 'rgb(170, 0, 0)');
  // The colour of the company, where it is known.
  await button(page, 'Use the company’s colour for #aa0000').click();
  await expect(heading).not.toHaveCSS('color', 'rgb(170, 0, 0)');
  await expect(frame(page).getByText('One')).toHaveCSS('color', 'rgb(170, 0, 0)');
  await expect(page.getByText('It stays in 1 place: files do not know the company, and its colour is never see-through.')).toBeVisible();
  await checkPhone(page);
  await save(page);
  expect(await htmlOf(page, made)).toBe(html.replace('solid #111111', 'solid {{company.colour}}').replace('color: #111 ', 'color: {{company.colour}} '));
  expect(await fileOf(page, made, 'css/site.css')).toBe('p { color: #aa0000; font: 14px Georgia, serif }');
});

test('the colour of the company is one of the colours', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  await api(made.admin, 'PATCH', `/api/v1/companies/${made.company.id}`, { colour: '#1d4ed8' });
  await page.reload();
  await select(page, frame(page).getByRole('heading'));
  await tab(page, 'Style');
  await button(page, 'Use the company’s colour as text colour').click();
  await expect(frame(page).getByRole('heading')).toHaveCSS('color', 'rgb(29, 78, 216)');
  await expect(field(page, 'Text colour')).toHaveValue('#1d4ed8');
  // Files do not know it.
  await frame(page).getByText('One').click();
  await applies(page, /^Every text/);
  await expect(button(page, 'Use the company’s colour as text colour')).toHaveCount(0);
  await save(page);
  expect(await htmlOf(page, made)).toBe(SHOP.replace('<h1>', '<h1 style="color: {{company.colour}}">'));
});

test('in an email only what mail programs understand is offered', async ({ page, newPage }) => {
  const made = await world(page, newPage, '<p>x</p>');
  await api(page, 'PUT', `/api/v1${made.scenario}/email`, { subject: 'News', html: '<style>p { color: red }</style><p>Hello <a href="{{ link }}">here</a></p>', text: '' });
  await page.goto(`${made.scenario}/email`);
  await select(page, frame(page).getByText('Hello'));
  await tab(page, 'Style');
  for (const none of ['Applies to', 'Shadow', 'What stands in it', 'Second colour', 'Picture behind it']) await expect(field(page, none)).toHaveCount(0);
  for (const none of ['State', 'Screens']) await expect(page.getByRole('group', { name: none })).toHaveCount(0);
  await pick(field(page, 'Font'), 'Verdana');
  await pick(field(page, 'Weight'), 'Bold');
  await enter(page, 'Space around', '4');
  await tab(page, 'Email');
  await page.getByLabel(/^Colour #ff0000/).fill('#00ff00');
  await expect(frame(page).getByText('Hello')).toHaveCSS('color', 'rgb(0, 255, 0)');
  await save(page);
  expect((await api(page, 'GET', `/api/v1${made.scenario}/email`)).html).toBe('<style>p { color: #00ff00 }</style><p style="font-family: Verdana, Geneva, sans-serif; font-weight: 700; margin: 4px">Hello <a href="{{ link }}">here</a></p>');
});

test('a wrong value is not written, and a page with large styles stays quick', async ({ page, newPage }) => {
  const rules = Array.from({ length: 3000 }, (_, i) => `.c${i} > a:hover, .c${i} b { color: #${(i + 0x100000).toString(16)}; padding: 1px 2px }`).join('\n');
  await shop(page, newPage, SHOP.replace('</body>', `${'<div class="c1"><b>x</b> <i>y</i></div>\n'.repeat(2500)}</body>`), { 'css/site.css': rules });
  const heading = frame(page).getByRole('heading');
  await select(page, heading);
  await tab(page, 'Style');
  await expect(field(page, 'Applies to')).toBeVisible();
  await enter(page, 'Letters apart', 'wide; color: red');
  await expect(panel(page)).toContainText('Write a size such as 16 or 1.5em.');
  await applies(page, /^Every heading/);
  const start = Date.now();
  await enter(page, 'Letters apart', '3');
  await expect(heading).toHaveCSS('letter-spacing', '3px');
  expect(Date.now() - start).toBeLessThan(2500);
  // Selecting something else, with everything that is known about it.
  const { x, y } = await still(frame(page).getByText('First'));
  const click = Date.now();
  await page.mouse.click(x + 5, y + 5);
  await expect(part(page, 'Selected: link')).toBeVisible();
  expect(Date.now() - click).toBeLessThan(600);
});

test('two files are stored, also when the second one fails at first', async ({ page, newPage }) => {
  const html = SHOP.replace('css/site.css">', 'css/site.css"><link rel="stylesheet" href="css/two.css">');
  const made = await shop(page, newPage, html, { 'css/site.css': SITE, 'css/two.css': 'a { font-size: 11px }' });
  const one = frame(page).getByText('One');
  await select(page, one);
  await tab(page, 'Style');
  await applies(page, /^Every text/);
  await enter(page, 'Text size', '30');
  await frame(page).getByText('First').click();
  await applies(page, /^Every link/);
  await enter(page, 'Text size', '40');
  let [stored, fails] = [0, true];
  await page.route(/files\?path=css/, (route) => (fails && stored++ ? route.fulfill({ status: 409, contentType: 'application/problem+json', body: '{"title":"Conflict","detail":"Not now."}' }) : route.continue()));
  await button(page, 'Save').click();
  await expect(page.getByText('Not now.')).toBeVisible();
  // Nothing is lost by it, and the first file is the one that is there now.
  await one.click();
  await enter(page, 'Text size', '31');
  await expect(one).toHaveCSS('font-size', '31px');
  await expect(frame(page).getByText('First')).toHaveCSS('font-size', '40px');
  await applies(page, /^Every text/);
  await expect(field(page, 'Text size')).toHaveValue('30px');
  await enter(page, 'Text size', '32');
  fails = false;
  await save(page);
  expect(await fileOf(page, made, 'css/site.css')).toContain('font-size: 32px');
  expect(await fileOf(page, made, 'css/two.css')).toContain('font-size: 40px');
});

test('Undo does not bring back a file that was replaced', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  const one = frame(page).getByText('One');
  await select(page, one);
  await tab(page, 'Style');
  await applies(page, /^Every text/);
  await colour(page, 'Text colour', '#ff0000');
  await expect(one).toHaveCSS('color', 'rgb(255, 0, 0)');
  await save(page);
  await page.getByLabel('New file for css/site.css').setInputFiles({ name: 'site.css', mimeType: 'text/css', buffer: Buffer.from('p { color: rgb(0, 9, 0) }') });
  await expect(one).toHaveCSS('color', 'rgb(0, 9, 0)');
  await undo(page);
  await enter(page, 'Text size', '30');
  await expect(one).toHaveCSS('font-size', '30px');
  await expect(one).toHaveCSS('color', 'rgb(0, 9, 0)');
  await save(page);
  expect(await fileOf(page, made, 'css/site.css')).not.toContain('rgb(9, 9, 9)');
});

test('a rule that is taken away can be written again, and one that Style cannot change is shown in Code', async ({ page, newPage }) => {
  await shop(page, newPage, SHOP.replace('.card a', 'h1, h1:hover { color: rgb(1, 1, 1) !important }\n.card a'));
  const link = frame(page).getByText('First');
  await select(page, link);
  await tab(page, 'Style');
  await applies(page, '.card a · 2');
  await button(page, 'Text colour as before').click();
  await expect(link).not.toHaveCSS('color', 'rgb(0, 0, 200)');
  await expect(page.locator('.style > .v-select')).toContainText('.card a · 2');
  await colour(page, 'Text colour', '#00ff00');
  await expect(link).toHaveCSS('color', 'rgb(0, 255, 0)');

  await frame(page).getByRole('heading').click();
  await colour(page, 'Text colour', '#00ff00');
  await button(page, '“h1, h1:hover” counts more').click();
  await expect(code(page)).toBeFocused();
  await expect(code(page).locator('.cm-activeLine')).toContainText('h1, h1:hover');
});

test('phones stay chosen while somebody looks at another tab', async ({ page, newPage }) => {
  await shop(page, newPage);
  await select(page, frame(page).getByText('One'));
  await tab(page, 'Style');
  await choice(page, 'Screens', 'Phones');
  await tab(page, 'Element');
  await tab(page, 'Style');
  await expect(page.getByRole('group', { name: 'Screens' }).getByRole('button', { name: 'Phones' })).toHaveAttribute('aria-pressed', 'true');
  await choice(page, 'Screens', 'All');
  await expect(page.getByLabel('Width in pixels')).toHaveValue('1280');
  await choice(page, 'Screens', 'Phones');
  await tab(page, 'Element');
  await button(page, 'Desktop').click();
  await tab(page, 'Style');
  await expect(page.getByRole('group', { name: 'Screens' }).getByRole('button', { name: 'All' })).toHaveAttribute('aria-pressed', 'true');
});

test('a colour that only the finished page knows is no black one', async ({ page, newPage }) => {
  const html = SHOP.replace('.card { padding: 10px }', ':root { --o: 1; --rgb: 200 0 0 } .card { background-color: rgb(255 255 255 / var(--o)) } p { color: rgb(var(--rgb)) } em { color: oklch(0 0 0) }').replace('rgb(0, 0, 200)', '#000000');
  const made = await shop(page, newPage, html);
  await select(page, frame(page).getByText('One'));
  await page.keyboard.press('Escape');
  await tab(page, 'Style');
  await expect(field(page, 'Background')).toHaveValue('#ffffff');
  await tab(page, 'Page');
  await page.getByLabel('Colour #000000, used 2 times').fill('#336699');
  await expect(frame(page).getByText('First')).toHaveCSS('color', 'rgb(51, 102, 153)');
  await save(page);
  expect(await htmlOf(page, made)).toBe(html.replace('#000000', '#336699').replace('oklch(0 0 0)', '#336699'));
});

test('a see-through colour stays see-through', async ({ page, newPage }) => {
  await shop(page, newPage, SHOP.replace('<p>One', '<p style="color: rgba(255, 0, 0, 0.5)">One'));
  await select(page, frame(page).getByText('One'));
  await tab(page, 'Style');
  await colour(page, 'Text colour', '#0000ff');
  await expect(frame(page).getByText('One')).toHaveCSS('color', 'rgba(0, 0, 255, 0.5)');
});

test('a part of a value for several things is taken away', async ({ page, newPage }) => {
  const made = await shop(page, newPage, SHOP.replace('.card { padding: 10px }', '.card { padding: 10px; border: 2px solid #cccccc; background: #eeeeee url(img/a.png) no-repeat; font: 20px/2 Arial, serif }'), { 'css/site.css': SITE, 'img/a.png': png });
  const box = frame(page).locator('.card').first();
  await select(page, frame(page).getByText('One'));
  await page.keyboard.press('Escape');
  await tab(page, 'Style');
  await applies(page, /^All with “card”/);
  await pick(field(page, 'Border kind'), 'As before');
  await expect(box).toHaveCSS('border-top-style', 'none');
  await button(page, 'Background as before').click();
  await expect(box).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  await enter(page, 'Text size', '');
  await expect(box).toHaveCSS('font-size', '16px');
  await expect(box).toHaveCSS('line-height', '32px');
  await panel(page).getByRole('button', { name: 'Space inside for each side' }).click();
  await enter(page, 'Space inside: left', '');
  await expect(box).toHaveCSS('padding-left', '0px');
  await expect(box).toHaveCSS('padding-right', '10px');
  await save(page);
  expect(await htmlOf(page, made)).toContain('.card { padding-top: 10px; padding-right: 10px; padding-bottom: 10px; border-width: 2px; border-color: #cccccc; background-image: url("img/a.png"); background-repeat: no-repeat; font-style: normal; font-weight: normal; line-height: 2; font-family: Arial, serif }');
});

test('values that only the finished page knows are shown and copied', async ({ page, newPage }) => {
  await shop(page, newPage, SHOP.replace('.card a { color: rgb(0, 0, 200) }', ':root { --dark: rgb(10, 20, 30) } .card a { background: var(--dark); border: 1px solid var(--dark); border-top-width: 5px; color: rgb(0, 0, 200) } .card a:hover { background: var(--dark) } .card p:hover { background: var(--dark) }'));
  await select(page, frame(page).getByText('First'));
  await tab(page, 'Style');
  await panel(page).getByRole('button', { name: 'Copy style' }).click();
  await frame(page).getByRole('heading').click();
  await panel(page).getByRole('button', { name: 'Paste style' }).click();
  const heading = frame(page).getByRole('heading');
  await expect(heading).toHaveCSS('background-color', 'rgb(10, 20, 30)');
  await expect(heading).toHaveCSS('border-left-width', '1px');
  await expect(heading).toHaveCSS('border-top-width', '5px');
  await expect(heading).toHaveCSS('color', 'rgb(0, 0, 200)');
  await frame(page).getByText('Two').click();
  await choice(page, 'State', 'Hover');
  await mouseAway(page);
  await expect(frame(page).getByText('Two')).toHaveCSS('background-color', 'rgb(10, 20, 30)');
});

test('a file with styles that somebody else replaced holds nothing up', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  const one = frame(page).getByText('One');
  await select(page, one);
  await tab(page, 'Style');
  await applies(page, /^Every text/);
  await colour(page, 'Text colour', '#ff0000');
  await expect(one).toHaveCSS('color', 'rgb(255, 0, 0)');
  await frame(page).getByRole('heading').click();
  await enter(page, 'Text size', '50');
  await apiUpload(page, `${made.api}/files?path=css%2Fsite.css`, 'site.css', 'p { color: rgb(0, 9, 0) }');
  // The page is stored after its files, so the notice may be there first.
  await page.route(made.api.replace(/^/, '**'), async (route) => {
    if (route.request().method() === 'PATCH') await new Promise((done) => setTimeout(done, 700));
    await route.fallback();
  });
  await button(page, 'Save').click();
  const notice = page.getByRole('region', { name: 'There is a newer version of css/site.css' });
  await expect(notice).toBeVisible();
  // Everything else is saved, and theirs stays as it is.
  await expect.poll(() => htmlOf(page, made)).toContain('font-size: 50px');
  expect(await fileOf(page, made, 'css/site.css')).toBe('p { color: rgb(0, 9, 0) }');
  await notice.getByRole('button', { name: 'Load the newer version' }).click();
  await expect(one).toHaveCSS('color', 'rgb(0, 9, 0)');
  await expect(notice).toBeHidden();
  await expect(button(page, 'Save')).toBeDisabled();
  await undo(page);
  await expect(one).toHaveCSS('color', 'rgb(255, 0, 0)');
  await save(page);
  expect(await fileOf(page, made, 'css/site.css')).toContain('#ff0000');
});

test('a file with styles that somebody else removed is stored again', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  await select(page, frame(page).getByText('One'));
  await tab(page, 'Style');
  await applies(page, /^Every text/);
  await colour(page, 'Text colour', '#ff0000');
  await expect(frame(page).getByText('One')).toHaveCSS('color', 'rgb(255, 0, 0)');
  const files = await api(page, 'GET', `${made.api}/files`);
  await api(page, 'DELETE', `${made.api}/files/${files.find((f: { path: string }) => f.path === 'css/site.css').id}`);
  await save(page);
  expect(await fileOf(page, made, 'css/site.css')).toContain('#ff0000');
});

test('a file that says nothing any more can be saved', async ({ page, newPage }) => {
  const made = await shop(page, newPage, SHOP, { 'css/site.css': 'p { color: rgb(9, 9, 9) }' });
  await select(page, frame(page).getByText('One'));
  await tab(page, 'Style');
  await applies(page, /^Every text/);
  await button(page, 'Text colour as before').click();
  await expect(frame(page).getByText('One')).toHaveCSS('color', 'rgb(0, 0, 0)');
  await save(page);
  expect(await fileOf(page, made, 'css/site.css')).toBe('');
});

test('phones on a page are no matter for an email', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  await select(page, frame(page).getByText('One'));
  await tab(page, 'Style');
  await choice(page, 'Screens', 'Phones');
  await page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('link', { name: 'Own pages' }).click();
  await button(page, 'Write an email').click();
  await frame(page).getByText('Hello').click();
  await enter(page, 'Text size', '30');
  await expect(frame(page).getByText('Hello')).toHaveCSS('font-size', '30px');
  await save(page);
  const email = await api(page, 'GET', `${made.api.replace(/\/stages\/.*/, '')}/email`);
  expect(email.html).toContain('style="font-size: 30px"');
  expect(email.html).not.toContain('look-');
});

test('what somebody typed in a field of Style is saved, too', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  await select(page, frame(page).getByText('One'));
  await tab(page, 'Style');
  await field(page, 'Text size').click();
  await page.keyboard.type('30');
  await page.keyboard.press('Control+s');
  await expect.poll(() => htmlOf(page, made)).toContain('font-size: 30px');
  await field(page, 'Height').click();
  await page.keyboard.type('90');
  await expect(button(page, 'Save')).toBeEnabled();
  await save(page);
  expect(await htmlOf(page, made)).toContain('height: 90px');
});
