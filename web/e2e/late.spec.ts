// The page in Design comes from the server, so it is a little older than its text. Here it comes very late.
import type { Page } from '@playwright/test';
import { button, DESIGN, frame, htmlOf, type Made, panel, openFile, part, save, select, tab, view, world, write } from './editing';
import { api, apiUpload, expect, largeWindow, login, newAccounts, newScenario, png, test } from './helpers';

const design = (made: Made) => made.url.replace('?view=code', '');
const writing = (page: Page) => frame(page).locator('[contenteditable=true]');
const FOUR = '<p>One</p>\n<p>Two</p>\n<p>Three</p>\n<p>Four</p>\n';
const body = (page: Page) => frame(page).locator('body > p');
/** From now on no changed page comes to Design, until the answer is called. */
async function hold(page: Page) {
  let go = () => {};
  const gate = new Promise<void>((done) => (go = done));
  await page.route('**/view', async (route) => {
    await gate;
    await route.continue();
  });
  return go;
}

test('typing goes on while the page is saved', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  await page.goto(design(made));
  const heading = frame(page).getByRole('heading');
  await write(page, heading);
  await page.keyboard.type(' A');
  let go = await hold(page);
  await page.keyboard.press('Control+s');
  await page.keyboard.type('B');
  await page.keyboard.press('Backspace');
  await page.keyboard.type('C');
  await expect(heading).toHaveText('Sign in AC');
  go();
  await save(page);
  expect(await htmlOf(page, made)).toContain('<h1>Sign in AC</h1>');
  // Also when nothing is left of what was typed.
  await page.keyboard.type('x');
  await page.keyboard.press('Backspace');
  await page.keyboard.press('Control+s');
  await page.keyboard.type('D');
  await expect(heading).toHaveText('Sign in ACD');
  // Undo goes back over what was saved, too.
  await page.keyboard.press('Control+s');
  await expect(button(page, 'Save')).toBeDisabled();
  await page.keyboard.press('Control+z');
  await expect(heading).toHaveText('Sign in AC');
  await save(page);

  // A new paragraph is a place of its own.
  const words = frame(page).getByText('Please');
  await write(page, words);
  await page.keyboard.press('Enter');
  go = await hold(page);
  await page.keyboard.press('Control+s');
  await page.keyboard.type('Second');
  await page.keyboard.press('Control+s');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Third');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('End');
  await page.keyboard.press('Control+s');
  await page.keyboard.type('!');
  go();
  await page.keyboard.press('Escape');
  await save(page);
  expect(await htmlOf(page, made)).toContain('{{first_name}}.</p>\n<p>Second!</p>\n<p>Third</p>\n<img');
});

test('a click counts at once, whatever is still on its way', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  await page.goto(design(made));
  await write(page, frame(page).getByRole('heading'));
  await page.keyboard.type(' A');
  const go = await hold(page);
  await page.keyboard.press('Control+s');
  await frame(page).getByText('Help').click();
  await expect(panel(page)).toContainText('Selected: link');
  go();
  await expect(frame(page).getByRole('heading')).toHaveText('Sign in A');
  await expect(frame(page).locator('[data-picked]')).toHaveText('Help');
  await expect(panel(page)).toContainText('Selected: link');
  await expect(writing(page)).toHaveCount(0);
});

test('what was typed on the page is kept when something beside it is used', async ({ page, newPage }) => {
  const made = await world(page, newPage, FOUR);
  await page.goto(design(made));
  await write(page, body(page).first());
  await page.keyboard.type(' A');
  const text = panel(page).getByLabel('Text', { exact: true });
  await text.click();
  await expect(text).toHaveValue('One A');
  await expect(writing(page)).toHaveCount(0);
  await text.fill('One B');
  await text.press('Tab');
  await expect(body(page)).toHaveText(['One B', 'Two', 'Three', 'Four']);
  await write(page, body(page).first());
  await page.keyboard.press('Enter');
  await page.keyboard.type('New');
  await text.click();
  await text.fill('Newer');
  await text.press('Tab');
  await expect(body(page)).toHaveText(['One B', 'Newer', 'Two', 'Three', 'Four']);
  await page.getByRole('tab', { name: 'Layers' }).click();
  await write(page, body(page).first());
  await page.keyboard.type('!');
  await page.getByRole('treeitem', { name: 'Three' }).click();
  await expect(text).toHaveValue('Three');
  await expect(body(page).first()).toHaveText('One B!');
  await save(page);

  // Somebody else saves meanwhile: the own words are one step back.
  const now = await api(page, 'GET', made.api);
  await api(page, 'PATCH', made.api, { version: now.version, html: now.html.replace('Four', 'Theirs') });
  await write(page, body(page).first());
  await page.keyboard.type(' and mine');
  await button(page, 'Save').click();
  const notice = part(page, 'There is a newer version of this page');
  await page.keyboard.type(' too');
  await notice.getByRole('button', { name: 'Load the newer version' }).click();
  await expect(body(page).last()).toHaveText('Theirs');
  await expect(body(page).first()).toHaveText('One B!');
  await button(page, 'Undo').click();
  await expect(body(page).first()).toHaveText('One B! and mine too');
});

