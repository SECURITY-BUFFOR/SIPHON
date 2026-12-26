// All files of a page in Code: styles, scripts, pictures and whatever else is there.
import type { Page } from '@playwright/test';
import { block, button, code, DESIGN, files, frame, htmlOf, line, LOGIN, openFile, part, save, select, tab, type, view, world, type Made } from './editing';
import { api, apiUpload, checkPhone, expect, login, png, test } from './helpers';

const HTML = `<!DOCTYPE html>
<html><head><title>Shop</title><link rel="stylesheet" href="css/site.css"></head>
<body>
<h1>Shop</h1>
<img src="img/mark.svg" alt="Mark"><img src="img/photo.png" alt="Photo">
<form><input name="a" aria-label="A"><button>Send</button></form>
<script src="js/app.js"></script>
</body></html>
`;
const mark = (colour: string) => `<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect width="20" height="20" fill="${colour}"/></svg>`;
const FILES: Record<string, string | Buffer> = {
  'js/app.js': "const colour = '#123456';\ndocument.querySelector('h1').textContent = 'Script';\n",
  'css/site.css': 'h1 { color: #123456 }\n',
  'css/deep/print.css': '@media print { p { color: red } }',
  'img/mark.svg': mark('#ff0000'),
  'img/photo.png': png,
  'fonts/one.woff2': Buffer.from([0x77, 0x4f, 0x46, 0x32, 0, 1, 0, 0]),
  'data.json': '{ "a": 1 }',
  LICENSE: 'Do what you want, zażółć.',
  'odd.txt': Buffer.from([0x61, 0xff, 0xfe, 0x00]),
};

async function shop(page: Page, newPage: () => Promise<Page>, html = HTML, all = FILES): Promise<Made> {
  const made = await world(page, newPage, html);
  const { version } = await api(page, 'GET', made.api);
  await api(page, 'PATCH', made.api, { version, html });
  for (const [path, content] of Object.entries(all)) await apiUpload(page, `${made.api}/files?path=${encodeURIComponent(path)}`, path, content);
  await page.goto(made.url);
  await expect(code(page)).toBeVisible();
  return made;
}
async function stored(page: Page, made: Made, path: string): Promise<string | undefined> {
  const list: { id: string; path: string }[] = await api(page, 'GET', `${made.api}/files`);
  const file = list.find((f) => f.path === path);
  return file && (await page.request.get(`${made.api}/files/${file.id}`)).text();
}

test('every file of a page is listed, and texts are changed', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  const names = await files(page).getByRole('button').evaluateAll((all) => all.map((b) => b.getAttribute('aria-label')).filter((n) => n !== 'New file'));
  expect(names).toEqual(['The page', 'data.json', 'LICENSE', 'odd.txt', 'css/site.css', 'css/deep/print.css', 'fonts/one.woff2', 'img/mark.svg', 'img/photo.png', 'js/app.js']);
  await expect(files(page).getByRole('button', { name: 'The page', exact: true })).toHaveAttribute('aria-current', 'true');

  await openFile(page, 'js/app.js');
  const script = code(page, 'js/app.js');
  await expect(script).toContainText("document.querySelector('h1')");
  await expect(code(page)).toBeHidden();
  await expect(files(page).getByRole('button', { name: 'js/app.js', exact: true })).toHaveAttribute('aria-current', 'true');
  // It is read as a script, and not as a plain text.
  await expect(script.locator('.cm-line span').filter({ hasText: /^const$/ })).toHaveCount(1);
  await type(page, 'const colour', ' // mine');
  const row = (path: string) => files(page).getByRole('listitem').filter({ has: page.getByRole('button', { name: path, exact: true }) }).last();
  await expect(row('js/app.js')).toContainText('not saved');
  await expect(row('css/site.css')).not.toContainText('not saved');
  await openFile(page, 'data.json');
  await expect(button(page, 'Undo')).toBeDisabled();
  await type(page, '"a": 1', ' ');
  await openFile(page, 'LICENSE');
  await expect(code(page, 'LICENSE')).toContainText('zażółć');
  await openFile(page, 'js/app.js');
  await button(page, 'Undo').click();
  await expect(script).not.toContainText('mine');
  await button(page, 'Redo').click();
  await save(page);
  await expect(files(page)).not.toContainText('not saved');
  expect(await stored(page, made, 'js/app.js')).toBe("const colour = '#123456'; // mine\ndocument.querySelector('h1').textContent = 'Script';\n");
  expect(await stored(page, made, 'data.json')).toBe('{ "a": 1 } ');
  expect(await stored(page, made, 'LICENSE')).toBe(FILES.LICENSE);
  expect(await htmlOf(page, made)).toBe(HTML);
  await checkPhone(page);

  // In Preview the script runs as it is now.
  await type(page, 'textContent', " document.querySelector('h1').textContent += ' 2';");
  await view(page, 'Preview');
  await expect(frame(page).getByRole('heading')).toHaveText('Script 2');
});

