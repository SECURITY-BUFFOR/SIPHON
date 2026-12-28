import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Page } from '@playwright/test';
import { select } from './editing';
import { api, checkPhone, EXAMPLE, expect, largeWindow, login, newAccounts, newScenario, pick, png, running, test, zip } from './helpers';

const pages = (page: Page) => page.getByRole('list', { name: 'Pages' }).getByRole('listitem');
const missing = (page: Page) => page.getByRole('region', { name: /missing/ });
const more = (page: Page, name: string) => page.getByRole('button', { name: `More about ${name}`, exact: true });
const command = (page: Page, name: string) => page.getByRole('menuitem', { name, exact: true });

test('an operator makes a scenario from the example', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await page.goto(`/companies/${company.id}`);
  await page.getByRole('navigation', { name: 'Company' }).getByRole('link', { name: 'Scenarios' }).click();
  await expect(page.getByText('No scenarios yet.')).toBeVisible();
  await checkPhone(page);
  await page.getByRole('button', { name: 'New scenario' }).click();
  await command(page, 'From the library').click();
  await page.getByRole('row').filter({ hasText: EXAMPLE }).getByRole('button', { name: 'Use' }).click();
  await page.getByLabel('Name', { exact: true }).fill('Remote work check');
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Use' }).click();

  await expect(page.getByRole('heading', { name: 'Remote work check' })).toBeVisible();
  await expect(pages(page)).toHaveCount(3);
  await expect(pages(page).nth(0)).toContainText('/questionnaire');
  await expect(pages(page).nth(0)).toContainText('3 fields');
  await expect(pages(page).nth(1)).toContainText('Username, password');
  await expect(pages(page).nth(1)).toContainText('If “Password” is empty, ask again');
  await expect(pages(page).nth(2)).toContainText('The end');
  await checkPhone(page);

  // The end can be somewhere else.
  await page.getByRole('button', { name: 'Send people to an address instead' }).click();
  await page.getByLabel('Address').fill('intranet');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/Enter a whole address/)).toBeVisible();
  await page.getByLabel('Address').fill('https://intranet.example.com/thanks');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('https://intranet.example.com/thanks', { exact: true })).toBeVisible();
  await checkPhone(page);

  await page.goto(`/companies/${company.id}/scenarios`);
  const row = page.getByRole('row').filter({ hasText: 'Remote work check' });
  await expect(row).toContainText('Questionnaire, Sign in, Explanation');
  await expect(row).toContainText('1 thing missing');
  await checkPhone(page);
  await row.getByRole('link').click();
  await page.getByRole('button', { name: 'More about this scenario' }).click();
  await command(page, 'Edit details').click();
  await page.getByLabel('Name', { exact: true }).fill('Home office');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('heading', { name: 'Home office' })).toBeVisible();
  await page.getByRole('button', { name: 'More about this scenario' }).click();
  await command(page, 'Delete').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
  await expect(page.getByText('No scenarios yet.')).toBeVisible();
});

const SAVED = `<!DOCTYPE html><html><head><title>Company sign-in</title><link rel="stylesheet" href="css/site.css">
<script src="https://cdn.example.com/app.js"></script></head><body>
<form action="https://vpn.example.com/login"><img src="img/logo.png" alt="Logo">
<label for="u">Login</label><input id="u" name="login"><label for="p">Password</label><input id="p" type="password" name="secret">
<label for="t">Token</label><input id="t" name="token"><button>Sign in</button></form>
<script>document.getElementById('u').focus()</script></body></html>`;