test('beside an older page, the right element is selected', async ({ page, newPage }) => {
  const made = await world(page, newPage, FOUR);
  await page.goto(design(made));
  await select(page, body(page).first());
  const text = panel(page).getByLabel('Text', { exact: true });
  const go = await hold(page);
  await tab(page, 'Style');
  await panel(page).getByLabel('Text colour', { exact: true }).fill('#ff0000');
  await tab(page, 'Element');
  await button(page, 'Next').click();
  await expect(text).toHaveValue('Two');
  await page.getByRole('tab', { name: 'Layers' }).click();
  const layer = (name: string) => page.getByRole('treeitem', { name });
  await layer('Four').click();
  await expect(text).toHaveValue('Four');
  await layer('Three').press('ArrowUp');
  await expect(text).toHaveValue('Three');
  await layer('Three').press('Delete');
  await layer('Four').click();
  await expect(text).toHaveValue('Four');
  go();
  await expect(body(page)).toHaveText(['One', 'Two', 'Four']);
  await expect(frame(page).locator('[data-picked]')).toHaveText('Four');
});

test('Undo before the page is back changes nothing else', async ({ page, newPage }) => {
  const made = await world(page, newPage, FOUR);
  await page.goto(design(made));
  await select(page, body(page).first());
  const go = await hold(page);
  await page.keyboard.press('Delete');
  await page.keyboard.press('Control+z');
  await page.keyboard.press('Enter');
  await expect(writing(page)).toHaveText('One');
  await page.keyboard.type('!');
  await page.keyboard.press('Escape');
  await expect(panel(page).getByLabel('Text', { exact: true })).toHaveValue('One!');
  // What is undone is not on the page any more, although no other page came.
  await button(page, 'Undo').click();
  await expect(body(page)).toHaveText(['One', 'Two', 'Three', 'Four']);
  go();
  await expect(body(page)).toHaveText(['One', 'Two', 'Three', 'Four']);
  await expect(button(page, 'Save')).toBeDisabled();
});

test('the links of an email wait for nothing that is typed meanwhile', async ({ page, newPage }) => {
  await largeWindow(page);
  const accounts = await newAccounts(newPage);
  await login(page, accounts.operator.username, accounts.operator.password);
  const scenario = await newScenario(page, accounts.company, 'News');
  await api(page, 'PUT', `/api/v1${scenario}/email`, { subject: 'News', html: '<p>Read this</p>\n<a href="{{ link }}">Start</a>\n<a href="https://example.com/">More</a>\n', text: '' });
  await page.goto(`${scenario}/email`);
  const words = frame(page).getByText('Read this');
  await write(page, words);
  await page.keyboard.type(' now');
  const links = part(page, 'Links');
  // Slow, and somebody goes on meanwhile.
  let go = () => {};
  await page.route('**/links', async (route) => {
    await new Promise<void>((done) => (go = done));
    await route.continue();
  });
  const asked = page.waitForRequest('**/links');
  await links.getByRole('button', { name: 'Point all links at the campaign' }).click();
  expect((await asked).postDataJSON().html).toContain('Read this now');
  await write(page, words);
  await page.keyboard.type(' please');
  go();
  await expect(page.getByText('The email was changed meanwhile.')).toBeVisible();
  await expect(words).toHaveText('Read this now please');
  await page.unrouteAll({ behavior: 'wait' });
  await links.getByRole('button', { name: 'Point all links at the campaign' }).click();
  await expect(links.getByText('The first page of the campaign')).toHaveCount(2);
  await expect(words).toHaveText('Read this now please');
});