test('pictures are shown, and other files can be downloaded', async ({ page, newPage }) => {
  await shop(page, newPage);
  await openFile(page, 'img/photo.png');
  const picture = page.getByRole('img', { name: 'img/photo.png' });
  await expect(picture).toBeVisible();
  await expect.poll(() => picture.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(1);
  await expect(page.locator('.text')).toContainText('1 × 1 pixels');
  await expect(code(page)).toBeHidden();
  await expect(button(page, 'Undo')).toBeDisabled();
  for (const path of ['fonts/one.woff2', 'odd.txt']) {
    await openFile(page, path);
    await expect(page.locator('.text')).toContainText('This file is no text');
    const [got] = await Promise.all([page.waitForEvent('download'), button(page, 'Download').click()]);
    expect(got.suggestedFilename()).toBe(path.split('/').pop());
  }
  await openFile(page, 'The page');
  await expect(code(page)).toBeVisible();
  await expect(button(page, 'Save')).toBeDisabled();
});

test('a picture that cannot be read says what to do', async ({ page, newPage }) => {
  await shop(page, newPage);
  await page.route('**/files/*', (route) => route.fulfill({ status: 409, contentType: 'application/problem+json', body: '{"detail":"The file cannot be read."}' }));
  await openFile(page, 'img/photo.png');
  await expect(page.locator('.text')).toContainText('This file cannot be read. Upload it again under “Files of this page”.');
  // Said once, and not as a message on top of it, which would also come for a file that was just removed.
  await expect(page.locator('.v-snackbar')).toHaveCount(0, { timeout: 1000 });
  await expect(button(page, 'Download')).toHaveCount(0);
});

test('a drawing is changed as a text, and Design shows it at once', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  await openFile(page, 'img/mark.svg');
  await code(page, 'img/mark.svg').press('Control+a');
  await page.keyboard.insertText(mark('#00ff00'));
  await view(page, 'Design');
  const shown = () => frame(page).getByAltText('Mark').evaluate((i: HTMLImageElement) => atob(i.src.split('base64,')[1]));
  await expect.poll(shown).toContain('#00ff00');
  expect(await stored(page, made, 'img/mark.svg')).toBe(mark('#ff0000'));
  await save(page);
  expect(await stored(page, made, 'img/mark.svg')).toBe(mark('#00ff00'));
});

