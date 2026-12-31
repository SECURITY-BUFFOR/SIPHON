// Attachments are designed on their pages.
import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { button, block, code, drag, enter, frame, panel, part, select, still, tab, view, write } from './editing';
import { api, checkPhone, expect, largeWindow, login, newAccounts, newScenario, pick, png, test } from './helpers';

const ID = '0f8fad5b-d9cb-469f-a165-70867728950e';
const LINK = '<p><a href="{{ link }}">Open</a></p>';
/** So many pixels a millimetre has, when the page is shown as large as it is. */
const MM = 96 / 25.4;

/** Opens the editor of an attachment with this design. */
async function designer(page: Page, newPage: () => Promise<Page>, html: string, more = {}) {
  await largeWindow(page);
  const accounts = await newAccounts(newPage);
  await login(page, accounts.operator.username, accounts.operator.password);
  const scenario = await newScenario(page, accounts.company, 'Invoice');
  const email = `/api/v1${scenario}/email`;
  const attachment = { id: ID, kind: 'docx', name: 'Invoice.docx', html: `<section>\n${html}\n</section>\n`, ...more };
  await api(page, 'PUT', email, { subject: 'Invoice', html: LINK, text: '', attachments: [attachment] });
  const url = `${scenario}/email/attachments/${ID}`;
  await page.goto(url);
  await expect(frame(page).locator('section').first()).toBeVisible();
  return { ...accounts, scenario, email, url };
}
async function save(page: Page) {
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();
}
const saved = async (page: Page, email: string) => (await api(page, 'GET', email)).attachments[0];
const place = (page: Page) => panel(page).getByRole('combobox', { name: 'Place' });
const sheet = (page: Page) => frame(page).locator('section');
/** So many millimetres wide are these words. */
const wide = (element: ReturnType<Page['locator']>) =>
  element.evaluate((e) => {
    const all = document.createRange();
    all.selectNodeContents(e);
    return (all.getBoundingClientRect().width / 96) * 25.4;
  });
/** Where an element is on the first page, in millimetres. */
async function on(page: Page, element: ReturnType<Page['locator']>, number = 0) {
  const [own, around] = [await still(element), await sheet(page).nth(number).boundingBox()];
  return { left: (own.x - around!.x) / MM, top: (own.y - around!.y) / MM, width: own.width / MM };
}

