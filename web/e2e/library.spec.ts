import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { api, checkPhone, expect, largeWindow, login, newAccounts, newScenario, newUser, pick, png, running, test, unique, zip, type Client } from './helpers';

const LOGIN = '<form><label>User <input name="user"></label><label>Password <input type="password" name="pass"></label><button>Go</button></form>';
const menu = (page: Page, name: string) => page.locator('.v-navigation-drawer').getByRole('link', { name });
const nav = (page: Page) => menu(page, 'Library');
const command = (page: Page, name: string) => page.getByRole('menuitem', { name, exact: true });
const dialog = (page: Page) => page.getByRole('dialog');
const press = (page: Page, name: string) => dialog(page).getByRole('button', { name, exact: true }).click();
const heading = (page: Page, name: string) => expect(page.getByRole('heading', { level: 1, name })).toBeVisible();
const more = (page: Page) => page.getByRole('button', { name: /^More about this/ }).click();
const choose = (page: Page, field: string, option: string) => pick(dialog(page).getByRole('combobox', { name: field }), option);
const idOf = (url: string) => url.split('/').pop()!;

/** An operator of the company who also takes care of the library. */
async function editorOf(admin: Page, company: Client) {
  const editor = await newUser(admin, { is_library_editor: true });
  await api(admin, 'PUT', `/api/v1/companies/${company.id}/members/${editor.id}`, { roles: ['operator'] });
  return editor;
}
/** An entry that asks for the password of a VPN; `page` belongs to a library editor. */
async function newEntry(page: Page, name: string): Promise<string> {
  const { id } = await api(page, 'POST', '/api/v1/library', { name, description: 'Asks for a password', language: 'pl' });
  const stage = await api(page, 'POST', `/api/v1/scenarios/${id}/import`, { name: 'Sign in', html: LOGIN });
  await api(page, 'PATCH', `/api/v1/scenarios/${id}/stages/${stage.id}`, { version: stage.version, service_kind: 'vpn' });
  return `/scenarios/${id}`;
}

