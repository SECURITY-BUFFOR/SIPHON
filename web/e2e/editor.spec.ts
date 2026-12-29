import type { Request } from '@playwright/test';
import { block, button, code, DESIGN, enter, fields, frame, htmlOf, line, LOGIN, panel, openFile, part, rules, save, select, still, tab, type, view, world } from './editing';
import { api, apiUpload, checkPhone, expect, largeWindow, login, newAccounts, newScenario, pick, png, test, zip } from './helpers';

test('code is changed, saved and unchanged where nobody touched it', async ({ page, newPage }) => {
  const own = '<!DOCTYPE html>\r\n<HTML><Body class=x>\r\n\t<H1>Zażółć &amp; more</H1>\n<form><INPUT name=user><button>x</button></form>\r\n</Body></HTML>\r\n\r\n';
  const made = await world(page, newPage, own);
  const before = await api(page, 'GET', made.api);
  await page.goto(made.scenario);
  await page.getByTestId('page-name').click();
  await view(page, 'Code');
  await expect(code(page)).toContainText('Zażółć');
  await expect(button(page, 'Save')).toBeDisabled();
  await expect(button(page, 'Undo')).toBeDisabled();
  await type(page, 'Zażółć', '<p>New</p>');
  await expect(button(page, 'Undo')).toBeEnabled();
  await checkPhone(page);
  await save(page);
  const after = await api(page, 'GET', made.api);
  // The line ends with a sign of its own, which stays behind what is typed.
  expect(after.html.replace('<p>New</p>', '')).toBe(before.html);
  expect(after.html).toContain('</H1><p>New</p>\n<form>');
  expect(after.version).toBe(before.version + 1);

  // The keyboard does the same.
  await type(page, 'Zażółć', '<p>Two</p>');
  await page.keyboard.press('Control+s');
  await expect(button(page, 'Save')).toBeDisabled();
  expect((await api(page, 'GET', made.api)).html).toContain('<p>New</p><p>Two</p>');
});

test('a new input becomes a field', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  await page.goto(made.url);
  await expect(fields(page).getByRole('listitem')).toHaveCount(2);
  await type(page, 'name="user"', '<input name="more" aria-label="More">');
  await expect(fields(page).getByRole('listitem')).toHaveCount(3);
  const handling = page.getByRole('combobox', { name: 'What happens with more', exact: true });
  await expect(handling).toHaveValue('Keep the answer');
  // It stands between username and password now, which changes neither of them.
  await expect(page.getByRole('combobox', { name: 'What happens with user', exact: true })).toHaveValue('Username');
  // As long as nobody decided, the suggestion follows the page.
  await line(page, 'name="more"').getByText('"more"').first().click();
  await page.keyboard.press('End');
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.insertText(' type="password"');
  await expect(handling).toHaveValue('Password');
  await pick(handling, 'One-time code, only recorded');
  await page.getByRole('textbox', { name: 'Label of more', exact: true }).fill('Token');
  await checkPhone(page);
  await save(page);
  const saved = await api(page, 'GET', made.api);
  expect(saved.fields.map((f: { name: string }) => f.name)).toEqual(['user', 'more', 'pass']);
  expect(saved.fields[1]).toEqual({ name: 'more', label: 'Token', handling: 'one_time_code' });

  // The name leads to the input, and a field without an input goes.
  await button(page, 'pass').click();
  await expect(page.locator('.cm-activeLine:visible')).toContainText('name="pass"');
  await page.keyboard.press('Home');
  await page.keyboard.press('Shift+End');
  await page.keyboard.press('Delete');
  await expect(fields(page).getByRole('listitem')).toHaveCount(2);
});

test('rules are added, ordered and explained', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  await api(page, 'POST', `/api/v1${made.scenario}/stages`, { name: 'Company sign-in' });
  const last = await api(page, 'POST', `/api/v1${made.scenario}/stages`, { name: 'Thanks' });
  await page.goto(made.url);
  await expect(rules(page)).toContainText('The next page follows: Company sign-in.');
  await button(page, 'Add rule').click();
  const rule = (n: number) => rules(page).getByRole('listitem').nth(n - 1);
  const list = (n: number, name: string) => rule(n).getByRole('combobox', { name, exact: true });
  await pick(list(1, 'Field'), 'User');
  await pick(list(1, 'Test'), 'is');
  await rule(1).getByRole('textbox', { name: 'Value' }).fill('anna');
  await pick(list(1, 'Then'), 'go to “Thanks”');
  await button(page, 'Add rule').click();
  await pick(list(2, 'Field'), 'Pass');
  // What a secret says cannot be compared.
  await list(2, 'Test').press('ArrowDown');
  await expect(page.getByRole('option')).toHaveText(['is empty', 'is filled in']);
  await page.keyboard.press('Escape');
  await pick(list(2, 'Then'), 'ask again with a message');
  await rule(2).getByRole('textbox', { name: 'Message' }).fill('Enter your password.');
  await expect(rules(page)).toContainText('The first rule that fits counts. Otherwise the next page follows: Company sign-in.');
  await checkPhone(page);
  await button(page, 'Move rule 2 up').click();
  await expect(button(page, 'Move rule 1 up')).toBeDisabled();
  await save(page);
  const saved = await api(page, 'GET', made.api);
  expect(saved.rules).toEqual([
    { field: 'pass', test: { is: 'empty' }, then: { do: 'ask_again', message: 'Enter your password.' } },
    { field: 'user', test: { is: 'equals', value: 'anna' }, then: { do: 'go_to', stage: last.id } },
  ]);
  await button(page, 'Remove rule 1').click();
  await expect(rules(page).getByRole('listitem')).toHaveCount(1);

  // A rule about an input that is gone is marked, not lost.
  await line(page, 'name="user"').click();
  await page.keyboard.press('Home');
  await page.keyboard.press('Shift+End');
  await page.keyboard.press('Delete');
  await expect(rule(1)).toContainText('The page has no field “user”.');
  await expect(rule(1).getByRole('combobox', { name: 'Field' })).toHaveValue('user');
});