test('what Design changes in styles leaves scripts alone', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  for (const path of ['js/app.js', 'data.json', 'img/mark.svg']) {
    await openFile(page, path);
    await expect(code(page, path)).toBeVisible();
  }
  await view(page, 'Design');
  await select(page, frame(page).getByRole('heading'));
  await tab(page, 'Page');
  await expect(page.getByLabel(/^Colour #ff0000/)).toHaveCount(0);
  await page.getByLabel('Colour #123456, used once').fill('#654321');
  await expect(frame(page).getByRole('heading')).toHaveCSS('color', 'rgb(101, 67, 33)');
  await save(page);
  expect(await stored(page, made, 'css/site.css')).toBe('h1 { color: #654321 }\n');
  expect(await stored(page, made, 'js/app.js')).toBe(FILES['js/app.js']);
});

test('a new file is made, and the page uses it', async ({ page, newPage }) => {
  const made = await shop(page, newPage, DESIGN, { 'css/site.css': 'p { color: red }' });
  const dialog = page.getByRole('dialog');
  await button(page, 'New file').click();
  for (const [name, why] of [
    ['', 'Enter a name'],
    ['page.html', 'End the name with .css or .js'],
    ['.css', 'End the name with .css or .js'],
    ['css/site.css', 'There is a file with this name'],
    // The same file, written in another way.
    ['js/../css/site.css', 'There is a file with this name'],
    ['https://example.com/a.css', 'Enter the address'],
  ]) {
    await dialog.getByLabel('Name').fill(name);
    await dialog.getByRole('button', { name: 'Make' }).click();
    await expect(dialog).toContainText(why);
  }
  expect(await stored(page, made, 'css/site.css')).toBe('p { color: red }');
  await dialog.getByLabel('Name').fill('css/my own.css');
  await dialog.getByRole('button', { name: 'Make' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(code(page, 'css/my own.css')).toBeFocused();
  await page.keyboard.insertText('h1 { color: rgb(9, 8, 7) !important }');
  await view(page, 'Design');
  await expect(frame(page).getByRole('heading')).toHaveCSS('color', 'rgb(9, 8, 7)');
  await view(page, 'Code');

  await button(page, 'New file').click();
  await dialog.getByLabel('Name').fill('js/new.js');
  await dialog.getByRole('button', { name: 'Make' }).click();
  await expect(code(page, 'js/new.js')).toBeFocused();
  await page.keyboard.insertText("document.querySelector('h1').textContent = 'New';");
  await save(page);
  const html = DESIGN.replace('</style></head>', '</style>\n<link rel="stylesheet" href="css/my%20own.css">\n</head>').replace('</body>', '<script src="js/new.js"></script>\n</body>');
  expect(await htmlOf(page, made)).toBe(html);
  await view(page, 'Preview');
  await expect(frame(page).getByRole('heading')).toHaveText('New');
});

test('a file that the page does not use says so', async ({ page, newPage }) => {
  const html = HTML.replace('<script src="js/app.js"></script>\n', '');
  const made = await shop(page, newPage, html);
  const unused = page.getByText('The page does not use this file');
  await openFile(page, 'css/site.css');
  await expect(code(page, 'css/site.css')).toBeVisible();
  await expect(unused).toHaveCount(0);
  await openFile(page, 'css/deep/print.css');
  await expect(unused).toBeVisible();
  // Scripts were taken out when the page was imported, and their files are still there.
  await openFile(page, 'js/app.js');
  await expect(unused).toBeVisible();
  await checkPhone(page);
  await button(page, 'Use it on the page').click();
  await expect(unused).toHaveCount(0);
  await expect(code(page, 'js/app.js')).toBeVisible();
  await openFile(page, 'The page');
  await expect(code(page)).toContainText('<script src="js/app.js"></script>');
  // That is one step of the page.
  await button(page, 'Undo').click();
  await openFile(page, 'js/app.js');
  await expect(unused).toBeVisible();
  await button(page, 'Use it on the page').click();
  await save(page);
  expect(await htmlOf(page, made)).toBe(HTML);
});

test('a file goes while it is open', async ({ page, newPage }) => {
  const made = await shop(page, newPage);
  await openFile(page, 'js/app.js');
  await expect(code(page, 'js/app.js')).toBeVisible();
  await button(page, 'Remove js/app.js').click();
  await expect(code(page)).toBeVisible();
  await expect(files(page).getByRole('button', { name: 'js/app.js', exact: true })).toHaveCount(0);
  await openFile(page, 'img/photo.png');
  await expect(page.getByRole('img', { name: 'img/photo.png' })).toBeVisible();
  await button(page, 'Remove img/photo.png').click();
  await expect(code(page)).toBeVisible();
  // Somebody else changes a file that is open here: both texts are kept.
  await openFile(page, 'data.json');
  await type(page, '"a": 1', '1');
  await apiUpload(page, `${made.api}/files?path=data.json`, 'data.json', '{ "b": 2 }');
  await button(page, 'Save').click();
  await expect(part(page, 'There is a newer version of data.json')).toBeVisible();
  await button(page, 'Load the newer version').click();
  await expect(code(page, 'data.json')).toContainText('"b": 2');
  await button(page, 'Undo').click();
  await expect(code(page, 'data.json')).toContainText('"a": 1');
});

test('a viewer reads every file and changes none', async ({ page, newPage }) => {
  const other = await newPage();
  const made = await shop(other, newPage);
  await login(page, made.viewer.username, made.viewer.password);
  await page.goto(made.url);
  await openFile(page, 'js/app.js');
  await line(page, 'const colour').click();
  await page.keyboard.insertText('Nothing');
  await expect(code(page, 'js/app.js')).toContainText('#123456');
  await expect(code(page, 'js/app.js')).not.toContainText('Nothing');
  await openFile(page, 'img/photo.png');
  await expect(page.getByRole('img', { name: 'img/photo.png' })).toBeVisible();
  await openFile(page, 'css/deep/print.css');
  await expect(page.getByText('The page does not use this file')).toBeVisible();
  for (const name of ['New file', 'Use it on the page', 'Save']) await expect(button(page, name)).toHaveCount(0);
  await checkPhone(page);
});

test('a large script in one line stays quick', async ({ page, newPage }) => {
  const large = `var a = 1;${'function f(x) { return x + "text" } '.repeat(50_000)}`;
  expect(large.length).toBeGreaterThan(1_700_000);
  const made = await shop(page, newPage, HTML, { 'js/app.js': large });
  const start = Date.now();
  await openFile(page, 'js/app.js');
  await expect(code(page, 'js/app.js')).toContainText('var a = 1;');
  expect(Date.now() - start).toBeLessThan(4000);
  await code(page, 'js/app.js').press('Control+Home');
  const typing = Date.now();
  for (const letter of '/*abcdef*/') await page.keyboard.type(letter);
  await expect(code(page, 'js/app.js')).toContainText('/*abcdef*/');
  expect(Date.now() - typing).toBeLessThan(3000);
  await save(page);
  expect((await stored(page, made, 'js/app.js'))!.length).toBe(large.length + 10);
});

test('an email has its files in Code, too, and no scripts', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  const email = `/api/v1${made.scenario}/email`;
  await api(page, 'PUT', email, { subject: 'Hello', html: '<p>Hello</p><a href="{{ link }}">Open</a><img src="logo.png">', text: '' });
  await apiUpload(page, `${email}/files?path=logo.png`, 'logo.png', png);
  await page.goto(`${made.scenario}/email?view=code`);
  await expect(code(page, 'The email')).toBeVisible();
  await expect(button(page, 'New file')).toHaveCount(0);
  await openFile(page, 'logo.png');
  await expect(page.getByRole('img', { name: 'logo.png' })).toBeVisible();
  await openFile(page, 'The email');
  await expect(code(page, 'The email')).toContainText('Hello');
});

test('blocks and layers are still there in Code', async ({ page, newPage }) => {
  await shop(page, newPage);
  // All three have room beside each other.
  const tabs = page.getByRole('tablist', { name: 'Files, blocks and layers' });
  await expect(tabs.getByRole('tab')).toHaveText(['Files', 'Blocks', 'Layers']);
  for (const one of await tabs.getByRole('tab').all()) await expect(one).toBeInViewport({ ratio: 1 });
  await expect(page.locator('.tool .v-slide-group__next')).toHaveCount(0);
  await page.getByRole('tab', { name: 'Blocks', exact: true }).click();
  await block(page, 'Heading').click();
  await expect(code(page)).toContainText('New heading');
  await page.getByRole('tab', { name: 'Files', exact: true }).click();
  // Beside another file there is nothing to put them into.
  await openFile(page, 'js/app.js');
  await expect(page.getByRole('tab', { name: 'Blocks', exact: true })).toHaveCount(0);
  await openFile(page, 'The page');
  await expect(page.getByRole('tab', { name: 'Layers', exact: true })).toBeVisible();
  // Design begins with the blocks, as before.
  await view(page, 'Design');
  await expect(block(page, 'Heading')).toBeVisible();
  await expect(page.getByRole('tab', { name: 'Files', exact: true })).toHaveCount(0);
});

test('styles and scripts in the page itself are one click away', async ({ page, newPage }) => {
  const long = '<p>Line</p>\n'.repeat(120);
  const made = await shop(page, newPage, `<!DOCTYPE html>\n<html><head><title>x</title>\n<style>\np { color: red }\n</style></head>\n<body>\n${long}<script>\nlet a = 1;\n</script>\n</body></html>\n`, { 'css/site.css': 'p {}' });
  const place = (name: string) => files(page).getByRole('button', { name, exact: true });
  await expect(place('Styles in the page, line 3')).toBeVisible();
  await place('Script in the page, line 127').click();
  await expect(line(page, 'let a = 1;')).toBeInViewport();
  // The cursor stands there, so typing goes on there.
  await expect(page.locator('.cm-activeLine').filter({ visible: true })).toHaveText('<script>');
  await expect(code(page)).toBeFocused();
  await openFile(page, 'css/site.css');
  await place('Styles in the page, line 3').click();
  await expect(line(page, 'p { color: red }')).toBeInViewport();
  await expect(files(page).getByRole('button', { name: 'The page', exact: true })).toHaveAttribute('aria-current', 'true');
  // The numbers follow what is typed.
  await page.keyboard.press('Home');
  await page.keyboard.press('Enter');
  await expect(place('Styles in the page, line 4')).toBeVisible();
  await expect(place('Script in the page, line 128')).toBeVisible();
  await checkPhone(page);

  const viewer = await newPage();
  await login(viewer, made.viewer.username, made.viewer.password);
  await viewer.goto(made.url);
  await files(viewer).getByRole('button', { name: 'Script in the page, line 127', exact: true }).click();
  await expect(line(viewer, 'let a = 1;')).toBeInViewport();
});