test('an operator designs an attachment and puts its QR code where it belongs', async ({ page, newPage }) => {
  await largeWindow(page);
  const { operator, company } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'New cards');
  const email = `/api/v1${scenario}/email`;
  await page.goto(scenario);
  await button(page, 'Write an email').click();
  await page.getByRole('textbox', { name: 'Subject' }).fill('Your new card');
  await part(page, 'Attachments').getByRole('button', { name: 'Add an attachment' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Name of the file').fill('Card of {{ last_name }}');
  await dialog.getByText('Notice with a QR code', { exact: true }).click();
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Add and design' }).click();

  // The email was saved with it, and its editor is open.
  await expect(page).toHaveURL(/\/email\/attachments\/[0-9a-f-]{36}$/);
  expect(await api(page, 'GET', email)).toMatchObject({ subject: 'Your new card', attachments: [{ kind: 'docx', name: 'Card of {{ last_name }}.docx' }] });
  await expect(frame(page).getByRole('heading', { name: 'New access to the building' })).toBeVisible();
  // It is as wide as Calibri makes it, also on computers without this font.
  await expect.poll(() => wide(frame(page).getByRole('heading', { name: 'New access to the building' }))).toBeCloseTo(109.4, 0);
  await expect(part(page, 'File')).toContainText('SIPHON sees when it is opened and when its QR code is scanned.');

  const picture = frame(page).getByAltText('QR code');
  await select(page, picture);
  await expect(place(page)).toHaveValue('In the text, in the middle');
  await pick(place(page), 'Anywhere on the page');
  const [left, above] = [panel(page).getByLabel('From the left'), panel(page).getByLabel('From above')];
  await expect(left).toHaveValue('70');
  await left.fill('130');
  await left.press('Tab');
  await above.fill('215.5');
  await above.press('Tab');
  await panel(page).getByLabel('Width', { exact: true }).fill('50');
  await panel(page).getByLabel('Width', { exact: true }).press('Tab');
  await expect.poll(async () => await on(page, picture)).toEqual({ left: expect.closeTo(130, 0), top: expect.closeTo(215.5, 0), width: expect.closeTo(50, 0) });
  await save(page);
  expect((await saved(page, email)).html).toMatch(/<img src="\{\{ qrcode \}\}" alt="QR code" style="width: 50mm; position: absolute; left: 130mm; top: 215\.5mm">/);

  // To an edge of the page, and back into the text.
  await button(page, 'To the right margin').click();
  await expect(left).toHaveValue('140');
  await button(page, 'To the middle, from left to right').click();
  await expect(left).toHaveValue('80');
  await button(page, 'Undo').click();
  await expect(left).toHaveValue('140');
  await pick(place(page), 'At the right, with text beside it');
  await expect(left).toHaveCount(0);
  await save(page);
  expect((await saved(page, email)).html).toContain('style="width: 50mm; float: right; margin-left: 5mm; margin-bottom: 3mm"');
  await pick(place(page), 'In the text');
  await save(page);
  expect((await saved(page, email)).html).toContain('alt="QR code" style="width: 50mm"');

  // It has a colour of its own, and nothing that only counts for texts.
  await select(page, picture);
  await enter(page, 'Colour of the code', '#aa0000');
  await expect(panel(page).getByLabel('Text size')).toHaveCount(0);
  await save(page);
  expect((await saved(page, email)).html).toContain('alt="QR code" style="width: 50mm; color: #aa0000"');

  // The way back leads to the email.
  await page.getByRole('banner').getByRole('link', { name: 'Email', exact: true }).click();
  await part(page, 'Attachments').getByRole('button', { name: 'Card of {{ last_name }}.docx', exact: true }).click();
  await expect(frame(page).getByAltText('QR code')).toBeVisible();
});

test('things on a page are dragged to their place', async ({ page, newPage }) => {
  const { email } = await designer(
    page, newPage,
    `<h1>Card</h1>\n<img src="{{ qrcode }}" alt="Code" style="position: absolute; left: 30mm; top: 80mm; width: 40mm">\n<p style="position: absolute; left: 100mm; top: 150mm; width: 60mm">Beside</p>\n${LINK}\n</section>\n<section>\n<p>Second page</p>`,
  );
  const picture = frame(page).getByAltText('Code');
  const beside = frame(page).getByText('Beside');
  await select(page, picture);
  const start = await still(picture);
  const [x, y] = [start.x + start.width / 2, start.y + start.height / 2];

  // Near the middle it goes to the middle.
  await drag(page, picture, [x + 54 * MM, y + 20 * MM]);
  await expect(panel(page).getByLabel('From the left')).toHaveValue('85');
  await expect(panel(page).getByLabel('From above')).toHaveValue('100');
  // With Alt it stays where it is.
  await page.keyboard.down('Alt');
  await drag(page, picture, [x + 54 * MM, y + 40 * MM]);
  await page.keyboard.up('Alt');
  await expect(panel(page).getByLabel('From above')).toHaveValue(/^(119|120)/);
  await expect(panel(page).getByLabel('From the left')).toHaveValue(/^8[34]/);
  await page.mouse.move(0, 0);

  // The keys move it a little.
  await panel(page).getByLabel('From the left').fill('40');
  await panel(page).getByLabel('From the left').press('Tab');
  await select(page, picture);
  await page.keyboard.press('ArrowRight');
  await expect(panel(page).getByLabel('From the left')).toHaveValue('41');
  await page.keyboard.press('Shift+ArrowDown');
  await expect(panel(page).getByLabel('From above')).toHaveValue(/^12[45]/);

  // Both together.
  await expect(async () => {
    await beside.click({ modifiers: ['Shift'], timeout: 2000 });
    await expect(panel(page)).toContainText('2 elements', { timeout: 2000 });
  }).toPass();
  await page.keyboard.press('ArrowLeft');
  await save(page);
  let html = (await saved(page, email)).html;
  expect(html).toMatch(/left: 40mm; top: 12[45](\.\d)?mm; width: 40mm/);
  expect(html).toContain('left: 99mm; top: 150mm; width: 60mm');

  // To the other page.
  await select(page, frame(page).getByRole('heading', { name: 'Card' }));
  await select(page, beside);
  const [from, second] = [await still(beside), (await sheet(page).nth(1).boundingBox())!];
  await page.mouse.move(from.x + 20, from.y + 5);
  await page.mouse.down();
  await page.mouse.move(from.x + 20, from.y + 60, { steps: 4 });
  // Down there, the page goes on by itself.
  const bottom = (await page.locator('iframe').boundingBox())!;
  await page.mouse.move(from.x + 20, bottom.y + bottom.height - 10, { steps: 4 });
  await expect.poll(async () => (await sheet(page).nth(1).boundingBox())!.y).toBeLessThan(Math.min(second.y, bottom.y + bottom.height - 200));
  await page.mouse.up();
  await expect(sheet(page).nth(1).getByText('Beside')).toBeVisible();
  await save(page);
  html = (await saved(page, email)).html;
  expect(html).toMatch(/<p>Second page<\/p>\s*<p style="position: absolute; left: [\d.]+mm; top: [\d.]+mm; width: 60mm">Beside<\/p>/);
  await button(page, 'Undo').click();
  await expect(sheet(page).nth(0).getByText('Beside')).toBeVisible();

  // Something in the text is let go of between other things, as on a page.
  await drag(page, frame(page).getByText('Open'), frame(page).getByRole('heading', { name: 'Card' }), [0.5, 0.1]);
});

test('texts, buttons and tables look as somebody wants', async ({ page, newPage }) => {
  const table = '<table>\n<tr><th>Item</th><th>Amount</th></tr>\n<tr><td>Paper</td><td>10</td></tr>\n</table>';
  const { email } = await designer(page, newPage, `<h1>Invoice</h1>\n<p>Please pay.</p>\n${LINK}\n${table}`);
  const html = async () => {
    await save(page);
    return (await saved(page, email)).html as string;
  };
  // Letters are measured in points, and everything else in millimetres.
  await select(page, frame(page).getByText('Please pay.'));
  await enter(page, 'Text size', '14');
  await enter(page, 'Space inside', '3');
  await panel(page).getByText('Border and corners').click();
  await enter(page, 'Border width', '1.5');
  await pick(panel(page).getByRole('combobox', { name: 'Font' }), 'Times New Roman');
  await pick(panel(page).getByRole('combobox', { name: 'Align' }), 'Centre');
  await expect(panel(page).getByLabel('Letters apart')).toHaveCount(0);
  let now = await html();
  for (const said of ['font-size: 14pt', 'padding: 3mm', 'border-width: 1.5pt', 'font-family: &quot;Times New Roman&quot;, serif', 'text-align: center']) expect(now).toContain(said);
  await expect(frame(page).getByText('Please pay.')).toHaveCSS('font-size', '18.6667px');

  // Words are written on the page.
  await write(page, frame(page).getByText('Please pay.'));
  await page.keyboard.type(' Thank you.');
  await page.keyboard.press('Escape');
  expect(await html()).toContain('Please pay. Thank you.</p>');

  // A link becomes a button, and goes to its place.
  await select(page, frame(page).getByRole('link', { name: 'Open' }));
  await tab(page, 'Element');
  await expect(panel(page)).toContainText('Selected: link');
  await panel(page).getByLabel('Looks like a button').check();
  await expect(panel(page)).toContainText('Selected: button');
  await pick(place(page), 'In the text, at the right');
  now = await html();
  expect(now).toMatch(/<a href="\{\{ link \}\}" style="padding: 8pt 18pt; background-color: \{\{\s*company\.colour\s*\}\}; font-weight: bold; text-decoration: none; margin-left: auto">Open<\/a>/);
  await panel(page).getByLabel('Looks like a button').uncheck();
  expect(await html()).toContain('<p><a href="{{ link }}">Open</a></p>');

  // Rows and columns.
  await select(page, frame(page).getByRole('cell', { name: 'Paper' }));
  await button(page, 'Add a row').click();
  await button(page, 'Add a column').click();
  await expect(frame(page).locator('tr')).toHaveCount(3);
  await expect(frame(page).locator('tr').nth(0).locator('th')).toHaveCount(3);
  await panel(page).getByLabel('The first row names the columns').uncheck();
  now = await html();
  expect(now).not.toContain('<th');
  expect(now.match(/<td/g)).toHaveLength(9);
  await button(page, 'Remove the row').click();
  await expect(frame(page).locator('tr')).toHaveCount(2);
  await expect(panel(page)).toContainText('Selected: cell');
  await select(page, frame(page).getByRole('cell', { name: 'Amount' }));
  await button(page, 'Remove the column').click();
  now = await html();
  expect(now.match(/<tr/g)).toHaveLength(2);
  expect(now).not.toContain('Amount');

  // A column is made wider at its edge.
  const cell = frame(page).locator('td').first();
  await select(page, cell);
  const [{ x, y, width, height }] = [await still(cell)];
  await page.mouse.move(x + width, y + height / 2);
  await page.mouse.down();
  await page.mouse.move(x + 50 * MM, y + height / 2, { steps: 5 });
  await page.mouse.up();
  await expect.poll(async () => (await on(page, cell)).width).toBeCloseTo(50, 0);
  expect(await html()).toMatch(/<td style="width: (49|50)(\.\d)?mm">Item<\/td>/);
});

test('a cell over several columns makes the last of them wider', async ({ page, newPage }) => {
  const table = '<table>\n<tr><th>Description</th><th style="width: 30mm">Quantity</th><th style="width: 40mm">Amount</th></tr>\n<tr><td colspan="2">Total</td><td>10</td></tr>\n</table>';
  const { email } = await designer(page, newPage, `<h1>Invoice</h1>\n${LINK}\n${table}`);
  const cell = (name: string) => frame(page).getByRole(name === 'Total' ? 'cell' : 'columnheader', { name });
  const width = async (name: string) => (await on(page, cell(name))).width;
  const second = await width('Quantity');
  await select(page, cell('Total'));
  const box = await still(cell('Total'));
  await page.mouse.move(box.x + box.width, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width + 10 * MM, box.y + box.height / 2, { steps: 5 });
  // Already while somebody pulls, and afterwards.
  await expect.poll(() => width('Quantity')).toBeCloseTo(second + 10, 0);
  await page.mouse.up();
  await expect.poll(() => width('Quantity')).toBeCloseTo(second + 10, 0);
  await save(page);
  const html = (await saved(page, email)).html as string;
  expect(html).toContain('<th>Description</th>');
  expect(html).toMatch(/<th style="width: (39|40)(\.\d+)?mm">Quantity<\/th>/);
  expect(html).toContain('<td colspan="2">Total</td>');
});

test('blocks, pictures and pages come to an attachment', async ({ page, newPage }) => {
  const { email, scenario } = await designer(page, newPage, `<h1>Card</h1>\n${LINK}`);
  const html = async () => {
    await save(page);
    return (await saved(page, email)).html as string;
  };
  await select(page, frame(page).getByRole('heading', { name: 'Card' }));
  await expect(part(page, 'Blocks and layers').getByRole('button', { name: 'Password' })).toHaveCount(0);
  await block(page, 'QR code').click();
  await expect(frame(page).getByAltText('QR code')).toBeVisible();
  await block(page, 'Table').click();
  await expect(frame(page).locator('table')).toBeVisible();
  // It is dragged between two others.
  await drag(page, block(page, 'Notice'), frame(page).getByRole('heading', { name: 'Card' }), [0.5, 0.1]);
  await expect(frame(page).getByRole('heading', { name: 'Important' })).toBeVisible();
  await block(page, 'New page').click();
  await expect(sheet(page)).toHaveCount(2);
  await expect(panel(page)).toContainText('Selected: page');
  await block(page, 'Heading').click();
  await expect(frame(page).locator('[contenteditable=true]')).toBeVisible();
  await page.keyboard.type('On the next page');
  await page.keyboard.press('Escape');
  await expect(sheet(page).nth(1).getByRole('heading', { name: 'On the next page' })).toBeVisible();
  let now = await html();
  expect(now).toMatch(/^<section>\s*<div style="padding: 3mm 5mm[\s\S]*<h1>Card<\/h1>[\s\S]*qrcode[\s\S]*<table[\s\S]*<\/section>\s*<section>[\s\S]*On the next page/);

  // A picture that leads to the campaign. One that Word would not show becomes a PNG.
  await select(page, sheet(page).nth(1).getByText('New text'));
  await block(page, 'Picture').click();
  await expect(part(page, 'To correct')).toContainText('This picture is still empty.');
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="red"/></svg>';
  await panel(page).getByLabel('New picture').setInputFiles({ name: 'Red card.svg', mimeType: 'image/svg+xml', buffer: Buffer.from(svg) });
  await expect(part(page, 'To correct')).toHaveCount(0);
  await panel(page).getByRole('button', { name: 'Lead to the campaign' }).click();
  await expect(panel(page).getByLabel('Leads to')).toHaveValue('{{ link }}');
  await panel(page).getByLabel('Description').fill('A card');
  await panel(page).getByLabel('Description').press('Tab');
  now = await html();
  expect(now).toMatch(/<a href="\{\{ link \}\}"><img (?=[^>]*src="images\/Red-card\.png")(?=[^>]*alt="A card")[^>]*><\/a>/);
  await panel(page).getByLabel('Leads to').fill('');
  await panel(page).getByLabel('Leads to').press('Tab');
  now = await html();
  expect(now).not.toMatch(/<a [^>]*><img/);

  // Somebody keeps a part of it, and uses it in another one.
  await select(page, frame(page).getByRole('heading', { name: 'Important' }));
  await button(page, 'Select what is around it').click();
  await button(page, 'Keep as a block').click();
  await page.getByRole('dialog').getByLabel('Name').fill('Our notice');
  await page.getByRole('dialog').getByRole('button', { name: 'Keep', exact: true }).click();
  await expect(block(page, 'Our notice')).toBeVisible();
  await select(page, sheet(page).nth(1).getByText('New text'));
  await block(page, 'Our notice').click();
  await expect(sheet(page).nth(1).getByRole('heading', { name: 'Important' })).toBeVisible();
  // Emails and pages have blocks of their own.
  await save(page);
  await page.goto(`${scenario}/email`);
  await expect(block(page, 'Heading')).toBeVisible();
  await expect(block(page, 'Our notice')).toHaveCount(0);

  // Layers and Code know the pages, too.
  await page.goBack();
  await part(page, 'Blocks and layers').getByRole('tab', { name: 'Layers' }).click();
  await expect(page.getByRole('treeitem', { name: /^page/ })).toHaveCount(2);
  await view(page, 'Code');
  await expect(code(page, 'The attachment')).toContainText('On the next page');
});

test('an attachment has its paper, its kind and a sample', async ({ page, newPage }) => {
  const { email, scenario } = await designer(page, newPage, `<h1>For {{ first_name }}</h1>\n${LINK}`);
  await tab(page, 'Page');
  const paper = part(page, /^Change the attachment/);
  await expect(paper.getByRole('combobox', { name: 'Size' })).toHaveValue('A4, 210 × 297 mm');
  await pick(paper.getByRole('combobox', { name: 'Size' }), 'A5, 148 × 210 mm');
  await paper.getByRole('button', { name: 'Sideways' }).click();
  await paper.getByLabel('Margins').fill('12.5');
  await paper.getByLabel('Margins').press('Tab');
  await pick(paper.getByRole('combobox', { name: 'Font of the file' }), 'Arial');
  await paper.getByLabel('Size of the text').fill('13');
  await paper.getByLabel('Size of the text').press('Tab');
  await paper.getByLabel('Colour of the paper').fill('#ffeedd');
  await expect(sheet(page)).toHaveCSS('background-color', 'rgb(255, 238, 221)');
  await expect.poll(async () => Math.round((await still(sheet(page))).width / MM)).toBe(210);
  await save(page);
  const about = { size: 'a5', sideways: true, margin: 12.5, colour: '#ffeedd', font: 'arial', text: 13 };
  expect(await saved(page, email)).toMatchObject({ paper: about });
  await button(page, 'Undo').click();
  await expect(sheet(page)).toHaveCSS('background-color', 'rgb(255, 255, 255)');
  await button(page, 'Redo').click();

  // Another kind of file has another ending, and says what it cannot do.
  const file = part(page, 'File');
  await pick(file.getByRole('combobox', { name: 'Kind of file' }), 'PDF document');
  await expect(file.getByLabel('Name of the file')).toHaveValue('Invoice.pdf');
  await expect(file).toContainText('SIPHON sees when its link is used.');
  await file.getByLabel('Name of the file').fill('Card for {{ last_name }}');
  await file.getByLabel('Name of the file').press('Tab');
  await expect(page.getByRole('heading', { name: 'Card for {{ last_name }}.pdf' })).toBeVisible();

  // Both show it as it is here, and nothing is saved for that.
  const [sample] = await Promise.all([page.waitForEvent('download'), button(page, 'Download a sample').click()]);
  expect(sample.suggestedFilename()).toBe('Card for Kowalska.pdf');
  expect((await readFile(await sample.path())).subarray(0, 5).toString()).toBe('%PDF-');
  await view(page, 'Preview');
  await expect(frame(page).getByText('For Anna')).toBeVisible();
  expect((await saved(page, email)).kind).toBe('docx');

  // Without a way to the pages nobody would know anything.
  await view(page, 'Design');
  await select(page, frame(page).getByRole('link', { name: 'Open' }));
  await page.keyboard.press('Delete');
  await expect(part(page, 'To correct')).toContainText('Nobody would know whether somebody opened this file.');
  await view(page, 'Preview');
  await expect(page.locator('.ax-problem')).toContainText('Nobody would know');
  await view(page, 'Design');
  await button(page, 'Undo').click();
  await expect(part(page, 'To correct')).toHaveCount(0);

  // Whoever leaves is asked about what is not saved.
  await page.getByRole('banner').getByRole('link', { name: 'Email', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Save' }).click();
  await expect(page).toHaveURL(`${scenario}/email`);
  await expect(part(page, 'Attachments')).toContainText('Card for {{ last_name }}.pdf');
});

test('two people work on an email and its attachments', async ({ page, newPage }) => {
  const { email, url, viewer } = await designer(page, newPage, `<h1>First</h1>\n${LINK}`);
  const theirs = async (change: (a: Record<string, unknown>) => object[], more = {}) => {
    const now = await api(page, 'GET', email);
    await api(page, 'PUT', email, { version: now.version, attachments: change(now.attachments[0]), ...more });
  };
  // Something else in the email is no reason to stop.
  await theirs((a) => [a, { ...a, id: '7c9e6679-7425-40de-944b-e07fc1f90ae7', name: 'Second.docx' }], { subject: 'Another subject' });
  await write(page, frame(page).getByRole('heading', { name: 'First' }));
  await page.keyboard.type(' page');
  await page.keyboard.press('Escape');
  await save(page);
  const now = await api(page, 'GET', email);
  expect(now.subject).toBe('Another subject');
  expect(now.attachments.map((a: { name: string }) => a.name)).toEqual(['Invoice.docx', 'Second.docx']);
  expect(now.attachments[0].html).toContain('First page');

  // The same attachment is.
  await theirs((a) => [{ ...a, html: `<section><h1>Theirs</h1>${LINK}</section>` }]);
  await write(page, frame(page).getByRole('heading', { name: 'First page' }));
  await page.keyboard.type(' of mine');
  await page.keyboard.press('Escape');
  await button(page, 'Save').click();
  await expect(page.getByText('There is a newer version of this attachment')).toBeVisible();
  await button(page, 'Load the newer version').click();
  await expect(frame(page).getByRole('heading', { name: 'Theirs' })).toBeVisible();

  // A viewer looks at it, and the page fits on a phone.
  const other = await newPage();
  await login(other, viewer.username, viewer.password);
  await other.goto(url);
  await expect(other.getByText('You can only look at this attachment.')).toBeVisible();
  await expect(frame(other).getByRole('heading', { name: 'Theirs' })).toBeVisible();
  await expect(button(other, 'Save')).toHaveCount(0);
  await expect(part(other, 'File').getByLabel('Name of the file')).toHaveAttribute('readonly');
  await checkPhone(other);
  await select(page, frame(page).getByRole('heading', { name: 'Theirs' }));
  await checkPhone(page);

  // It is not there any more.
  await theirs(() => []);
  await select(page, frame(page).getByRole('heading', { name: 'Theirs' }));
  await page.keyboard.press('Control+d');
  await button(page, 'Save').click();
  await expect(page.getByText('Somebody removed this attachment from the email.')).toBeVisible();
  await page.goto(url);
  await page.getByRole('heading', { name: 'Page not found' }).waitFor();
});

test('another size of the paper does not turn its pages over', async ({ page, newPage }) => {
  await designer(page, newPage, LINK);
  await tab(page, 'Page');
  const paper = part(page, /^Change the attachment/);
  const lies = (how: 'Upright' | 'Sideways') => expect(paper.getByRole('button', { name: how })).toHaveClass(/v-btn--active/);
  const size = (name: string) => pick(paper.getByRole('combobox', { name: 'Size' }), name);
  await paper.getByRole('button', { name: 'Sideways' }).click();
  await lies('Sideways');
  await size('A5, 148 × 210 mm');
  await lies('Sideways');
  await size('Slide, 16:9');
  await lies('Sideways');
  await expect.poll(async () => Math.round((await still(sheet(page))).width / MM)).toBe(339);
  await size('Slide, 4:3');
  await lies('Sideways');
});
