// Ready-made parts of pages and emails.
import type { Page } from '@playwright/test';
import { block, button, drag, frame, htmlOf, line, part, save, select, type, view, world } from './editing';
import { api, apiUpload, checkPhone, expect, login, newScenario, newUser, test, unique } from './helpers';

const PLAIN = '<!DOCTYPE html>\n<html><head><meta name="viewport" content="width=device-width"><title>Plain</title></head>\n<body>\n<p>Begin</p>\n</body></html>\n';
const READY = ['Header', 'Card', 'Three columns', 'Question', 'Scale 1 to 5', 'Contact form', 'Sign-in form', 'Code form', 'Notice', 'Footer'];
const MAILED = ['Header', 'Text with button', 'Two columns', 'Notice', 'Signature', 'Footer'];
const undo = (page: Page) => button(page, 'Undo').click();
const design = (url: string) => url.replace('view=code', 'view=design');
/** How far something reaches out of the page. */
const outside = (page: Page) => frame(page).locator('body').evaluate((body) => body.ownerDocument.documentElement.scrollWidth - body.ownerDocument.documentElement.clientWidth);
const ready = (page: Page) => part(page, 'Blocks and layers').getByRole('group', { name: 'Ready-made: blocks' });

test('ready-made parts make a whole page that fits on a phone', async ({ page, newPage }) => {
  const made = await world(page, newPage, PLAIN);
  await page.goto(design(made.url));
  await select(page, frame(page).getByText('Begin'));
  await expect(ready(page).getByRole('button')).toHaveText(READY);
  let count = await frame(page).locator('body > *').count();
  for (const name of READY) {
    await block(page, name).click();
    if (name !== 'Scale 1 to 5') {
      // Each one comes behind the one before.
      await expect(frame(page).locator('body > *')).toHaveCount(++count);
      continue;
    }
    // One more question belongs to the form of the first one, in front of its button.
    await expect(frame(page).locator('form > *')).toHaveCount(3);
    await expect(frame(page).locator('form > fieldset + button')).toHaveText('Send');
    await button(page, 'Select what is around it').click();
    await expect(part(page, 'Selected: form')).toBeVisible();
  }
  await expect(frame(page).locator('body > *').last()).toHaveText(made.company.name);
  await expect(frame(page).locator('form')).toHaveCount(4);
  await expect(part(page, 'To correct')).toHaveCount(0);
  await save(page);
  const { fields } = await api(page, 'GET', made.api);
  expect(fields.map((f: { name: string; label: string; handling: string }) => `${f.name}, ${f.label}: ${f.handling}`)).toEqual([
    'question, New question: keep', 'scale, New question: keep', 'name, Name: keep', 'email, Email address: keep', 'message, Message: keep',
    'username, User name: username', 'password, Password: password', 'code, Code: one_time_code',
  ]);
  await page.getByRole('group', { name: 'Size of the page' }).getByRole('button', { name: 'Phone' }).click();
  await expect.poll(() => frame(page).locator('body').evaluate(() => innerWidth)).toBe(390);
  expect(await outside(page)).toBe(0);
  // The answers of the scale stay beside each other there.
  const steps = await frame(page).locator('input[name=scale]').evaluateAll((all) => all.map((e) => Math.round(e.getBoundingClientRect().y)));
  expect(new Set(steps).size).toBe(1);
  await checkPhone(page);
});