test('an entry of the library is made, found and used', async ({ page, newPage }) => {
  const { admin, company, operator, viewer } = await newAccounts(newPage);
  const editor = await newUser(admin, { is_library_editor: true });
  const name = unique('VPN renewal');
  const ed = await newPage();
  await login(ed, editor.username, editor.password);
  await nav(ed).click();
  await heading(ed, 'Library');
  await ed.getByRole('button', { name: 'New scenario' }).click();
  await command(ed, 'Empty scenario').click();
  await press(ed, 'Create');
  await expect(dialog(ed).getByText('Enter a name.')).toBeVisible();
  await dialog(ed).getByLabel('Name').fill(name);
  await dialog(ed).getByLabel('Description').fill('Says that access ends soon.');
  await choose(ed, 'Language', 'Polish');
  await press(ed, 'Create');
  await heading(ed, name);
  await expect(ed.getByText('Says that access ends soon.')).toBeVisible();
  await expect(nav(ed)).toHaveClass(/active/);
  const entry = new URL(ed.url()).pathname;
  await api(ed, 'POST', `/api/v1${entry}/import`, { name: 'Sign in', html: LOGIN });
  await ed.reload();
  // It names a kind of service, not the service of anybody.
  await ed.getByRole('region', { name: /missing/ }).getByRole('button', { name: 'Sign in' }).click();
  await choose(ed, 'Asks for the password of', 'a VPN');
  await press(ed, 'Save');
  await expect(ed.getByRole('list', { name: 'Pages' })).toContainText('Asks for the password of a VPN');

  await login(page, operator.username, operator.password);
  await api(page, 'POST', `/api/v1/companies/${company.id}/services`, { name: 'Remote access', kind: 'vpn' });
  await nav(page).click();
  await expect(page.getByRole('button', { name: 'New scenario' })).toHaveCount(0);
  const line = page.getByRole('row').filter({ hasText: name });
  await expect(line).toContainText('Polish');
  await page.getByLabel('Search', { exact: true }).fill('nothing is called like this');
  await expect(page.getByText('Nothing fits.')).toBeVisible();
  await page.getByLabel('Search', { exact: true }).fill(name.toLowerCase());
  await expect(page.getByRole('row')).toHaveCount(2);
  await pick(page.getByRole('combobox', { name: 'Language' }), 'English');
  await expect(line).toHaveCount(0);
  await pick(page.getByRole('combobox', { name: 'Language' }), 'Polish');
  await pick(page.getByRole('combobox', { name: 'Asks for the password of' }), 'a VPN');
  await expect(line).toBeVisible();
  await checkPhone(page);

  await line.getByRole('link', { name }).click();
  await heading(page, name);
  await checkPhone(page);
  await expect(page.getByRole('link', { name: 'Preview' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Add page' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Use', exact: true }).click();
  // There is one company and one VPN, so both are chosen already.
  await expect(dialog(page)).toContainText(company.name);
  await expect(dialog(page).getByRole('group', { name: 'Sign in' })).toContainText('Remote access');
  await dialog(page).getByLabel('Name', { exact: true }).fill('For the spring');
  await press(page, 'Use');
  await heading(page, 'For the spring');
  await expect(page.getByRole('list', { name: 'Pages' })).toContainText('Asks for Remote access');
  await expect(page.getByRole('navigation', { name: 'Company' })).toBeVisible();

  const other = await newPage(404);
  await login(other, viewer.username, viewer.password);
  await expect(menu(other, 'Companies')).toBeVisible();
  await expect(nav(other)).toHaveCount(0);
  for (const url of ['/library', entry]) {
    await other.goto(url);
    await expect(other.getByText(/not found/i).first()).toBeVisible();
  }
});

test('a scenario of the library is chosen for a company, also when a campaign begins', async ({ page, newPage }) => {
  const { admin, company } = await newAccounts(newPage);
  const editor = await editorOf(admin, company);
  await login(page, editor.username, editor.password);
  const name = unique('Payroll change');
  await newEntry(page, name);
  for (const vpn of ['Old VPN', 'New VPN']) await api(page, 'POST', `/api/v1/companies/${company.id}/services`, { name: vpn, kind: 'vpn' });

  await page.goto(`/companies/${company.id}/scenarios`);
  await page.getByRole('button', { name: 'New scenario' }).click();
  await command(page, 'From the library').click();
  await page.getByRole('row').filter({ hasText: name }).getByRole('button', { name: 'Use' }).click();
  // Two of the kind: SIPHON does not guess.
  await expect(dialog(page).getByRole('group', { name: 'Sign in' })).toContainText('Choose later');
  await press(page, 'Use');
  await heading(page, name);
  await expect(page.getByText('Choose the service that this page asks a password for.')).toBeVisible();
  // Until then it says what kind it is.
  await expect(page.getByRole('list', { name: 'Pages' })).toContainText('Asks for the password of a VPN');

  await page.goto(await running(page, company));
  await page.getByRole('button', { name: 'New campaign' }).click();
  // Its pages take a while: until then nobody can go past the question for the service.
  let go = () => {};
  const loaded = new Promise<void>((done) => (go = done));
  await page.route('**/api/v1/scenarios/*', async (route) => (await loaded, route.continue()), { times: 1 });
  await expect(dialog(page).getByRole('button', { name: 'Create', exact: true })).toBeEnabled();
  await dialog(page).getByRole('combobox', { name: 'Scenario' }).press('ArrowDown');
  await page.getByRole('option', { name }).filter({ hasText: 'From the library' }).click();
  await expect(dialog(page).getByRole('button', { name: 'Create', exact: true })).toBeDisabled();
  go();
  await choose(page, 'Service', 'New VPN');
  await dialog(page).getByLabel('Name', { exact: true }).fill('Spring');
  await press(page, 'Create');
  await heading(page, 'Spring');
  await page.getByRole('group', { name: 'Pages and email', exact: true }).getByRole('link').click();
  await expect(page.getByRole('list', { name: 'Pages' })).toContainText('Asks for New VPN');
});

test('rules about departments and positions stay with the company', async ({ page, newPage }) => {
  const { admin, company } = await newAccounts(newPage);
  const editor = await editorOf(admin, company);
  await login(page, editor.username, editor.password);
  const scenario = await newScenario(page, company, 'Welcome');
  const stage = await api(page, 'POST', `/api/v1${scenario}/import`, { name: 'Sign in', html: LOGIN });
  const finish = { do: 'finish' };
  await api(page, 'PATCH', `/api/v1${scenario}/stages/${stage.id}`, {
    version: stage.version,
    rules: [
      { person: 'department', test: { is: 'one_of', value: ['HR', 'IT'] }, then: finish },
      { field: 'user', test: { is: 'empty' }, then: finish },
    ],
  });
  await page.goto(scenario);
  for (const what of ['Save as a file', 'Save to the library']) {
    await more(page);
    await command(page, what).click();
    const stays = dialog(page).getByRole('list', { name: 'Rules that stay here' }).getByRole('listitem');
    await expect(stays).toHaveText(['Sign in: If Department is “HR” or “IT”, finish']);
    await checkPhone(page);
    if (what === 'Save as a file') await dialog(page).getByRole('button', { name: 'Cancel' }).click();
  }
  const name = unique('Welcome');
  await dialog(page).getByLabel('Name', { exact: true }).fill(name);
  await dialog(page).getByLabel(/^I have looked/).check();
  await dialog(page).getByRole('button', { name: 'Save', exact: true }).click();
  await heading(page, name);
  const entry = new URL(page.url()).pathname;
  const [saved] = (await api(page, 'GET', `/api/v1${entry}`)).stages;
  expect(saved.rules).toEqual([{ field: 'user', test: { is: 'empty' }, then: finish }]);

  // Nobody can begin one there.
  await largeWindow(page);
  await page.goto(`${entry}/pages/${saved.id}?view=code`);
  await page.getByRole('combobox', { name: 'Field', exact: true }).press('ArrowDown');
  await expect(page.getByRole('option').first()).toBeVisible();
  await expect(page.getByRole('option', { name: /Department|Position/ })).toHaveCount(0);
});

test('a campaign goes back to the library without the name of the client', async ({ page, newPage }) => {
  const { admin, company, operator } = await newAccounts(newPage);
  const editor = await editorOf(admin, company);
  await login(page, editor.username, editor.password);
  const scenario = await newScenario(page, company, 'Welcome');
  const html = `<h1>Welcome to ${company.name}</h1><p>${company.name}</p><img src="logo.png">`;
  const stage = await api(page, 'POST', `/api/v1${scenario}/import`, { name: 'Hello', html });
  const upload = page.request.post(`/api/v1${scenario}/stages/${stage.id}/files?path=logo.png`, {
    headers: { 'X-CSRFToken': (await page.context().cookies()).find((c) => c.name === 'siphon_csrf')!.value },
    multipart: { file: { name: 'logo.png', mimeType: 'image/png', buffer: png } },
  });
  expect((await upload).ok()).toBeTruthy();
  const engagement = await running(page, company);
  const made = await api(page, 'POST', `/api/v1${engagement}/campaigns`, { scenario: idOf(scenario) });
  const copy = `/api/v1/scenarios/${made.scenario.id}`;

  await page.goto(`/campaigns/${made.id}`);
  await more(page);
  await command(page, 'Save as a scenario').click();
  await dialog(page).getByLabel('Name').fill('Welcome, improved');
  await press(page, 'Save');
  await heading(page, 'Welcome, improved');
  await expect(page.getByRole('navigation', { name: 'Company' })).toBeVisible();

  await page.goto(`/campaigns/${made.id}`);
  await more(page);
  await command(page, 'Save to the library').click();
  const found = dialog(page).getByRole('list', { name: 'What names the client' }).getByRole('listitem');
  await expect(found.filter({ hasText: `“${company.name}” 2 times` })).toContainText('Hello');
  await expect(found.filter({ hasText: 'logo.png' })).toContainText('cannot read');
  await checkPhone(page);
  const save = dialog(page).getByRole('button', { name: 'Save', exact: true });
  await expect(save).toBeDisabled();
  const name = unique('Welcome');
  await dialog(page).getByLabel('Name', { exact: true }).fill(name);
  await dialog(page).getByLabel(/^Put/).check();
  await dialog(page).getByLabel(/^I have looked/).check();
  // Somebody changes a page meanwhile: what was looked at is not what would be saved.
  const [now] = (await api(page, 'GET', copy)).stages;
  await api(page, 'PATCH', `${copy}/stages/${now.id}`, { version: now.version, html: `${html}<p>Call ${company.name}</p>` });
  await save.click();
  await expect(dialog(page)).toContainText('changed meanwhile');
  await expect(found.filter({ hasText: `“${company.name}” 3 times` })).toBeVisible();
  await expect(save).toBeDisabled();
  await dialog(page).getByLabel(/^I have looked/).check();
  await save.click();
  await heading(page, name);
  await expect(page.getByRole('navigation', { name: 'Company' })).toHaveCount(0);
  const entry = `/api/v1${new URL(page.url()).pathname}`;
  const [saved] = (await api(page, 'GET', entry)).stages;
  const text = (await api(page, 'GET', `${entry}/stages/${saved.id}`)).html;
  expect(text).not.toContain(company.name);
  expect(text.match(/\{\{ company\.name \}\}/g)).toHaveLength(3);

  // Whoever only runs campaigns can keep a scenario for the company, and nothing more.
  const other = await newPage();
  await login(other, operator.username, operator.password);
  await other.goto(`/campaigns/${made.id}`);
  await more(other);
  await expect(command(other, 'Save as a scenario')).toBeVisible();
  await expect(command(other, 'Save to the library')).toHaveCount(0);
});

test('a scenario is saved as a file and read back in', async ({ page, newPage }) => {
  const { admin, company } = await newAccounts(newPage);
  const editor = await editorOf(admin, company);
  await login(page, editor.username, editor.password);
  const name = unique('Badge check');
  const scenario = await newScenario(page, company, name);
  await api(page, 'POST', `/api/v1${scenario}/import`, { name: 'Hello', html: `<h1>${company.name}</h1>${LOGIN}` });
  await page.goto(scenario);
  await more(page);
  await command(page, 'Save as a file').click();
  await expect(dialog(page).getByRole('list', { name: 'What names the client' })).toContainText(company.name);
  await dialog(page).getByLabel(/^Put/).check();
  const waits = page.waitForEvent('download');
  await press(page, 'Save');
  const file = await waits;
  expect(file.suggestedFilename()).toMatch(/^badge-check.*\.zip$/);
  await expect(dialog(page)).toHaveCount(0);
  const buffer = await readFile(await file.path());

  await nav(page).click();
  await page.getByRole('button', { name: 'New scenario' }).click();
  await command(page, 'From a file').click();
  await press(page, 'Import');
  await expect(dialog(page)).toContainText('Choose a file.');
  await dialog(page).getByLabel('File', { exact: true }).setInputFiles(zip('other.zip', { 'a.txt': 'x' }));
  await press(page, 'Import');
  await expect(dialog(page).getByRole('alert')).toContainText(/scenario/);
  await dialog(page).getByLabel('File', { exact: true }).setInputFiles({ name: 'badge.zip', mimeType: 'application/zip', buffer });
  await press(page, 'Import');
  await heading(page, name);
  await expect(page.getByRole('navigation', { name: 'Company' })).toHaveCount(0);
  await expect(page.getByRole('list', { name: 'Pages' })).toContainText('Hello');

  // An entry names nobody, so there is nothing to look at first.
  await more(page);
  const again = page.waitForEvent('download');
  await command(page, 'Save as a file').click();
  expect((await again).suggestedFilename()).toMatch(/\.zip$/);
  await page.goto(`/companies/${company.id}/scenarios`);
  await page.getByRole('button', { name: 'New scenario' }).click();
  await command(page, 'From a file').click();
  await dialog(page).getByLabel('File', { exact: true }).setInputFiles({ name: 'badge.zip', mimeType: 'application/zip', buffer });
  await press(page, 'Import');
  await heading(page, name);
  await expect(page.getByRole('navigation', { name: 'Company' })).toBeVisible();
});

test('a file from somebody else shows what was changed in it', async ({ page, newPage }) => {
  const { admin, company } = await newAccounts(newPage);
  const editor = await editorOf(admin, company);
  await login(page, editor.username, editor.password);
  const name = unique('Theirs');
  const index = {
    siphon_scenario: 1,
    name,
    email: { subject: 'Hello', html: 'mail/email.html' },
    pages: [
      { name: 'Sign in', slug: 'sign-in', html: 'one/page.html' },
      { name: 'Thank you', slug: 'thank-you', html: 'two/page.html' },
    ],
  };
  const file = zip('theirs.zip', {
    'scenario.json': JSON.stringify(index),
    'mail/email.html': '<a href="{{ link }}">Go</a>',
    'one/page.html': `<script>track()</script>${LOGIN}`,
    'two/page.html': '<p>Thank you',
  });
  await nav(page).click();
  await page.getByRole('button', { name: 'New scenario' }).click();
  await command(page, 'From a file').click();
  await dialog(page).getByLabel('File', { exact: true }).setInputFiles(file);
  await press(page, 'Import');
  await heading(page, name);
  const changed = page.getByRole('region', { name: 'What SIPHON changed in this file' });
  await expect(changed.getByRole('link')).toHaveText(['Sign in']);
  await page.getByRole('group', { name: 'Show pages as' }).getByRole('button', { name: 'Ways' }).click();
  await expect(page).toHaveURL(/view=ways/);
  await expect(changed).toBeVisible();
  await changed.getByRole('link', { name: 'Sign in' }).click();
  await heading(page, 'Sign in is imported');
  await expect(page.getByRole('region', { name: 'Scripts that were taken out' })).toContainText('track()');
  // Later it is in the menu of the page.
  await page.getByRole('link', { name: 'Go to the scenario' }).click();
  await heading(page, name);
  await expect(changed).toHaveCount(0);
  await page.getByRole('button', { name: 'More about Thank you' }).click();
  await expect(command(page, 'Edit details')).toBeVisible();
  await expect(command(page, 'Import report')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'More about Sign in' }).click();
  await command(page, 'Import report').click();
  await heading(page, 'Sign in is imported');
});