test('a rule is for departments and positions of the company', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  await api(page, 'POST', `/api/v1${made.scenario}/import`, { name: 'For everybody', html: '<h1>For everybody</h1>' });
  const last = await api(page, 'POST', `/api/v1${made.scenario}/import`, { name: 'Thanks', html: '<h1>Thanks</h1>' });
  const { id } = await api(page, 'POST', `/api/v1/companies/${made.company.id}/lists`, { name: 'Staff' });
  const staff = [['anna', 'HR', 'HR Director'], ['jan', 'hr', 'Clerk'], ['ewa', 'IT', 'Director'], ['ola', 'Sales', '']];
  for (const [name, department, position] of staff) await api(page, 'POST', `/api/v1/lists/${id}/people`, { email: `${name}@acme.com`, department, position });
  await page.goto(made.url);
  await button(page, 'Add rule').click();
  const rule = (n: number) => rules(page).getByRole('listitem').nth(n - 1);
  const list = (n: number, name: string) => rule(n).getByRole('combobox', { name, exact: true });
  await pick(list(1, 'Field'), /^Department/);
  await list(1, 'Test').press('ArrowDown');
  await expect(page.getByRole('option')).toHaveText(['is', 'contains', 'is empty', 'is filled in']);
  await page.keyboard.press('Escape');
  await expect(rule(1)).toContainText('Say for which department the rule is.');
  await rule(1).getByRole('button', { name: 'Choose departments' }).click();
  const chooser = page.getByRole('dialog');
  await expect(chooser.getByRole('listitem')).toHaveText([/HR\s*2 people/, /IT\s*1 person/, /Sales\s*1 person/]);
  await chooser.getByLabel('HR').check();
  await chooser.getByLabel('IT').check();
  await chooser.getByRole('button', { name: 'Use 2 departments' }).click();
  await expect(rule(1)).toContainText('Fits 3 of 4 people in this company.');
  // People cannot answer what their department is, so nothing is asked again.
  await list(1, 'Then').press('ArrowDown');
  await expect(page.getByRole('option')).toHaveText(['finish', 'go to “For everybody”', 'go to “Thanks”']);
  await page.getByRole('option', { name: 'go to “Thanks”' }).click();

  await button(page, 'Add rule').click();
  await pick(list(2, 'Field'), /^Position/);
  await pick(list(2, 'Test'), 'contains');
  await rule(2).getByRole('textbox', { name: 'Value' }).fill('director');
  await pick(list(2, 'Then'), 'go to “Thanks”');
  await expect(rule(2)).toContainText('Fits 2 of 4 people in this company.');
  // Somebody who is not on a list yet.
  await button(page, 'Add rule').click();
  await pick(list(3, 'Field'), /^Department/);
  await rule(3).getByRole('button', { name: 'Choose departments' }).click();
  await chooser.getByRole('textbox', { name: 'Filter' }).fill('Legal');
  await chooser.getByRole('button', { name: 'Add “Legal”' }).click();
  await chooser.getByRole('button', { name: 'Use 1 department' }).click();
  await expect(rule(3)).toContainText('Nobody in this company has “Legal”.');
  await expect(rules(page)).not.toContainText('Say for which department the rule is.');
  await checkPhone(page);
  await save(page);
  const to = { do: 'go_to', stage: last.id };
  expect((await api(page, 'GET', made.api)).rules).toEqual([
    { person: 'department', test: { is: 'one_of', value: ['HR', 'IT'] }, then: to },
    { person: 'position', test: { is: 'contains', value: 'director' }, then: to },
    { person: 'department', test: { is: 'one_of', value: ['Legal'] }, then: { do: 'finish' } },
  ]);

  // The walk is that of somebody in Finance, until somebody says otherwise.
  await view(page, 'Preview');
  const walked = page.frameLocator('iframe');
  await walked.getByRole('button', { name: 'Go on' }).click();
  await expect(walked.getByRole('heading', { name: 'For everybody' })).toBeVisible();
  await button(page, 'Start again').click();
  await page.getByRole('combobox', { name: 'Department' }).fill('IT');
  await page.keyboard.press('Enter');
  await walked.getByRole('button', { name: 'Go on' }).click();
  await expect(walked.getByRole('heading', { name: 'Thanks' })).toBeVisible();

  await page.goto(`${made.scenario}?view=ways`);
  await expect(page.getByRole('link', { name: 'Department is “HR” or “IT”: go to “Thanks”' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Position contains “director”: go to “Thanks”' })).toBeVisible();
});

test('one of thousands of positions is found', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  const { id } = await api(page, 'POST', `/api/v1/companies/${made.company.id}/lists`, { name: 'Staff' });
  const what = ['Director', 'Clerk', 'Engineer', 'Księgowy', 'Assistant'];
  const staff = Array.from({ length: 5000 }, (_, i) => `p${i}@acme.com,${what[i % 5]} ${i},Team ${i % 12}`);
  await apiUpload(page, `/api/v1/lists/${id}/import?columns=email,position,department`, 'staff.csv', ['email,position,department', ...staff].join('\n'));
  const rule = rules(page).getByRole('listitem');
  await page.goto(made.url);
  await button(page, 'Add rule').click();
  await pick(rule.getByRole('combobox', { name: 'Field', exact: true }), /^Position/);
  await rule.getByRole('button', { name: 'Choose positions' }).click();
  const chooser = page.getByRole('dialog');
  const filter = chooser.getByRole('textbox', { name: 'Filter' });
  await expect(chooser).toContainText('5,000 positions');
  // Only what can be seen is on the page.
  expect(await chooser.getByRole('listitem').count()).toBeLessThan(40);

  // Every word counts, wherever it stands, also without the letters of another language.
  await filter.fill('12 dir');
  await expect(chooser).toContainText('of 5,000 positions');
  for (const text of await chooser.getByRole('listitem').allTextContents()) expect(text).toMatch(/Director .*12/);
  await filter.fill('ksiegowy 4998');
  await expect(chooser.getByRole('listitem')).toHaveText([/Księgowy 4998\s*1 person/]);
  await filter.press('Enter');
  await expect(chooser.getByLabel('Księgowy 4998')).toBeChecked();
  // What is typed to find something is no position itself.
  await filter.fill('director 499');
  await expect(chooser).toContainText('2 of 5,000 positions');
  await chooser.getByRole('button', { name: 'Select all 2' }).click();
  await chooser.getByRole('button', { name: 'Use 3 positions' }).click();
  await expect(rule).toContainText('Fits 3 of 5,000 people in this company.');

  // The chosen ones come first. More than a rule can have are not taken.
  await rule.getByRole('button', { name: 'Choose positions' }).click();
  await expect(chooser.getByRole('checkbox', { checked: true })).toHaveCount(3);
  await filter.fill('clerk');
  await chooser.getByRole('button', { name: 'Select all 1,000' }).click();
  await expect(chooser).toContainText('A rule is for up to 100 positions.');
  await expect(chooser.getByRole('button', { name: /^Use/ })).toBeDisabled();
  await chooser.getByRole('button', { name: 'Select none' }).click();
  const check = async (n: number) => {
    await filter.fill(`clerk ${n}`);
    await chooser.getByLabel(`Clerk ${n}`, { exact: true }).check();
  };
  for (const n of [1, 11, 16, 101, 106, 111]) await check(n);
  await checkPhone(page);
  await chooser.getByRole('button', { name: 'Use 6 positions' }).click();
  await checkPhone(page);
  await rule.getByRole('button', { name: 'Remove Clerk 111' }).click();
  await expect(rule).toContainText('Fits 5 of 5,000 people');
  await rule.getByRole('button', { name: 'Choose positions' }).click();
  await check(111);
  await chooser.getByRole('button', { name: 'Use 6 positions' }).click();
  await save(page);
  await page.goto(`${made.scenario}?view=ways`);
  await expect(page.getByRole('link', { name: 'Position is “Clerk 1”, “Clerk 11”, “Clerk 16”, “Clerk 101” or 2 more: finish' })).toBeVisible();
  // Whoever only looks at the page can see all of them.
  const viewer = await newPage();
  await login(viewer, made.viewer.username, made.viewer.password);
  await viewer.goto(made.url);
  await expect(rules(viewer).getByRole('listitem')).toContainText('“Clerk 101”, “Clerk 106” or “Clerk 111”, finish');
});

test('a problem is marked in its line and stops the save', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  await page.goto(made.url);
  await type(page, 'name="user"', '<input type="text">');
  const wrong = part(page, 'To correct');
  await expect(wrong.getByRole('listitem')).toHaveCount(1);
  await expect(page.locator('.cm-lint-marker-error')).toHaveCount(1);
  await checkPhone(page);
  await line(page, 'Sign in').click();
  await wrong.getByRole('button', { name: /^Line 3/ }).click();
  await expect(page.locator('.cm-activeLine:visible')).toContainText('type="text"');
  await button(page, 'Save').click();
  await expect(page.getByText('This page has one problem. Correct it, then save.')).toBeVisible();
  await expect(button(page, 'Save')).toBeEnabled();
  expect((await api(page, 'GET', made.api)).version).toBe(1);
  await button(page, 'Undo').click();
  await expect(wrong).toHaveCount(0);
  await expect(page.locator('.cm-lint-marker-error')).toHaveCount(0);
  await expect(button(page, 'Save')).toBeDisabled();
});