test('a ready-made part is dragged to its place, and one step takes it back', async ({ page, newPage }) => {
  const made = await world(page, newPage, PLAIN.replace('<p>Begin</p>', '<p>Begin</p>\n<form><label for="a">A</label> <input id="a" name="username"><button>Go</button></form>\n<p>End</p>'));
  await page.goto(design(made.url));
  await expect(frame(page).getByText('End')).toBeVisible();
  await drag(page, block(page, 'Card'), frame(page).getByText('End'), [0.5, 0.1]);
  await expect(frame(page).locator('form + div h2')).toHaveText('New heading');
  await undo(page);
  await expect(frame(page).locator('h2')).toHaveCount(0);
  // In a form there is one already, and names stay apart.
  await drag(page, block(page, 'Sign-in form'), frame(page).getByRole('button', { name: 'Go' }), [0.05, 0.5]);
  await expect(frame(page).locator('form')).toHaveCount(1);
  await expect(frame(page).locator('form input')).toHaveCount(3);
  await expect(frame(page).locator('form button')).toHaveCount(1);
  await save(page);
  expect(await htmlOf(page, made)).toMatch(/name="username-2"/);
});

test('ready-made parts of emails pass the check for mail programs', async ({ page, newPage }) => {
  const made = await world(page, newPage, PLAIN);
  await page.goto(made.scenario);
  await button(page, 'Write an email').click();
  await expect(ready(page).getByRole('button')).toHaveText(MAILED);
  await select(page, frame(page).getByText('Hello'));
  for (const [i, name] of MAILED.entries()) {
    await block(page, name).click();
    await expect(frame(page).locator('body table[role=presentation][align=center]')).toHaveCount(i + 1);
  }
  await expect(part(page, 'To correct')).toHaveCount(0);
  await expect(frame(page).getByText('Kind regards')).toHaveCSS('font-family', 'Arial, sans-serif');
  await page.getByRole('group', { name: 'Size of the page' }).getByRole('button', { name: 'Phone' }).click();
  await expect.poll(() => frame(page).locator('body').evaluate(() => innerWidth)).toBe(390);
  expect(await outside(page)).toBe(0);
  await save(page);
  const { html } = await api(page, 'GET', `/api/v1${made.scenario}/email`);
  expect(html).toContain('mso-padding-alt');
});

// ---- blocks of one's own ----

const RED = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==';
const BLUE = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPj/HwADBwIAMCbHYQAAAABJRU5ErkJggg==';
const picture = (data: string) => Buffer.from(data, 'base64');
/** Its look stands in the page and in a file, for all, for the mouse and for phones. */
const CARD = `<!DOCTYPE html>
<html><head><meta name="viewport" content="width=device-width"><title>First</title><link rel="stylesheet" href="css/site.css">
<style>
:root { --line: 2px solid var(--dark, red); --dark: rgb(9, 8, 7) }
body { font: 16px/20px Georgia; color: rgb(50, 50, 50) }
main .card { border: var(--line); padding: 20px }
.card:hover h2 { color: rgb(200, 0, 0) }
#go:hover { background: rgb(0, 100, 0) }
input:checked + label { font-weight: 700 }
@media (max-width: 600px) { main .card { width: 200px } .card { padding: 4px } }
@media print { .card { display: none } }
</style></head>
<body>
<main><div class="card" id="prize">
  <img src="img/logo.png" alt="Logo">
  <h2>Win a prize</h2>
  <p>Only <b class="hot">today</b></p>
  <form><input type="radio" id="yes" name="yes" value="1"><label for="yes">Yes</label> <button id="go" class="btn">Go</button></form>
</div></main>
</body></html>
`;
const SITE = `.card { background: rgb(240, 250, 240) url("../img/back.png") no-repeat; width: 300px; padding: 50px }
.card h2 { margin: 0 0 9px; color: rgb(1, 2, 3) !important }
.btn { background: rgb(0, 0, 90); border: 0 }
.btn::before { content: "> "; color: rgb(5, 5, 5) }
.hot { color: rgb(250, 100, 0); padding: 0 var(--nothing) }
`;
/** Its rules are about the same elements, but the card brings a look of its own. */
const NEXT = `<!DOCTYPE html>
<html><head><meta name="viewport" content="width=device-width"><title>Second</title>
<style>* { box-sizing: border-box } body { font: 16px/20px Georgia; color: rgb(70, 0, 70) } h2 { margin: 40px; color: rgb(0, 0, 250); border-bottom: 9px solid } p { margin: 0; color: rgb(0, 9, 9) } button { padding: 30px } .card { display: none } .look-1 { top: 1px }</style></head>
<body>
<h1>Begin</h1>
<p id="yes">Middle</p>
<p>End</p>
</body></html>
`;
const LOOK = ['background-color', 'background-image', 'background-repeat', 'border-top', 'border-bottom', 'padding', 'margin', 'width', 'height', 'display', 'box-sizing'];
/** How each element of the card looks, and what the picture shows. A border that is not there has the colour of the text. */
const looks = (page: Page) =>
  frame(page).locator('[id^=prize]').evaluate((card, names) => [card, ...card.querySelectorAll('*')].map((e) => {
    const style = getComputedStyle(e);
    return [e.tagName, e.getAttribute('src'), getComputedStyle(e, '::before').content, ...names.map((n) => style.getPropertyValue(n).replace(/^0px none .*/, 'none'))].join(' | ');
  }), LOOK);