test('a page is imported and its report read', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const url = await newScenario(page, company, 'Own pages');
  await page.goto(url);
  await expect(missing(page)).toContainText('This scenario has no page yet.');
  await page.getByRole('button', { name: 'Add page' }).click();
  await command(page, 'Import a page').click();
  // Several pages in one file: one has to be chosen.
  const files = zip('saved.zip', { 'one.html': '<h1>One</h1>', 'sign-in.html': SAVED, 'css/site.css': 'body { background: url(../img/back.png) }' });
  await page.getByLabel('File', { exact: true }).setInputFiles(files);
  await checkPhone(page);
  await page.getByRole('button', { name: 'Import', exact: true }).click();
  await page.getByLabel('sign-in.html').check();
  await checkPhone(page);
  await page.getByRole('button', { name: 'Import', exact: true }).click();

  await expect(page.getByRole('heading', { name: 'Company sign-in is imported' })).toBeVisible();
  const part = (name: string | RegExp) => page.getByRole('region', { name });
  await expect(part(/Changed/)).toContainText('vpn.example.com');
  await checkPhone(page);

  // Files that were not in the ZIP: also one that only the style names.
  const absent = part('Missing files');
  await expect(absent.getByRole('listitem')).toHaveCount(2);
  await absent.getByLabel('File for img/logo.png').setInputFiles({ name: 'any-name.png', mimeType: 'image/png', buffer: png });
  await expect(absent.getByRole('listitem')).toHaveCount(1);
  await absent.getByLabel('File for img/back.png').setInputFiles({ name: 'b.png', mimeType: 'image/png', buffer: png });
  await expect(absent).toHaveCount(0);

  const scripts = part('Scripts that were taken out');
  await expect(scripts.getByRole('listitem').filter({ hasText: 'cdn.example.com' })).toContainText('cannot come back');
  await scripts.getByRole('button', { name: 'Put back' }).click();
  await expect(scripts.getByText('It is back')).toBeVisible();
  await expect(scripts.getByRole('button', { name: 'Put back' })).toHaveCount(0);

  await pick(part(/Fields/).getByRole('combobox', { name: 'Token' }), 'One-time code, only recorded');
  await expect(part(/Fields/).getByText('Saved')).toBeVisible();
  await page.reload();
  await expect(part(/Fields/)).toContainText('One-time code, only recorded');
  await expect(scripts.getByText('It is back')).toBeVisible();
  await expect(absent).toHaveCount(0);
  await checkPhone(page);

  await page.getByRole('link', { name: 'Go to the scenario' }).click();
  await expect(pages(page)).toHaveCount(1);
  const id = url.split('/').pop();
  const { stages } = await api(page, 'GET', `/api/v1/scenarios/${id}`);
  const saved = await api(page, 'GET', `/api/v1/scenarios/${id}/stages/${stages[0].id}`);
  expect(saved.html).toContain("<script>document.getElementById('u').focus()</script></body></html>");
  expect(saved.fields[2].handling).toBe('one_time_code');

  // Importing again keeps the name, the service and what was decided.
  await more(page, 'Company sign-in').click();
  await command(page, 'Import it again').click();
  await page.getByLabel('File', { exact: true }).setInputFiles({ name: 'x.html', mimeType: 'text/html', buffer: Buffer.from(SAVED.replace('Company sign-in', 'Other')) });
  await page.getByRole('button', { name: 'Import', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Company sign-in is imported' })).toBeVisible();
  await expect(part(/Fields/)).toContainText('One-time code, only recorded');
});

test('an import does not replace what somebody else saved', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const url = await newScenario(page, company, 'Own pages');
  const made = await api(page, 'POST', `/api/v1${url}/import`, { name: 'Portal', html: '<p>First</p>' });
  await page.goto(url);
  await expect(pages(page)).toHaveCount(1);
  const saved = async () => (await api(page, 'GET', `/api/v1${url}/stages/${made.id}`)).html;
  await api(page, 'PATCH', `/api/v1${url}/stages/${made.id}`, { version: 1, html: '<p>By somebody else</p>' });
  await more(page, 'Portal').click();
  await command(page, 'Import it again').click();
  await page.getByLabel('File', { exact: true }).setInputFiles({ name: 'x.html', mimeType: 'text/html', buffer: Buffer.from('<p>Imported</p>') });
  await page.getByRole('button', { name: 'Import', exact: true }).click();
  await expect(page.getByRole('dialog').getByText(/^Somebody changed this page/)).toBeVisible();
  expect(await saved()).toBe('<p>By somebody else</p>');
  // Whoever has read that may do it.
  await page.getByRole('button', { name: 'Import', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Portal is imported' })).toBeVisible();
  expect(await saved()).toBe('<p>Imported</p>');
});

test('scripts with unusual addresses are found, too', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await page.goto(await newScenario(page, company, 'Own pages'));
  await page.getByRole('button', { name: 'Add page' }).click();
  await command(page, 'Import a page').click();
  const html = '<title>Portal</title><p>x</p><script src="js/100%.js"></script><script src="../code/a%20b.js"></script><script src="gone%.js"></script>';
  await page.getByLabel('File', { exact: true }).setInputFiles(zip('a.zip', { 'pages/a.html': html, 'pages/js/100%.js': '1', 'code/a b.js': '2' }));
  await page.getByRole('button', { name: 'Import', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Portal is imported' })).toBeVisible();
  const scripts = page.getByRole('region', { name: 'Scripts that were taken out' }).getByRole('listitem');
  await expect(scripts).toHaveCount(3);
  await expect(scripts.nth(0).getByRole('button', { name: 'Put back' })).toBeVisible();
  await expect(scripts.nth(1).getByRole('button', { name: 'Put back' })).toBeVisible();
  await expect(scripts.nth(2)).toContainText('Its file was not in the import');
});

test('a page that SIPHON cannot read says why', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await page.goto(await newScenario(page, company, 'Own pages'));
  await page.getByRole('button', { name: 'Add page' }).click();
  await command(page, 'Import a page').click();
  await page.getByRole('button', { name: 'Import', exact: true }).click();
  await expect(page.getByText('Choose a file.')).toBeVisible();
  await page.getByLabel('File', { exact: true }).setInputFiles(zip('nothing.zip', { 'a.txt': 'x' }));
  await page.getByRole('button', { name: 'Import', exact: true }).click();
  await expect(page.getByRole('dialog').getByText(/no page|no HTML/i)).toBeVisible();
});

const shown = (page: Page) => page.frameLocator('iframe[title="The page as people see it"]');
const stored = (page: Page) => page.getByRole('region', { name: 'What SIPHON would store' });

test('a walk with rules and a message', async ({ page, newPage }) => {
  const { company, operator, viewer } = await newAccounts(newPage);
  await largeWindow(page);
  await login(page, operator.username, operator.password);
  const url = await newScenario(page, company, 'Remote work', 'example');
  await page.goto(url);
  await page.getByRole('link', { name: 'Preview' }).click();
  await expect(page.getByText('As Anna Kowalska sees it.')).toBeVisible();
  await expect(shown(page).getByText('Hello Anna, please tell us')).toBeVisible();
  await expect(stored(page)).toContainText('Nothing yet');
  await checkPhone(page);
  // What the page itself asks for counts here, too.
  await shown(page).getByRole('button', { name: 'Continue' }).click();
  await expect(shown(page).getByRole('heading')).toHaveText('Working from home');
  await shown(page).getByRole('combobox').selectOption('Every day');
  await shown(page).getByLabel('Both').check();
  await shown(page).getByRole('button', { name: 'Continue' }).click();

  await expect(shown(page).getByRole('heading')).toHaveText('Sign in');
  await expect(page.getByText('Page 2 of 3: Sign in')).toBeVisible();
  await expect(stored(page)).toContainText('Every day');
  await expect(stored(page).getByRole('listitem').filter({ hasText: 'What do you work on?' })).toContainText('Both');
  await expect(stored(page).getByRole('listitem').filter({ hasText: 'What would make it easier?' })).toContainText('left empty');
  await shown(page).getByLabel('User name').fill('anna');
  await shown(page).getByRole('button', { name: 'Sign in' }).click();
  await expect(shown(page).getByRole('alert')).toHaveText('Enter your password.');
  await checkPhone(page);
  await shown(page).getByLabel('User name').fill('anna');
  await shown(page).getByLabel('Password').fill('only an example');
  await shown(page).getByRole('button', { name: 'Sign in' }).click();
  await expect(shown(page).getByRole('heading', { level: 1 })).toHaveText('This was a security exercise');
  await expect(page.getByText('This is the last page. People stay here.')).toBeVisible();
  await page.getByRole('button', { name: 'Start again' }).click();
  await expect(shown(page).getByRole('heading', { level: 1 })).toHaveText('Working from home');
  await expect(stored(page)).toContainText('Nothing yet');

  // The page that is shown can be changed at once.
  await shown(page).getByRole('combobox').selectOption('None');
  await shown(page).getByLabel('Both').check();
  await shown(page).getByRole('button', { name: 'Continue' }).click();
  await page.getByRole('link', { name: 'Change this page' }).click();
  await expect(shown(page).getByRole('heading')).toHaveText('Sign in');
  await expect(page.getByRole('region', { name: 'Fields on this page' })).toContainText('username');
  // On the way back to the other page nothing is lost without a question.
  await select(page, shown(page).getByRole('heading'));
  await page.getByLabel('Text', { exact: true }).fill('Changed');
  await page.getByLabel('Text', { exact: true }).press('Tab');
  await expect(shown(page).getByRole('heading')).toHaveText('Changed');
  await page.goBack();
  await expect(page.getByRole('dialog').getByText('Your changes are not saved.')).toBeVisible();
  await page.getByRole('button', { name: 'Stay' }).click();
  await expect(shown(page).getByRole('heading')).toHaveText('Changed');
  await page.goBack();
  await page.getByRole('button', { name: 'Leave without saving' }).click();
  await expect(shown(page).getByRole('heading')).toHaveText('Working from home');

  // The end is an address, and whoever only reads can walk as well.
  await api(page, 'PATCH', `/api/v1${url}`, { redirect_url: 'https://intranet.example.com/' });
  const end = await api(page, 'POST', `/api/v1${url}/import`, { name: 'Thanks', html: '<h1>Thanks</h1><form><button>Close</button></form>' });
  const other = await newPage();
  await largeWindow(other);
  await login(other, viewer.username, viewer.password);
  await other.goto(`${url}/pages/${end.id}?view=preview`);
  const gone = other.getByText('Here people go on to https://intranet.example.com/');
  await expect(async () => {
    // A click in the first moment of a frame can miss everything in it.
    if (!(await gone.isVisible())) await shown(other).getByRole('button', { name: 'Close' }).click({ timeout: 2000 });
    await expect(gone).toBeVisible({ timeout: 2000 });
  }).toPass();
  await expect(stored(other)).toContainText('Nothing was filled in.');
  await checkPhone(other);
});

test('an imported page looks the same', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const url = await newScenario(page, company, 'Own pages');
  const plain = await newPage();
  const site = 'http://site.example.com/';
  let files: Record<string, string | Buffer> = {};
  await plain.route(`${site}**`, (route) => {
    const path = decodeURIComponent(new URL(route.request().url()).pathname.slice(1));
    const type = path.endsWith('.css') ? 'text/css' : path.endsWith('.html') ? 'text/html' : 'image/png';
    return path in files ? route.fulfill({ contentType: type, body: files[path] }) : route.fulfill({ status: 404 });
  });
  const picture = async (name: string) => {
    await plain.goto(site + name, { waitUntil: 'load' });
    return plain.screenshot({ fullPage: true });
  };
  const sample = (name: string) => readFileSync(join(__dirname, '../../crates/siphon-core/tests/pages', name), 'utf8');
  const css = 'body { background: #eef url(../img/back.png) } h1 { color: #246 } button { padding: 9px; background: url("../img/go.png") }';
  const samples: Record<string, Record<string, string | Buffer>> = {
    // SIPHON hides the place of a message until there is one.
    'questionnaire.html': { 'css/survey.css': css, 'img/back.png': png, 'img/top bar.png': png, 'img/logo.png': png, 'img/logo@2x.png': png, 'img/go.png': png },
    'sign-in.html': { 'css/base.css': css, 'img/back.png': png, 'img/back.jpg': png, 'img/go.png': png, 'favicon.ico': png },
    'old.html': { 'tlo.gif': png, 'logo.gif': png },
  };
  for (const [name, beside] of Object.entries(samples)) {
    files = { ...beside, [name]: sample(name).replace(' data-message', '') };
    const before = await picture(name);
    await page.goto(url);
    await page.getByRole('button', { name: 'Add page' }).click();
    await command(page, 'Import a page').click();
    await page.getByLabel('File', { exact: true }).setInputFiles(zip('saved.zip', files));
    await page.getByRole('button', { name: 'Import', exact: true }).click();
    await expect(page.getByRole('heading', { name: /is imported$/ })).toBeVisible();
    await expect(page.getByRole('region', { name: 'Missing files' })).toHaveCount(0);
    const at = new URL(page.url()).pathname.split('/')[4];
    const { html } = await api(page, 'POST', `/api/v1${url}/preview`, { at });
    expect(html).not.toContain('img/');
    files = { 'after.html': html };
    expect((await picture('after.html')).equals(before), `${name} looks the same`).toBe(true);
  }
});

test('pages are moved, renamed and removed', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await page.goto(await newScenario(page, company, 'Moves', 'example'));
  await page.getByRole('button', { name: 'Add page' }).click();
  await command(page, 'Empty page').click();
  await page.getByLabel('Name', { exact: true }).fill('Thank you');
  await page.getByRole('button', { name: 'Create' }).click();
  await expect(pages(page)).toHaveCount(4);
  const order = async () => (await pages(page).getByTestId('page-name').allTextContents()).map((n) => n.trim());

  await more(page, 'Thank you').click();
  await expect(command(page, 'Move down')).toHaveAttribute('aria-disabled', 'true');
  await command(page, 'Move up').click();
  await expect.poll(order).toEqual(['Questionnaire', 'Sign in', 'Thank you', 'Explanation']);
  // The same with the keyboard, which stays where it was.
  await expect(command(page, 'Move up')).toBeHidden();
  await expect(more(page, 'Thank you')).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(command(page, 'Edit details')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(command(page, 'Move up')).toBeFocused();
  await page.keyboard.press('Enter');
  await expect.poll(order).toEqual(['Questionnaire', 'Thank you', 'Sign in', 'Explanation']);
  await expect(command(page, 'Move up')).toBeHidden();
  await expect(more(page, 'Thank you')).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(command(page, 'Edit details')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(command(page, 'Move up')).toBeHidden();
  await expect(more(page, 'Thank you')).toBeFocused();

  await more(page, 'Thank you').click();
  await command(page, 'Edit details').click();
  await page.getByLabel('Name', { exact: true }).fill('Break');
  await page.getByLabel('Address', { exact: true }).fill('sign-in');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/address of another page/)).toBeVisible();
  await page.getByLabel('Address', { exact: true }).fill('break');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(pages(page).nth(1)).toContainText('/break');

  await more(page, 'Break').click();
  await command(page, 'Delete').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
  await expect.poll(order).toEqual(['Questionnaire', 'Sign in', 'Explanation']);
});