test('styles of an imported ZIP can be edited', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const url = await newScenario(page, company, 'Own pages');
  await page.goto(url);
  await button(page, 'Add page').click();
  await page.getByRole('menuitem', { name: 'Import a page' }).click();
  const html = '<title>Sign in</title><link rel="stylesheet" href="css/site.css"><form><input name="user"><button>x</button></form>';
  await page.getByLabel('File', { exact: true }).setInputFiles(zip('page.zip', { 'page.html': html, 'css/site.css': 'body { color: #123456 }\n' }));
  await button(page, 'Import').click();
  await page.getByRole('link', { name: 'Open in the editor' }).click();
  await view(page, 'Code');
  await openFile(page, 'css/site.css');
  await expect(code(page, 'css/site.css')).toContainText('#123456');
  await expect(code(page)).toBeHidden();
  await type(page, '#123456', '\u0020h1 { color: red }');
  await checkPhone(page);
  await save(page);
  await page.reload();
  await openFile(page, 'css/site.css');
  await expect(code(page, 'css/site.css')).toContainText('body { color: #123456 } h1 { color: red }');
  // Both texts keep their own history.
  await type(page, '#123456', '/* one */');
  await openFile(page, 'The page');
  await expect(button(page, 'Undo')).toBeDisabled();
  await expect(button(page, 'Save')).toBeEnabled();
  await openFile(page, 'css/site.css');
  await button(page, 'Undo').click();
  await expect(code(page, 'css/site.css')).not.toContainText('one');
  await expect(button(page, 'Save')).toBeDisabled();
});