test('scenarios have tags, and the lists can be filtered by them', async ({ page, newPage }) => {
  const { admin, company, operator } = await newAccounts(newPage);
  const editor = await newUser(admin, { is_library_editor: true });
  const [parcel, bonus, own] = [unique('Parcel'), unique('Bonus'), unique('Winter')];
  const ed = await newPage();
  await login(ed, editor.username, editor.password);
  await nav(ed).click();
  const field = dialog(ed).getByRole('combobox', { name: 'Tags' });
  const chosen = dialog(ed).locator('.v-chip');
  const tags = (on: Page) => on.getByRole('list', { name: 'Tags' }).getByRole('listitem');

  await ed.getByRole('button', { name: 'New scenario' }).click();
  await command(ed, 'Empty scenario').click();
  await dialog(ed).getByLabel('Name').fill(parcel);
  await field.click();
  await ed.getByRole('option', { name: 'Awareness', exact: true }).click();
  // A new one, and one that SIPHON knows in another spelling. Enter does not send the form.
  await field.fill(own);
  await field.press('Enter');
  await field.fill('phishing');
  await field.press('Enter');
  await expect(chosen).toHaveText(['Awareness', own, 'Phishing']);
  // Whoever saves without Enter means it, too.
  await field.fill('Night shift');
  await press(ed, 'Create');
  await heading(ed, parcel);
  await expect(tags(ed)).toHaveText(['Awareness', 'Night shift', 'Phishing', own]);
  await checkPhone(ed);

  // What somebody made up is offered from then on.
  await nav(ed).click();
  await ed.getByRole('button', { name: 'New scenario' }).click();
  await command(ed, 'Empty scenario').click();
  await dialog(ed).getByLabel('Name').fill(bonus);
  await field.fill(own.toLowerCase());
  await ed.getByRole('option', { name: own, exact: true }).click();
  await press(ed, 'Create');
  await heading(ed, bonus);
  await expect(tags(ed)).toHaveText([own]);

  await login(page, operator.username, operator.password);
  await nav(page).click();
  const line = (name: string) => page.getByRole('row').filter({ hasText: name });
  const filter = page.getByRole('combobox', { name: 'Tags' });
  await expect(line(parcel).getByRole('button', { name: own })).toBeVisible();
  await filter.fill(own);
  await page.getByRole('option', { name: new RegExp(own) }).click();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('row')).toHaveCount(3);
  await checkPhone(page);
  // One more in the row: only what has all of them.
  await line(parcel).getByRole('button', { name: 'Awareness' }).click();
  await expect(page.getByRole('row')).toHaveCount(2);
  await expect(line(parcel).getByRole('button', { name: 'Awareness' })).toHaveAttribute('aria-pressed', 'true');
  await expect(line(bonus)).toHaveCount(0);
  await line(parcel).getByRole('button', { name: 'Awareness' }).click();
  await expect(line(bonus)).toBeVisible();

  // The copy for a company has them, and there are others only for this company.
  await line(parcel).getByRole('button', { name: 'Use', exact: true }).click();
  await press(page, 'Use');
  await heading(page, parcel);
  await expect(tags(page)).toHaveText(['Awareness', 'Night shift', 'Phishing', own]);
  await page.getByRole('button', { name: 'More about this scenario' }).click();
  await command(page, 'Edit details').click();
  await dialog(page).getByRole('button', { name: 'Remove Night shift' }).click();
  await dialog(page).getByRole('combobox', { name: 'Tags' }).fill('Board only');
  await dialog(page).getByRole('combobox', { name: 'Tags' }).press('Enter');
  await press(page, 'Save');
  await expect(tags(page)).toHaveText(['Awareness', 'Board only', 'Phishing', own]);
  await api(page, 'POST', `/api/v1/companies/${company.id}/scenarios`, { name: 'Without a tag' });
  await page.goto(`/companies/${company.id}/scenarios`);
  await expect(page.getByRole('row')).toHaveCount(3);
  await line(parcel).getByRole('button', { name: 'Board only' }).click();
  await expect(page.getByRole('row')).toHaveCount(2);
  await checkPhone(page);
  await page.getByRole('button', { name: 'Remove Board only' }).click();
  await page.getByLabel('Search', { exact: true }).fill('without');
  await expect(page.getByRole('row')).toHaveCount(2);
  await expect(line('Without a tag')).toBeVisible();
  await page.getByLabel('Search', { exact: true }).fill('nothing is called like this');
  await expect(page.getByText('Nothing fits.')).toBeVisible();
  expect(await api(ed, 'GET', '/api/v1/library/tags')).not.toContain('Board only');
});

test('a scenario comes to the library once, however often somebody presses Enter', async ({ page, newPage }) => {
  const { admin, company } = await newAccounts(newPage);
  const editor = await editorOf(admin, company);
  await login(page, editor.username, editor.password);
  const name = unique('Parcel');
  await page.goto(await newScenario(page, company, name));
  await more(page);
  await command(page, 'Save to the library').click();
  let sent = 0;
  await page.route('**/copy', async (route) => {
    sent++;
    await page.waitForTimeout(500);
    await route.continue();
  });
  const field = dialog(page).getByLabel('Name', { exact: true });
  await dialog(page).getByLabel(/^I have looked/).check();
  await field.press('Enter');
  await field.press('Enter');
  await expect(dialog(page)).toHaveCount(0);
  expect(sent).toBe(1);
  expect((await api(page, 'GET', '/api/v1/library')).filter((s: { name: string }) => s.name === name)).toHaveLength(1);
});