const own = (page: Page) => part(page, 'Blocks and layers').getByRole('group', { name: 'Your own: blocks' });
const keep = async (page: Page, name: string) => {
  await button(page, 'Keep as a block').click();
  await page.getByRole('dialog').getByLabel('Name').fill(name);
  await page.getByRole('dialog').getByRole('button', { name: 'Keep' }).click();
};
const phone = (page: Page, name: 'Phone' | 'Desktop') => page.getByRole('group', { name: 'Size of the page' }).getByRole('button', { name }).click();
/** The page with the card, and another scenario whose page has another picture with the name of its logo. */
async function cards(page: Page, newPage: () => Promise<Page>) {
  const made = await world(page, newPage, CARD);
  await apiUpload(page, `${made.api}/files?path=css/site.css`, 'site.css', SITE);
  await apiUpload(page, `${made.api}/files?path=img/logo.png`, 'logo.png', picture(RED));
  await apiUpload(page, `${made.api}/files?path=img/back.png`, 'back.png', picture(RED));
  const scenario = await newScenario(page, made.company, 'Another one');
  const { id } = await api(page, 'POST', `/api/v1${scenario}/import`, { name: 'Next', html: NEXT });
  const next = { ...made, scenario, stage: id, api: `/api/v1${scenario}/stages/${id}`, url: `${scenario}/pages/${id}?view=code` };
  await apiUpload(page, `${next.api}/files?path=img/logo.png`, 'logo.png', picture(BLUE));
  return { made, next };
}