test('files are added, replaced and removed', async ({ page, newPage }) => {
  const made = await world(page, newPage, `${LOGIN}<img src="img/logo.png">`);
  await page.goto(made.url);
  const files = part(page, 'Files of this page');
  await expect(files).toContainText('This file is missing.');
  await files.getByLabel('File for img/logo.png').setInputFiles({ name: 'x.png', mimeType: 'image/png', buffer: png });
  await expect(files).not.toContainText('missing');
  await expect(files.getByRole('listitem')).toHaveCount(1);
  const first = (await api(page, 'GET', made.api)).files[0];
  await files.getByLabel('New file for img/logo.png').setInputFiles({ name: 'y.png', mimeType: 'image/png', buffer: Buffer.concat([png, png]) });
  await expect.poll(async () => (await api(page, 'GET', made.api)).files[0].size).toBe(2 * first.size);
  await button(page, 'Remove img/logo.png').click();
  await expect(files).toContainText('This file is missing.');
  await checkPhone(page);
  // The page itself has not changed.
  await expect(button(page, 'Save')).toBeDisabled();
});

test('a file that somebody else replaced stays', async ({ page, newPage }) => {
  const made = await world(page, newPage, `${LOGIN}<img src="a.png">`);
  await page.goto(made.url);
  const files = part(page, 'Files of this page');
  await files.getByLabel('File for a.png').setInputFiles({ name: 'x.png', mimeType: 'image/png', buffer: png });
  await expect(files).not.toContainText('missing');
  const other = await newPage();
  await login(other, made.operator.username, made.operator.password);
  await other.goto(made.url);
  const theirs = part(other, 'Files of this page');
  await theirs.getByLabel('New file for a.png').setInputFiles({ name: 'y.png', mimeType: 'image/png', buffer: Buffer.concat([png, png]) });
  await expect.poll(async () => (await api(page, 'GET', made.api)).files[0].size).toBe(2 * png.length);
  const mine = { name: 'z.png', mimeType: 'image/png', buffer: Buffer.concat([png, png, png]) };
  await files.getByLabel('New file for a.png').setInputFiles(mine);
  await expect(page.getByText(/^Somebody changed this file/)).toBeVisible();
  expect((await api(page, 'GET', made.api)).files[0].size).toBe(2 * png.length);
  // Now it is the newer one that is replaced.
  await files.getByLabel('New file for a.png').setInputFiles(mine);
  await expect.poll(async () => (await api(page, 'GET', made.api)).files[0].size).toBe(3 * png.length);
});

test('the editor says what comes from other servers', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  await page.goto(made.url);
  const list = part(page, 'Loaded from other servers');
  await expect(fields(page)).toContainText('pass');
  await expect(list).toHaveCount(0);
  await type(page, 'Sign in', '<img alt="Logo" src="https://cdn.example.com/logo.png">');
  await expect(list).toContainText('https://cdn.example.com/logo.png');
  await expect(list).toContainText('Their owners see who opens the page.');
  await view(page, 'Design');
  await expect(list).toContainText('https://cdn.example.com/logo.png');
  await checkPhone(page);
});

test('leaving with unsaved changes asks first', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  await page.goto(made.url);
  await type(page, 'Go on', '<p>One</p>');
  const crumbs = page.getByRole('navigation', { name: 'Breadcrumb' });
  const dialog = page.getByRole('dialog');
  await crumbs.getByRole('link', { name: 'Own pages' }).click();
  await expect(dialog).toContainText('Your changes are not saved');
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Stay' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(code(page)).toContainText('One');
  await crumbs.getByRole('link', { name: 'Own pages' }).click();
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(page).toHaveURL(new RegExp(`${made.scenario}$`));
  expect((await api(page, 'GET', made.api)).html).toContain('<p>One</p>');

  await page.getByTestId('page-name').click();
  await view(page, 'Code');
  await type(page, 'One', '<p>Two</p>');
  // The browser asks as well before it closes the page.
  let asked = '';
  page.once('dialog', (d) => { asked = d.type(); void d.dismiss(); });
  await page.close({ runBeforeUnload: true });
  await expect.poll(() => asked).toBe('beforeunload');
  await crumbs.getByRole('link', { name: 'Own pages' }).click();
  await dialog.getByRole('button', { name: 'Leave without saving' }).click();
  await expect(page).toHaveURL(new RegExp(`${made.scenario}$`));
  expect((await api(page, 'GET', made.api)).html).not.toContain('Two');
});