test('what is missing leads to its page', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await api(page, 'POST', `/api/v1/companies/${company.id}/services`, { name: 'Company VPN', kind: 'vpn' });
  await page.goto(await newScenario(page, company, 'Remote', 'example'));
  await expect(missing(page).getByRole('listitem')).toHaveCount(1);
  await missing(page).getByRole('button', { name: 'Sign in' }).click();
  await pick(page.getByRole('dialog').getByRole('combobox', { name: 'Service' }), 'Company VPN');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(missing(page)).toHaveCount(0);
  await expect(pages(page).nth(1)).toContainText('Company VPN');
  await checkPhone(page);
});

test('a viewer sees everything and changes nothing', async ({ page, newPage }) => {
  const { company, operator, viewer } = await newAccounts(newPage);
  const other = await newPage();
  await login(other, operator.username, operator.password);
  const url = await newScenario(other, company, 'Remote', 'example');
  await login(page, viewer.username, viewer.password);
  await page.goto(`/companies/${company.id}/scenarios`);
  await expect(page.getByRole('row').filter({ hasText: 'Remote' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'New scenario' })).toHaveCount(0);
  await page.goto(url);
  await expect(pages(page)).toHaveCount(3);
  await expect(missing(page)).toContainText('Choose the service');
  for (const name of [/^More about/, /^Add page/, /^Send people/]) await expect(page.getByRole('button', { name })).toHaveCount(0);
  await checkPhone(page);
});