test('a part of a page is kept with its whole look, and used in another scenario', async ({ page, newPage }) => {
  const { made, next } = await cards(page, newPage);
  await page.goto(design(made.url));
  await expect(own(page)).toContainText('Keep as a block');
  await select(page, frame(page).locator('.card'), { x: 3, y: 3 });
  const before = await looks(page);
  await phone(page, 'Phone');
  await expect.poll(() => frame(page).locator('body').evaluate(() => innerWidth)).toBe(390);
  const small = await looks(page);
  expect(small).not.toEqual(before);
  await phone(page, 'Desktop');
  await keep(page, 'Prize card');
  await expect(own(page).getByRole('button', { name: 'Prize card', exact: true })).toBeVisible();
  // The page itself stays as it was.
  await expect(button(page, 'Save')).toBeDisabled();
  expect(await htmlOf(page, made)).toBe(CARD);

  await page.goto(design(next.url));
  await select(page, frame(page).getByText('Middle'));
  await block(page, 'Prize card').click();
  const card = frame(page).locator('p + [id^=prize]');
  await expect(card).toBeVisible();
  await expect(part(page, 'Selected: box')).toBeVisible();
  expect(await looks(page)).toEqual(before);
  // Fonts and the colour of texts come from the page, unless the block says something about them.
  await expect(card).toHaveCSS('color', 'rgb(70, 0, 70)');
  await expect(card.locator('p')).toHaveCSS('color', 'rgb(0, 9, 9)');
  await expect(card.locator('b')).toHaveCSS('color', 'rgb(250, 100, 0)');
  await expect(card.locator('h2')).toHaveCSS('color', 'rgb(1, 2, 3)');
  // What an !important kept from changing under the mouse still does not.
  await card.hover({ position: { x: 3, y: 3 } });
  await expect(card.locator('h2')).toHaveCSS('color', 'rgb(1, 2, 3)');
  await card.getByRole('button').hover();
  await expect(card.getByRole('button')).toHaveCSS('background-color', 'rgb(0, 100, 0)');
  await frame(page).getByText('End').hover();
  // Names of the page stay apart, and labels find their field.
  await expect(card.locator('input')).toHaveAttribute('id', 'yes-2');
  await expect(card.locator('label')).toHaveAttribute('for', 'yes-2');
  await phone(page, 'Phone');
  await expect.poll(() => frame(page).locator('body').evaluate(() => innerWidth)).toBe(390);
  expect(await looks(page)).toEqual(small);
  await phone(page, 'Desktop');

  // One step takes it away, and one brings it back.
  await undo(page);
  await expect(frame(page).locator('h2')).toHaveCount(0);
  await expect(button(page, 'Undo')).toBeDisabled();
  await expect(button(page, 'Save')).toBeDisabled();
  await button(page, 'Redo').click();
  await expect(card).toBeVisible();
  await expect(part(page, 'To correct')).toHaveCount(0);
  await save(page);
  await expect.poll(() => htmlOf(page, next)).toContain('src="prize-card/img/logo.png"');
  const html = await htmlOf(page, next);
  expect(html).not.toMatch(/var\(|class="(card|btn|hot)"|print/);
  // A visitor sees the same as in Design, also a label that belongs to what is chosen.
  const visitor = await newPage();
  await visitor.setContent(html);
  const label = visitor.locator('label');
  await expect(label).toHaveCSS('font-weight', '400');
  await visitor.locator('input').check();
  await expect(label).toHaveCSS('font-weight', '700');
});

test('a block comes to the place where it was let go of, however late', async ({ page, newPage }) => {
  const { made, next } = await cards(page, newPage);
  await api(page, 'POST', `${made.api}/blocks`, { name: 'Late card', html: '<div id="prize"><h2>Late</h2></div>' });
  await page.goto(design(next.url));
  let go = () => {};
  let fails = false;
  await page.route('**/use', async (route) => {
    await new Promise<void>((resolve) => (go = resolve));
    if (fails) await route.fulfill({ status: 409, json: { detail: 'Somebody changed the files here in the same moment. Try again.' } });
    else await route.continue();
  });
  await expect(frame(page).getByText('End')).toBeVisible();
  await drag(page, block(page, 'Late card'), frame(page).getByText('End'), [0.5, 0.1]);
  await expect(block(page, 'Late card')).toHaveAttribute('aria-busy', 'true');
  // Meanwhile the page goes on.
  await select(page, frame(page).getByText('Begin'));
  await block(page, 'Text').click();
  await expect(frame(page).getByText('New text')).toBeVisible();
  await page.keyboard.type('While it is ');
  go();
  // Nobody is torn out of their sentence.
  await page.waitForTimeout(300);
  await page.keyboard.type('on its way');
  await expect(frame(page).locator('#prize')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(frame(page).locator('#yes + #prize')).toHaveText('Late');
  await expect(frame(page).locator('h1 + p')).toHaveText('While it is on its way');
  await expect(block(page, 'Late card')).not.toHaveAttribute('aria-busy', 'true');
  await undo(page);
  await expect(frame(page).locator('#prize')).toHaveCount(0);
  await expect(frame(page).locator('h1 + p')).toHaveText('While it is on its way');

  fails = true;
  await block(page, 'Late card').click();
  await expect(block(page, 'Late card')).toHaveAttribute('aria-busy', 'true');
  go();
  await expect(page.getByText('Somebody changed the files here in the same moment. Try again.')).toBeVisible();
  await expect(frame(page).locator('#prize')).toHaveCount(0);
  await expect(frame(page).locator('h1 + p')).toHaveText('While it is on its way');
  // The place is gone when the answer comes.
  fails = false;
  await select(page, frame(page).locator('#yes'));
  await block(page, 'Late card').click();
  await expect(block(page, 'Late card')).toHaveAttribute('aria-busy', 'true');
  await button(page, 'Remove').click();
  await expect(frame(page).locator('#yes')).toHaveCount(0);
  go();
  await expect(page.getByText('It cannot stand there.')).toBeVisible();
  await expect(frame(page).locator('#prize')).toHaveCount(0);
});

test('own blocks are renamed and removed, and those of the library are there for all', async ({ page, newPage }) => {
  const { made, next } = await cards(page, newPage);
  const editor = await newUser(made.admin, { is_library_editor: true });
  const ed = await newPage();
  await login(ed, editor.username, editor.password);
  const { id } = await api(ed, 'POST', '/api/v1/library', { name: unique('Entry') });
  const { id: stage } = await api(ed, 'POST', `/api/v1/scenarios/${id}/import`, { name: 'Page', html: NEXT });
  const shared = unique('Shared');
  await api(ed, 'POST', `/api/v1/scenarios/${id}/stages/${stage}/blocks`, { name: shared, html: '<p>For all</p>' });
  await page.goto(design(made.url));
  const options = (name: string) => own(page).getByRole('button', { name: `Actions for ${name}`, exact: true });
  await expect(block(page, shared)).toBeVisible();
  // There is none of their own yet.
  await expect(own(page)).toContainText('Keep as a block');
  await expect(options(shared)).toHaveCount(0);

  await select(page, frame(page).locator('h2'));
  await keep(page, 'Title');
  await expect(block(page, 'Title')).toBeVisible();
  await button(page, 'Keep as a block').click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Name').fill('title');
  await dialog.getByRole('button', { name: 'Keep' }).click();
  await expect(dialog.getByText('There is a block with this name already. Choose another name.')).toBeVisible();
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await options('Title').click();
  await page.getByRole('menuitem', { name: 'Rename' }).click();
  await expect(dialog.getByLabel('Name')).toHaveValue('Title');
  await dialog.getByLabel('Name').fill('Headline');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(block(page, 'Headline')).toBeVisible();
  await expect(block(page, 'Title')).toHaveCount(0);

  // It stands in the list of every page of this company, until somebody removes it.
  await page.goto(design(next.url));
  await options('Headline').click();
  await page.getByRole('menuitem', { name: 'Remove' }).click();
  await dialog.getByRole('button', { name: 'Remove' }).click();
  await expect(block(page, 'Headline')).toHaveCount(0);
  await checkPhone(page);

  // Emails have blocks of their own.
  await page.goto(made.scenario);
  await button(page, 'Write an email').click();
  await expect(own(page)).toContainText('Keep as a block');
  await select(page, frame(page).getByText('Hello'));
  await keep(page, 'Greeting');
  await block(page, 'Greeting').click();
  await expect(frame(page).getByText('Hello')).toHaveCount(2);
  await expect(part(page, 'To correct')).toHaveCount(0);
  await save(page);
  const { html } = await api(page, 'GET', `/api/v1${made.scenario}/email`);
  expect(html).not.toContain('revert');
});

test('a block keeps what the mouse changes in it, the colour of the company, and its look when it is kept again', async ({ page, newPage }) => {
  const made = await world(page, newPage, `<!DOCTYPE html>
<html><head><title>One</title><style>
.card:hover .more { padding-left: 30px }
.card.card { color: {{ company.colour }}; padding: 10px }
main:hover .more { margin-left: 70px }
.more { padding-left: 5px; border-left: 3px solid rgb(1, 1, 1) }
.more:not(.x) { border-left-width: 4px }
#c { background: rgb(250, 250, 0) !important; background-color: rgb(1, 1, 1) }
</style></head><body><main><div class="card" id="c" style="top: 1px; background: red"><style>.more { height: 50px }</style><p class="more">More</p></div></main>
<p>Behind</p><p class="look-3">Last</p></body></html>`);
  const url = design(made.url);
  await page.goto(url);
  const more = frame(page).getByText('More', { exact: true });
  const [first, second] = [more.first(), more.last()];
  const away = () => frame(page).getByText('Last').hover();
  await select(page, frame(page).locator('#c'), { x: 200, y: 3 });
  const colour = await frame(page).locator('#c').evaluate((e) => getComputedStyle(e).color);
  await keep(page, 'Mouse card');
  await expect(block(page, 'Mouse card')).toBeVisible();
  await select(page, frame(page).getByText('Behind'));
  await block(page, 'Mouse card').click();
  await expect(more).toHaveCount(2);
  const same = async () => {
    await away();
    await expect(second).toHaveCSS('padding-left', '5px');
    await expect(second).toHaveCSS('height', '50px');
    await expect(second).toHaveCSS('border-left', '4px solid rgb(1, 1, 1)');
    await expect(second.locator('..')).toHaveCSS('background-color', 'rgb(250, 250, 0)');
    await expect(second.locator('..')).toHaveCSS('color', colour);
    await second.hover();
    await expect(second).toHaveCSS('padding-left', '30px');
    // What is around the card on the first page is not around it here.
    await expect(second).toHaveCSS('margin-left', '0px');
    await expect(first).toHaveCSS('padding-left', '5px');
  };
  await same();
  await expect(second.locator('..').locator('style')).toHaveCount(0);
  await save(page);
  await expect.poll(() => htmlOf(page, made)).toContain('look-4');
  const html = await htmlOf(page, made);
  expect(html).toContain('color: {{ company.colour }}');
  expect(html).not.toContain('class="look-3 ');

  // The part that came from a block becomes one again.
  await select(page, second.locator('..'), { x: 200, y: 3 });
  await keep(page, 'Again');
  await expect(block(page, 'Again')).toBeVisible();
  await button(page, 'Remove').click();
  await expect(more).toHaveCount(1);
  await select(page, frame(page).getByText('Behind'));
  await block(page, 'Again').click();
  await expect(more).toHaveCount(2);
  await same();
});

test('a part is kept only when everything that says how it looks can be read', async ({ page, newPage }) => {
  const { made } = await cards(page, newPage);
  let broken = true;
  await page.route(/\/files\/[\w-]+$/, (route) => (broken && route.request().method() === 'GET' ? route.fulfill({ status: 409, json: { detail: 'Try again later.' } }) : route.continue()));
  await page.goto(design(made.url));
  await select(page, frame(page).locator('h2'));
  await keep(page, 'Title');
  const dialog = page.getByRole('dialog');
  await expect(page.getByText('The file css/site.css says how this part looks, and it cannot be read. Upload it again.')).toBeVisible();
  await expect(dialog).toBeVisible();
  await expect(block(page, 'Title')).toHaveCount(0);
  broken = false;
  await dialog.getByRole('button', { name: 'Keep' }).click();
  await expect(block(page, 'Title')).toBeVisible();
});

/** Holds back the answer for each block that is used, until the test lets it go. */
async function heldBack(page: Page) {
  const waiting: (() => void)[] = [];
  await page.route('**/use', async (route) => {
    await new Promise<void>((resolve) => waiting.push(resolve));
    await route.continue();
  });
  return async () => {
    await expect.poll(() => waiting.length).toBeGreaterThan(0);
    waiting.splice(0).forEach((go) => go());
  };
}
const onWay = async (page: Page, name: string, is = true) => (is ? expect(block(page, name)).toHaveAttribute('aria-busy', 'true') : expect(block(page, name)).not.toHaveAttribute('aria-busy', 'true'));
const order = (page: Page) => frame(page).locator('body').evaluate((e) => (e as HTMLElement).innerText.split(/\s*\n\s*/).filter(Boolean));
async function lists(page: Page, newPage: () => Promise<Page>, html: string, blocks: Record<string, string>) {
  const made = await world(page, newPage, html);
  for (const [name, html] of Object.entries(blocks)) await api(page, 'POST', `${made.api}/blocks`, { name, html });
  await page.goto(design(made.url));
  await expect(frame(page).getByText('First')).toBeVisible();
  return made;
}
const LATE = { 'Late card': '<div class="late">Late</div>' };

test('a block that comes late leaves whoever types beside the page alone', async ({ page, newPage }) => {
  const made = await lists(page, newPage, '<p>First</p>\n<p>Last</p>', LATE);
  const go = await heldBack(page);
  await select(page, frame(page).getByText('First'));
  await block(page, 'Late card').click();
  const text = part(page, /^Selected/).getByLabel('Text', { exact: true });
  await text.fill('First is ');
  await go();
  await page.waitForTimeout(500);
  await page.keyboard.type('typed');
  await expect(text).toHaveValue('First is typed');
  await onWay(page, 'Late card');
  await text.press('Tab');
  await expect.poll(() => order(page)).toEqual(['First is typed', 'Late', 'Last']);
  await onWay(page, 'Late card', false);

  // In Code nobody is torn out of their line either.
  await view(page, 'Code');
  await type(page, 'First is typed', '<!-- one -->');
  await page.getByRole('tab', { name: 'Blocks', exact: true }).click();
  await block(page, 'Late card').click();
  await line(page, 'Last').click();
  await page.keyboard.press('End');
  await page.keyboard.type('<b>two');
  await go();
  await onWay(page, 'Late card', false);
  await page.keyboard.type(' three</b>');
  await save(page);
  await expect.poll(() => htmlOf(page, made)).toContain('<p>Last</p><b>two three</b>');
  expect((await htmlOf(page, made)).match(/class="late"/g)).toHaveLength(2);
});

test('what is kept is what was selected, also when another block comes meanwhile', async ({ page, newPage }) => {
  await lists(page, newPage, '<p>First</p>\n<h2>Title</h2>', LATE);
  const go = await heldBack(page);
  await select(page, frame(page).locator('h2'));
  await block(page, 'Late card').click();
  await button(page, 'Keep as a block').click();
  await page.getByRole('dialog').getByLabel('Name').fill('My title');
  await go();
  await page.waitForTimeout(500);
  const sent = page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/blocks'));
  await page.getByRole('dialog').getByRole('button', { name: 'Keep' }).click();
  expect((await sent).postDataJSON()).toEqual({ name: 'My title', html: '<h2>Title</h2>' });
  await expect.poll(() => order(page)).toEqual(['First', 'Title', 'Late']);
});

test('a block goes only where it was let go of, also when that place changes meanwhile', async ({ page, newPage }) => {
  await lists(page, newPage, '<p>First</p><div id="one" style="padding: 20px"><p>One</p></div><div id="two"><p>Two</p></div><p>Three</p><p>Four</p>', LATE);
  const go = await heldBack(page);
  const late = block(page, 'Late card');
  // Its box is gone.
  await drag(page, late, frame(page).getByText('One'), [0.5, 0.95]);
  await onWay(page, 'Late card');
  await select(page, frame(page).locator('#one'), { x: 5, y: 5 });
  await button(page, 'Remove').click();
  await expect(frame(page).locator('#one')).toHaveCount(0);
  await go();
  await expect(page.getByText('It cannot stand there.')).toBeVisible();
  expect(await order(page)).toEqual(['First', 'Two', 'Three', 'Four']);
  // What stood behind that place is gone, but the place is still there.
  await drag(page, late, frame(page).getByText('Three'), [0.5, 0.05]);
  await onWay(page, 'Late card');
  await select(page, frame(page).getByText('Three'));
  await button(page, 'Remove').click();
  await expect(frame(page).getByText('Three')).toHaveCount(0);
  await go();
  await expect.poll(() => order(page)).toEqual(['First', 'Two', 'Late', 'Four']);
  await button(page, 'Undo').click();
  await button(page, 'Undo').click();
  await expect.poll(() => order(page)).toEqual(['First', 'Two', 'Three', 'Four']);
  // What it goes behind was moved.
  await select(page, frame(page).getByText('Three'));
  await late.click();
  await button(page, 'Move down').click();
  await expect.poll(() => order(page)).toEqual(['First', 'Two', 'Four', 'Three']);
  await go();
  await expect.poll(() => order(page)).toEqual(['First', 'Two', 'Four', 'Three', 'Late']);
});

test('blocks come in the order in which somebody clicked them, with all of their files', async ({ page, newPage }) => {
  const made = await lists(page, newPage, '<p>First</p><p>Last</p>', { One: '<p>One</p>', Two: '<p>Two</p>' });
  await apiUpload(page, `${made.api}/files?path=logo.png`, 'logo.png', picture(RED));
  await api(page, 'POST', `${made.api}/blocks`, { name: 'Logo', html: '<div>Logo <img src="logo.png" alt=""></div>' });
  for (const { id } of await api(page, 'GET', `${made.api}/files`)) await api(page, 'DELETE', `${made.api}/files/${id}`);
  await page.reload();
  await select(page, frame(page).getByText('First'));
  await block(page, 'One').click();
  await block(page, 'Two').click();
  await expect.poll(() => order(page)).toEqual(['First', 'One', 'Two', 'Last']);
  // The answer to Save was written before the block brought its picture.
  let go = () => {};
  await page.route(`**${made.api}`, async (route) => {
    if (route.request().method() !== 'PATCH') return route.continue();
    const response = await route.fetch();
    await new Promise<void>((resolve) => (go = resolve));
    await route.fulfill({ response });
  });
  await button(page, 'Save').click();
  await page.waitForTimeout(300);
  await block(page, 'Logo').click();
  await expect(part(page, 'Files of this page')).toContainText('logo.png');
  go();
  await expect.poll(() => order(page)).toEqual(['First', 'One', 'Two', 'Logo', 'Last']);
  await page.waitForTimeout(500);
  await expect(part(page, 'Files of this page')).toContainText('logo.png');
});

test('a point of a list or a row of a table is a block, too', async ({ page, newPage }) => {
  await lists(page, newPage, '<p>First</p><ul><li>One</li><li>Two</li></ul>', {});
  await select(page, frame(page).getByText('Two'));
  await keep(page, 'Point');
  await expect(block(page, 'Point')).toBeVisible();
  await drag(page, block(page, 'Point'), frame(page).getByText('One'), [0.5, 0.05]);
  await expect(frame(page).locator('li')).toHaveText(['Two', 'One', 'Two']);
  await select(page, frame(page).getByText('First'));
  await block(page, 'Point').click();
  await expect(page.getByText('This block cannot stand behind what is selected. Select something else, or drag it to its place.')).toBeVisible();
  await expect(frame(page).locator('li')).toHaveCount(3);
});

test('somebody who keeps a block is told what could not come along', async ({ page, newPage }) => {
  await lists(page, newPage, '<style>.a:has(.b:hover) { color: red }</style><p>First</p><div class="a"><b class="b">Bold</b></div>', {});
  await select(page, frame(page).getByText('Bold'));
  await page.keyboard.press('Escape');
  await expect(part(page, 'Selected: box')).toBeVisible();
  await keep(page, 'Box');
  await expect(page.getByText('“Box” is one of your blocks now. Not everything that this rule says could come along: .a:has(.b:hover)')).toBeVisible();
});