test('a second tab is told about the newer version', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  await page.goto(made.url);
  await expect(code(page)).toContainText('Go on');
  // Only its name and address are different: nobody has to choose between two texts.
  const change = (body: object) => api(page, 'PATCH', made.api, body);
  await change({ version: 1, name: 'Portal' });
  await type(page, 'Go on', '<p>Mine</p>');
  await save(page);
  const { html } = await api(page, 'GET', made.api);
  expect(html).toContain('Mine');

  await change({ version: 3, html: html.replace('Mine', 'Theirs') });
  await type(page, 'Mine', '<p>Late</p>');
  await button(page, 'Save').click();
  const notice = part(page, 'There is a newer version of this page');
  await expect(notice).toContainText('Your changes are not saved');
  await checkPhone(page);
  expect((await api(page, 'GET', made.api)).html).not.toContain('Late');
  await notice.getByRole('button', { name: 'Load the newer version' }).click();
  await expect(code(page)).toContainText('Theirs');
  await expect(notice).toHaveCount(0);
  await expect(button(page, 'Save')).toBeDisabled();
  // Nothing is lost: the own text is one step back.
  await button(page, 'Undo').click();
  await expect(code(page)).toContainText('Late');
  await save(page);
  expect((await api(page, 'GET', made.api)).html).toContain('<p>Mine</p><p>Late</p>');
});

test('undo goes back over fields, too', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  await page.goto(made.url);
  const handling = page.getByRole('combobox', { name: 'What happens with user', exact: true });
  await expect(handling).toHaveValue('Username');
  await pick(handling, 'Keep the answer');
  await type(page, 'name="user"', '<p>Text</p>');
  await button(page, 'Undo').click();
  await expect(code(page)).not.toContainText('Text');
  await expect(handling).toHaveValue('Keep the answer');
  await button(page, 'Undo').click();
  await expect(handling).toHaveValue('Username');
  await expect(button(page, 'Undo')).toBeDisabled();
  await expect(button(page, 'Save')).toBeDisabled();
  await button(page, 'Redo').click();
  await expect(handling).toHaveValue('Keep the answer');

  // An input that comes back has what was decided about it.
  await line(page, 'name="user"').click();
  await page.keyboard.press('Home');
  await page.keyboard.press('Shift+End');
  await page.keyboard.press('Delete');
  await expect(fields(page).getByRole('listitem')).toHaveCount(1);
  await button(page, 'Undo').click();
  await expect(handling).toHaveValue('Keep the answer');
});

test('a viewer reads the page and changes nothing', async ({ page, newPage }) => {
  const other = await newPage();
  const made = await world(other, newPage, LOGIN);
  await login(page, made.viewer.username, made.viewer.password);
  await page.goto(made.scenario);
  await page.getByTestId('page-name').click();
  await view(page, 'Code');
  await expect(code(page)).toContainText('Go on');
  await line(page, 'Go on').click();
  await page.keyboard.insertText('Nothing');
  await expect(code(page)).not.toContainText('Nothing');
  await expect(fields(page)).toContainText('Username');
  for (const name of ['Save', 'Undo', 'Add rule']) await expect(button(page, name)).toHaveCount(0);
  await expect(page.getByRole('combobox')).toHaveCount(0);
  await checkPhone(page);
});

// ---- Design ----

test('a click selects, and Code shows the place', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  await page.goto(made.url.replace('?view=code', ''));
  await expect(frame(page).getByRole('heading')).toHaveText('Sign in');
  await expect(panel(page)).toHaveCount(0);
  await expect(page.getByText('Click something on the page to change it.')).toBeVisible();
  await checkPhone(page);
  await select(page, frame(page).getByRole('button', { name: 'Go on' }));
  await expect(panel(page)).toContainText('Selected: button');
  await expect(frame(page).locator('[data-picked]')).toHaveText('Go on');
  // Also while the mouse is still there.
  await expect(frame(page).locator('[data-picked]')).toHaveCSS('outline-style', 'solid');
  await expect(panel(page).getByRole('navigation', { name: 'Path' })).toContainText('form');
  await checkPhone(page);
  await view(page, 'Code');
  await expect(page.locator('.cm-activeLine:visible')).toContainText('<button>Go on</button>');
  // And the other way round.
  await line(page, 'Help').click();
  await page.keyboard.press('Home');
  await view(page, 'Design');
  await expect(panel(page)).toContainText('Selected: link');
  await expect(frame(page).locator('[data-picked]')).toHaveText('Help');
  // How it looks depends on the size of the page.
  await panel(page).getByRole('button', { name: 'body' }).click();
  await tab(page, 'Style');
  const width = () => panel(page).getByLabel('Width', { exact: true }).getAttribute('placeholder');
  await expect.poll(width).toBe('1264px');
  await button(page, 'Phone').click();
  await expect.poll(width).toBe('374px');
  // The page is still the one that was opened.
  await expect(button(page, 'Save')).toBeDisabled();
  // Reloading keeps the view.
  await view(page, 'Code');
  await expect(page).toHaveURL(/view=code$/);
  await page.reload();
  await expect(code(page)).toBeVisible();
});