test('a web address shows a scenario', async ({ page, newPage }) => {
  const { admin, company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await newScenario(page, company, 'Remote work', 'example');
  const engagement = await running(page, company);
  // Whether the agent runs does not matter here.
  const { agent } = await api(admin, 'POST', '/api/v1/agents', { name: `Quiet ${company.name}` });
  const address = {
    id: '7a1f3a52-3a63-4c39-8f0e-0a4a1b2c3d4e', agent: { id: agent.id, name: agent.name, address: '', online: true, removed: false }, host: 'portal.example.com', port: 443, https: true, url: 'https://portal.example.com',
    certificate: { kind: 'own', status: 'ready', not_after: null, problem: null }, test_scenario: null as null | { id: string; name: string }, neutral: { kind: 'not_found', scenario: null, url: null, status: null, own: false }, problem: null,
  };
  const sent: Record<string, unknown>[] = [];
  await page.route('**/addresses', (route) => route.fulfill({ json: [address] }));
  await page.route(`**/addresses/${address.id}`, (route) => {
    const body = route.request().postDataJSON();
    sent.push(body);
    address.test_scenario = body.test_scenario ? { id: body.test_scenario, name: 'Remote work' } : null;
    return route.fulfill({ json: address });
  });
  const events = [{ kind: 'submitted', stage: 'sign-in', page: 'Sign in', at: new Date().toISOString() }, { kind: 'visited', stage: null, page: null, deleted: true, at: new Date().toISOString() }];
  await page.route(`**/addresses/${address.id}/test`, (route) => route.fulfill({ json: { link: 'https://portal.example.com/x/questionnaire', events } }));
  await page.goto(engagement);
  const row = page.getByRole('row').filter({ hasText: 'portal.example.com' });
  await expect(row.getByRole('button', { name: 'Test page' })).toBeVisible();
  await row.getByRole('button', { name: 'Change' }).click();
  await pick(page.getByRole('combobox', { name: 'The test link shows' }), 'Remote work');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(row).toContainText('Test link: Remote work');
  expect(sent[0].test_scenario).toBeTruthy();
  await checkPhone(page);

  await row.getByRole('button', { name: 'Test page' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('listitem').nth(0)).toContainText('Sign in sent');
  await expect(dialog.getByRole('listitem').nth(1)).toContainText('A deleted page opened');
  await expect(dialog).toContainText('The link opens the pages of “Remote work”.');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Close' }).click();
  await row.getByRole('button', { name: 'Change' }).click();
  await pick(page.getByRole('combobox', { name: 'The test link shows' }), 'The test page');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(row).not.toContainText('Test link');
  expect(sent[1].test_scenario).toBeNull();
});