test('a picture goes to the one it was chosen for, or nowhere', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  const before = await htmlOf(page, made);
  await page.goto(design(made));
  await select(page, frame(page).locator('img'));
  let go = () => {};
  await page.route('**/files?**', async (route) => {
    await new Promise<void>((done) => (go = done));
    await route.continue();
  });
  const sent = page.waitForRequest('**/files?**');
  await panel(page).getByLabel('New picture').setInputFiles({ name: 'New logo.png', mimeType: 'image/png', buffer: png });
  await sent;
  await frame(page).getByRole('heading').click();
  await expect(panel(page)).toContainText('Selected: heading');
  const stored = page.waitForResponse('**/files?**');
  go();
  await stored;
  await expect(part(page, 'Files')).toContainText('New-logo.png');
  await frame(page).getByText('Help').click();
  await expect(panel(page)).toContainText('Selected: link');
  await expect(button(page, 'Save')).toBeDisabled();
  expect(await htmlOf(page, made)).toBe(before);
});

test('what the server says about a change counts, even when a file with styles is opened meanwhile', async ({ page, newPage }) => {
  const made = await world(page, newPage, `<!DOCTYPE html><html><head><link rel="stylesheet" href="a.css"></head><body>${FOUR}</body></html>`);
  await apiUpload(page, `${made.api}/files?path=a.css`, 'a.css', 'p { color: rgb(1, 1, 1) }');
  await page.goto(design(made));
  await select(page, body(page).first());
  const go = await hold(page);
  await page.getByRole('button', { name: 'Field', exact: true }).click();
  const read = page.waitForResponse((r) => /\/files\/[\w-]+$/.test(r.url()));
  await tab(page, 'Style');
  await (await read).finished();
  go();
  await expect(page.getByRole('region', { name: 'Fields on this page' }).locator('button.mono')).toHaveCount(1);
});

test('looks are changed only when all styles are there', async ({ page, newPage }) => {
  const made = await world(page, newPage, `<!DOCTYPE html><html><head><link rel="stylesheet" href="a.css"></head><body>${FOUR}</body></html>`);
  await apiUpload(page, `${made.api}/files?path=a.css`, 'a.css', 'p { color: #111111 }');
  let go = () => {};
  const gate = new Promise<void>((done) => (go = done));
  await page.route(/\/files\/[\w-]+$/, async (route) => {
    await gate;
    await route.continue();
  });
  await page.goto(design(made));
  await select(page, body(page).first());
  await tab(page, 'Page');
  await expect(panel(page)).toContainText('Reading the styles of this page');
  await tab(page, 'Style');
  await expect(panel(page)).toContainText('Reading the styles of this page');
  await expect(panel(page).getByLabel('Text size', { exact: true })).toBeHidden();
  go();
  await expect(panel(page).getByLabel('Text size', { exact: true })).toBeVisible();
  await tab(page, 'Page');
  await expect(panel(page).getByLabel('Colour #111111, used once')).toBeVisible();
});

test('a file with styles that cannot be read is asked for once', async ({ page, newPage }) => {
  const made = await world(page, newPage, `<!DOCTYPE html><html><head><link rel="stylesheet" href="a.css"></head><body>${FOUR}</body></html>`);
  await apiUpload(page, `${made.api}/files?path=a.css`, 'a.css', 'p { color: rgb(1, 1, 1) }');
  let asked = 0;
  await page.route(/\/files\/[\w-]+$/, (route) => {
    asked++;
    return route.fulfill({ status: 409, contentType: 'application/problem+json', body: '{"title":"Conflict","detail":"The file cannot be read."}' });
  });
  await page.goto(design(made));
  await select(page, body(page).first());
  await tab(page, 'Style');
  await expect(page.getByText('The file cannot be read.')).toBeVisible();
  for (const size of ['20', '30', '40']) {
    await panel(page).getByLabel('Text size', { exact: true }).fill(size);
    await page.keyboard.press('Enter');
    await expect(body(page).first()).toHaveCSS('font-size', `${size}px`);
  }
  expect(asked).toBe(1);
  await expect(panel(page)).toContainText('a.css cannot be read, so what it says is not known here.');
  await panel(page).getByRole('button', { name: 'Try again' }).click();
  await expect.poll(() => asked).toBe(2);
  // Whoever opens it in Code asks again.
  await view(page, 'Code');
  await openFile(page, 'a.css');
  await expect.poll(() => asked).toBe(3);
});