test('Design opens a page with very many elements inside each other', async ({ page, newPage }) => {
  const made = await world(page, newPage, `${'<div>'.repeat(8000)}<h1>Deep</h1>${'</div>'.repeat(8000)}`);
  await page.goto(made.url.replace('view=code', 'view=design'));
  await frame(page).getByRole('heading', { name: 'Deep' }).click();
  await expect(panel(page).getByLabel('Text', { exact: true })).toHaveValue('Deep');
  // Only the nearest ones are named.
  expect(await panel(page).getByRole('navigation', { name: 'Path' }).getByRole('button').count()).toBeLessThan(20);
  await checkPhone(page);
  await panel(page).getByLabel('Text', { exact: true }).fill('Changed');
  await panel(page).getByLabel('Text', { exact: true }).press('Tab');
  await save(page);
  expect((await api(page, 'GET', made.api)).html).toContain('<h1>Changed</h1>');
});

test('text, colour, size, spacing, link and picture are changed', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  const before = await htmlOf(page, made);
  await page.goto(made.url.replace('?view=code', ''));
  await select(page, frame(page).getByRole('heading'));
  await enter(page, 'Text', 'Welcome & "hello"');
  await expect(frame(page).getByRole('heading')).toHaveText('Welcome & "hello"');
  await tab(page, 'Style');
  await expect(panel(page).getByLabel('Text colour', { exact: true })).toHaveValue('#010203');
  await panel(page).getByLabel('Text colour', { exact: true }).fill('#ff0000');
  await enter(page, 'Text size', '40');
  await enter(page, 'Space inside', '1em');
  await expect(frame(page).getByRole('heading')).toHaveCSS('font-size', '40px');
  await expect(frame(page).getByRole('heading')).toHaveCSS('padding-top', '40px');
  await expect(frame(page).getByRole('heading')).toHaveCSS('color', 'rgb(255, 0, 0)');
  // What a browser would not understand is not written into the page.
  await enter(page, 'Text size', 'big; color: blue');
  await expect(panel(page)).toContainText('Write a size such as 16 or 1.5em.');
  await expect(panel(page).getByLabel('Text size', { exact: true })).toHaveValue('big; color: blue');
  await enter(page, 'Text size', '40px');
  // Texts between other elements.
  await frame(page).getByText('Please').click({ position: { x: 4, y: 8 } });
  await enter(page, 'Text 1', 'Be quick:');
  await expect(frame(page).getByText('Be quick: hurry, {{first_name}}.')).toBeVisible();

  await frame(page).getByText('Help').click();
  await enter(page, 'Leads to', 'https://example.com/?a=1&b=2');
  // The bar of the link is over the picture. A click on its name goes to what is under it.
  const logo = await still(frame(page).getByRole('img'));
  await page.mouse.click(logo.x + 20, logo.y + logo.height / 2);
  await expect(panel(page)).toContainText('Selected: picture');
  await enter(page, 'Description', 'Our logo');
  await panel(page).getByLabel('New picture').setInputFiles({ name: 'New logo.png', mimeType: 'image/png', buffer: png });
  await expect(frame(page).getByRole('img', { name: 'Our logo' })).toHaveAttribute('src', /^data:image\/png/);
  await checkPhone(page);
  await save(page);
  const wanted = before
    .replace('<h1>Sign in</h1>', '<h1 style="color: #ff0000; font-size: 40px; padding: 1em">Welcome &amp; "hello"</h1>')
    .replace('Please ', 'Be quick: ')
    .replace('com/help"', 'com/?a=1&amp;b=2"')
    .replace('<img src="img/logo.png" alt="Logo">', '<img src="images/New-logo.png" alt="Our logo">');
  expect(await htmlOf(page, made)).toBe(wanted);
  // What was set can be given back to the page.
  await frame(page).getByRole('heading').click();
  await tab(page, 'Style');
  await button(page, 'Text colour as before').click();
  await expect(frame(page).getByRole('heading')).toHaveCSS('color', 'rgb(1, 2, 3)');
});

test('a form field is inserted and becomes a field', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  await page.goto(made.url.replace('?view=code', ''));
  await select(page, frame(page).locator('input[name=user]'));
  await block(page, 'Field').click();
  await expect(fields(page).getByRole('listitem')).toHaveCount(3);
  await expect(panel(page)).toContainText('Selected: field');
  await expect(frame(page).locator('[data-picked]')).toHaveAttribute('name', 'field');
  await pick(page.getByRole('combobox', { name: 'What happens with field', exact: true }), 'Only record that it was filled in');
  // Its name changes everywhere, and what was decided stays.
  await button(page, 'Add rule').click();
  await pick(rules(page).getByRole('combobox', { name: 'Field', exact: true }), 'New field');
  await enter(page, 'Name', 'department');
  await panel(page).getByLabel('Required').check();
  await expect(fields(page)).toContainText('department');
  await expect(page.getByRole('combobox', { name: 'What happens with department', exact: true })).toHaveValue('Only record that it was filled in');
  await checkPhone(page);
  await save(page);
  const saved = await api(page, 'GET', made.api);
  expect(saved.fields[1]).toEqual({ name: 'department', label: 'New field', handling: 'record_only' });
  expect(saved.rules[0].field).toBe('department');
  expect(saved.html).toContain('<input type="text" id="field" name="department" required>');
  await button(page, 'Undo').click();
  await button(page, 'Undo').click();
  await expect(fields(page)).not.toContainText('department');
  await expect(rules(page).getByRole('combobox', { name: 'Field', exact: true })).toHaveValue('New field');

  // Every kind of new element works at once.
  for (const kind of ['Text', 'Picture', 'Button', 'Choice', 'Checkbox', 'List']) {
    await block(page, kind).click();
  }
  await expect(fields(page).getByRole('listitem')).toHaveCount(6);
  await expect(part(page, 'To correct')).toHaveCount(0);
});

test('move, copy and remove, then undo each', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  await page.goto(made.url.replace('?view=code', ''));
  const inBody = () => frame(page).locator('body > *:not(style)').evaluateAll((list) => list.map((e) => e.tagName));
  await select(page, frame(page).getByRole('img'));
  await button(page, 'Move up').click();
  await expect.poll(inBody).toEqual(['H1', 'IMG', 'P', 'FORM', 'A']);
  await expect(panel(page)).toContainText('Selected: picture');
  await button(page, 'Move up').click();
  await expect.poll(inBody).toEqual(['IMG', 'H1', 'P', 'FORM', 'A']);
  await expect(button(page, 'Move up')).toBeDisabled();
  await button(page, 'Undo').click();
  await expect.poll(inBody).toEqual(['H1', 'IMG', 'P', 'FORM', 'A']);
  await expect(panel(page)).toContainText('Selected: picture');
  await button(page, 'Undo').click();
  await expect.poll(inBody).toEqual(['H1', 'P', 'IMG', 'FORM', 'A']);
  await frame(page).getByText('Help').click();
  await button(page, 'Copy').click();
  await expect.poll(inBody).toEqual(['H1', 'P', 'IMG', 'FORM', 'A', 'A']);
  await button(page, 'Undo').click();
  await expect.poll(inBody).toEqual(['H1', 'P', 'IMG', 'FORM', 'A']);
  await button(page, 'Remove').click();
  await expect.poll(inBody).toEqual(['H1', 'P', 'IMG', 'FORM']);
  await button(page, 'Undo').click();
  await expect.poll(inBody).toEqual(['H1', 'P', 'IMG', 'FORM', 'A']);
  await expect(button(page, 'Save')).toBeDisabled();
});

test('what was typed is kept when the next element is clicked', async ({ page, newPage }) => {
  const long = '<p>filler</p>\n'.repeat(80);
  const made = await world(page, newPage, `<h1>One</h1>\n${long}<h2>Two</h2>\n<select aria-label="Pick"><option>a</option></select>\n${long}`);
  await page.goto(made.url.replace('?view=code', ''));
  await select(page, frame(page).getByRole('heading', { name: 'One' }));
  await panel(page).getByLabel('Text', { exact: true }).fill('A much longer heading than before');
  // Without leaving the field first; everything behind it stands somewhere else now.
  await frame(page).getByRole('heading', { name: 'Two' }).click();
  await expect(panel(page).getByLabel('Text', { exact: true })).toHaveValue('Two');
  await expect(frame(page).getByRole('heading', { level: 1 })).toHaveText('A much longer heading than before');
  await expect(frame(page).locator('[data-picked]')).toHaveText('Two');
  // The page stays where it was scrolled to.
  const place = () => frame(page).locator('html').evaluate(() => scrollY);
  const before = await place();
  expect(before).toBeGreaterThan(500);
  await enter(page, 'Text', 'Three');
  await expect(frame(page).getByRole('heading', { level: 2 })).toHaveText('Three');
  expect(await place()).toBe(before);
  // Nothing on the page reacts, but the usual keys work there, too.
  await frame(page).getByRole('combobox').click();
  await expect(panel(page)).toContainText('Selected: list');
  await page.keyboard.press('Control+z');
  await expect(frame(page).getByRole('heading', { level: 2 })).toHaveText('Two');
  await page.keyboard.press('Control+Shift+z');
  await expect(frame(page).getByRole('heading', { level: 2 })).toHaveText('Three');
  await page.keyboard.press('Control+s');
  await expect(button(page, 'Save')).toBeDisabled();
  expect(await htmlOf(page, made)).toContain('<h1>A much longer heading than before</h1>');
});

test('every step works with the keyboard', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  await page.goto(made.url.replace('?view=code', ''));
  await expect(frame(page).getByRole('heading')).toBeVisible();
  const press = async (name: string) => {
    await button(page, name).focus();
    await page.keyboard.press('Enter');
  };
  await press('Start with the first element');
  await expect(panel(page)).toContainText('Selected: heading');
  await press('Next');
  await expect(panel(page)).toContainText('Selected: text');
  await press('Into');
  await expect(frame(page).locator('[data-picked]')).toHaveText('hurry');
  await panel(page).getByRole('navigation', { name: 'Path' }).getByRole('button', { name: 'p', exact: true }).press('Enter');
  await expect(panel(page)).toContainText('Selected: text');
  await press('Into');
  await press('Out');
  await press('Next');
  await press('Next');
  await expect(panel(page)).toContainText('Selected: form');
  await press('Previous');
  await expect(panel(page)).toContainText('Selected: picture');
  await press('Move down');
  await expect(frame(page).locator('form + img')).toHaveCount(1);
  await press('Copy');
  await expect(frame(page).locator('img')).toHaveCount(2);
  await press('Remove');
  await expect(frame(page).locator('img')).toHaveCount(1);
  // The element around it is the selected one now.
  await expect(panel(page)).toContainText('Selected: page');
});

test('preview saves first and begins with the open page', async ({ page, newPage }) => {
  const made = await world(page, newPage, LOGIN);
  await page.goto(made.url);
  await type(page, 'Sign in', '<p>Hello {{first_name}}</p>');
  await view(page, 'Preview');
  await expect(frame(page).getByText('Hello Anna')).toBeVisible();
  await expect(button(page, 'Save')).toHaveCount(0);
  expect(await htmlOf(page, made)).toContain('Hello {{first_name}}');
  await expect(fields(page)).toHaveCount(0);
  // Nothing that cannot be saved is shown.
  await view(page, 'Code');
  await type(page, 'name="user"', '<input type="text">');
  await view(page, 'Preview');
  await expect(page.getByText('This page has one problem. Correct it, then save.')).toBeVisible();
  await expect(code(page)).toBeVisible();
  await expect(page).toHaveURL(/view=code$/);
});

test('scripts of a page run in Preview only, and reach nothing', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  const { version } = await api(page, 'GET', made.api);
  const html = `<h1>Before</h1><form><input name="a" aria-label="A"><button>Send</button></form>
<script>document.querySelector('h1').textContent = 'After';
let said = []; for (const x of [() => parent.document.title, () => document.cookie, () => localStorage.length]) { try { x(); said.push('reached'); } catch { said.push('no'); } }
document.querySelector('form').addEventListener('submit', () => { document.querySelector('input').value = said.join(' '); });</script>`;
  await api(page, 'PATCH', made.api, { version, html, fields: [{ name: 'a', label: 'A', handling: 'keep' }], rules: [] });
  await page.goto(made.url.replace('?view=code', ''));
  await expect(frame(page).getByRole('heading')).toHaveText('Before');
  await view(page, 'Preview');
  await expect(frame(page).getByRole('heading')).toHaveText('After');
  await frame(page).getByRole('button', { name: 'Send' }).click();
  await expect(part(page, 'What SIPHON would store')).toContainText('no no no');
});

test('a phone shows the page as wide as a phone', async ({ page, newPage }) => {
  const made = await world(page, newPage, '<style>@media (max-width: 500px) { h1 { color: rgb(255, 0, 0) } }</style><h1>Hello</h1>');
  await page.goto(made.url.replace('code', 'preview'));
  await expect(page.getByText('As Anna Kowalska sees it.')).toBeVisible();
  const heading = frame(page).getByRole('heading');
  await expect(heading).toHaveCSS('color', 'rgb(0, 0, 0)');
  await button(page, 'Phone').click();
  await expect(heading).toHaveCSS('color', 'rgb(255, 0, 0)');
  expect(await frame(page).locator('html').evaluate(() => innerWidth)).toBe(390);
  await view(page, 'Design');
  await expect(heading).toHaveCSS('color', 'rgb(255, 0, 0)');
});

test('a viewer sees the design', async ({ page, newPage }) => {
  const other = await newPage();
  const made = await world(other, newPage, DESIGN);
  await largeWindow(page);
  await login(page, made.viewer.username, made.viewer.password);
  await page.goto(made.url.replace('?view=code', ''));
  await frame(page).getByRole('heading').click();
  await expect(fields(page)).toBeVisible();
  await expect(panel(page)).toHaveCount(0);
  await checkPhone(page);
});

test('a page cannot reach SIPHON', async ({ page, newPage }) => {
  const made = await world(page, newPage, DESIGN);
  const { version } = await api(page, 'GET', made.api);
  // As the text of a page, not through the import, which takes most of it out.
  const evil = `<h1>Look</h1><form action="/api/v1/leak-form"><input name="a"><button>Send</button></form><a href="/leak-link">Leave</a>
<script>try { parent.document.title = 'leaked' } catch {} fetch('/leak-script')</script><img src="x" onerror="fetch('/leak-event')" alt="x">
<svg onload="fetch('/leak-svg')"></svg><meta http-equiv="refresh" content="0;url=/leak-refresh"><base href="https://leak.example.com/">
<iframe src="/leak-frame"></iframe><object data="/leak-object"></object><embed src="/leak-embed"><img src="/leak-image" alt="y"><link rel="stylesheet" href="/leak-style">
<div style="background: url(/leak-background)">z</div><video src="/leak-video"></video><a href="javascript:fetch('/leak-address')">Go</a>`;
  await api(page, 'PATCH', made.api, { version, html: evil, fields: [{ name: 'a', label: 'a', handling: 'keep' }], rules: [] });
  const asked: Request[] = [];
  page.on('request', (r) => asked.push(r));
  await page.goto(made.url.replace('?view=code', ''));
  await expect(frame(page).getByRole('heading')).toHaveText('Look');
  await select(page, frame(page).getByText('Go', { exact: true }));
  await frame(page).getByText('Leave').click();
  await frame(page).getByRole('button', { name: 'Send' }).click();
  await expect(panel(page)).toContainText('Selected: button');
  await frame(page).getByRole('heading').click();
  await enter(page, 'Text', 'Still here');
  await expect(frame(page).getByRole('heading')).toHaveText('Still here');
  expect(await page.title()).not.toContain('leaked');
  // The browser names what it did not ask for, too: all of it was stopped by the rules of the frame.
  const leaks = asked.filter((r) => r.url().includes('leak'));
  expect(leaks.map((r) => r.failure()?.errorText ?? `reached ${r.url()}`)).toEqual(leaks.map(() => 'csp'));
  // A message that somebody else sends is not taken for one of the frame.
  await page.evaluate(() => window.postMessage({ picked: 0, ready: true }, '*'));
  await expect(panel(page)).toContainText('Selected: heading');
});
