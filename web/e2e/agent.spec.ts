import { readFileSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { createServer as createHttpServer } from 'node:http';
import { createServer, type AddressInfo } from 'node:net';
import { join } from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { select } from './editing';
import { api, checkPhone, enableAdmin, engagementState, expect, largeWindow, login, newAccounts, newCompany, newScenario, pick, running, unique, zip, type Client, slowDelete } from './helpers';
import { certificateFor, freePort, pemFile, test, world } from './machine';

/** All parts of SIPHON have the same one. */
const { version } = JSON.parse(readFileSync(join(__dirname, '../app/package.json'), 'utf8')) as { version: string };

// This browser does not know who signed the certificates here.
test.use({ ignoreHTTPSErrors: true });

/** The operator of the company opens a running engagement. */
async function openEngagement(page: Page, company: Client): Promise<string> {
  await login(page, company.people[0].username, company.people[0].password);
  const address = await running(page, company);
  await page.goto(address);
  return address;
}

const row = (page: Page, text: string) => page.getByRole('row').filter({ hasText: text });

async function addAddress(page: Page, agent: string, port: number) {
  await page.getByRole('button', { name: 'Add address' }).click();
  await page.getByRole('combobox', { name: 'Agent' }).press('ArrowDown');
  await page.getByRole('option', { name: agent }).click();
  await page.getByLabel('Host name').fill('localhost');
  await page.getByLabel('Port').fill(String(port));
  await page.getByLabel('Certificate file').setInputFiles(pemFile('both.pem', await certificateFor('localhost')));
}

test('an administrator adds an agent, and removes it', async ({ page, machine }) => {
  await login(page);
  await enableAdmin(page);
  await page.getByRole('navigation').getByRole('link', { name: 'Agents' }).click();
  await page.getByRole('button', { name: 'New agent' }).click();
  const name = unique('Agent');
  await page.getByLabel('Name', { exact: true }).fill(name);
  await checkPhone(page);
  await page.getByRole('button', { name: 'Create' }).click();
  await expect(page.getByRole('heading', { name })).toBeVisible();
  await expect(page.getByText('Waiting for the agent…')).toBeVisible();
  await expect(page.getByText('sudo siphon-agent run')).toBeVisible();
  await checkPhone(page);
  const first = await page.getByTestId('setup-command').innerText();

  // The code is shown once. Whoever needs it again gets another one.
  await page.reload();
  await page.getByRole('button', { name: 'New command' }).click();
  const command = page.getByTestId('setup-command');
  await expect(command).toContainText('/agent/install.sh');
  const second = await command.innerText();
  expect(second).not.toBe(first);
  await machine.enroll(second);
  machine.start();
  const state = page.getByTestId('agent-state');
  await expect(state).toHaveText('Online');
  await expect(command).toHaveCount(0);
  await expect(page.getByText(version, { exact: true })).toBeVisible();
  await checkPhone(page);

  await page.getByRole('button', { name: 'Change', exact: true }).click();
  await page.getByLabel('Public address').fill('Agent.Example.net');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('agent.example.net')).toBeVisible();

  await machine.stop();
  await expect(state).toHaveText(/^Offline since /);
  await slowDelete(page);
  await page.goto('/admin/agents');
  await expect(row(page, name).getByText(/^Offline since /)).toBeVisible();
  await checkPhone(page);

  await page.getByRole('link', { name }).click();
  await page.getByRole('button', { name: 'Remove agent' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText(/may still serve pages and hold results that SIPHON does not have/)).toBeVisible();
  await expect(dialog.getByText('sudo siphon-agent stop')).toBeVisible();
  await expect(dialog.getByText('sudo siphon-agent uninstall')).toBeVisible();
  await expect(dialog.getByText(/update it first/)).toHaveCount(0);
  await checkPhone(page);
  await page.getByLabel(/^Type .* to confirm$/).fill(name);
  await dialog.getByRole('button', { name: 'Remove' }).click();
  await expect(page).toHaveURL(/\/admin\/agents$/);
  await expect(row(page, name)).toHaveCount(0);

  await page.goto('/admin/auditlog?type=agent.removed');
  await expect(row(page, name).getByText('Agent removed')).toBeVisible();
});

test('an agent can be limited to companies', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  const company = await newCompany(page);
  await page.goto('/admin/agents');
  await page.getByRole('button', { name: 'New agent' }).click();
  const name = unique('Agent');
  await page.getByLabel('Name', { exact: true }).fill(name);
  await page.getByLabel('Only for some companies').check();
  await page.getByRole('button', { name: 'Create' }).click();
  await expect(page.getByText('Choose at least one company, or allow the agent for all.')).toBeVisible();
  await page.getByRole('combobox', { name: 'Companies' }).click();
  await page.keyboard.type(company.name);
  await page.getByRole('option', { name: company.name }).click();
  await page.keyboard.press('Escape');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Create' }).click();
  await expect(page.getByRole('heading', { name })).toBeVisible();
  await expect(page.getByText(company.name)).toBeVisible();
});

test('what is wrong with an agent is shown with what to do', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  const { agent } = await api(page, 'POST', '/api/v1/agents', { name: unique('Agent') });
  const wrong = {
    enrolled_at: '2026-01-01T10:00:00Z',
    last_seen: '2026-01-01T10:00:00Z',
    online: true,
    version: '0.0.9',
    outdated: true,
    clock_offset_ms: 300_000,
    ports: [{ port: 443, problem: 'Port 443 is used by another program on this machine.' }],
    problems: ['Results cannot be stored: the disk is full.'],
    stopped_here: true,
    held: 3,
  };
  await page.route(`**/api/v1/agents/${agent.id}`, (route) => route.fulfill({ json: { ...agent, ...wrong } }));
  await page.route('**/api/v1/agents', (route) => route.fulfill({ json: [{ ...agent, ...wrong }] }));
  await page.goto(`/admin/agents/${agent.id}`);
  for (const text of [
    'Port 443 is used by another program on this machine.',
    'Results cannot be stored: the disk is full.',
    /clock is 5 minutes ahead/,
    'sudo siphon-agent resume',
    /older than the server/,
    /\/agent\/install\.sh/,
  ]) {
    await expect(page.getByText(text)).toBeVisible();
  }
  await checkPhone(page);
  await page.goto('/admin/agents');
  await expect(page.getByText('0.0.9, older than the server')).toBeVisible();
  await expect(page.getByText('Port 443 is used by another program on this machine.')).toBeVisible();
  await checkPhone(page);
});

test('a long name stays readable on a phone', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  const { agent } = await api(page, 'POST', '/api/v1/agents', { name: unique('Agent in the server room of the second building') });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(`/admin/agents/${agent.id}`);
  await expect(page.getByRole('heading', { name: agent.name })).toBeVisible();
  const path = page.getByRole('navigation', { name: 'Breadcrumb' });
  const [all, last] = [(await path.boundingBox())!, (await path.getByText(agent.name).boundingBox())!];
  // Shortened with dots instead of cut in the middle of a letter.
  expect(last.x + last.width).toBeLessThanOrEqual(all.x + all.width + 1);
});

test('an agent that is offline comes with what to try', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  const { agent } = await api(page, 'POST', '/api/v1/agents', { name: unique('Agent') });
  const offline = { enrolled_at: '2026-01-01T10:00:00Z', last_seen: '2026-01-01T10:00:00Z', online: false, version: '0.1.0', outdated: false };
  await page.route(`**/api/v1/agents/${agent.id}`, (route) => route.fulfill({ json: { ...agent, ...offline } }));
  await page.goto(`/admin/agents/${agent.id}`);
  const notice = page.getByRole('region', { name: 'It is offline' });
  await expect(notice.getByText('sudo siphon-agent run')).toBeVisible();
  await expect(notice.getByText('sudo siphon-agent status')).toBeVisible();
  await expect(notice.getByText(/\/agent\/install\.sh/)).toBeVisible();
  await checkPhone(page);
});

test('a test page over HTTPS, from the address to the answer', async ({ page, newPage, machine }) => {
  const { agent, company } = await world(newPage, machine);
  await openEngagement(page, company);
  const port = await freePort();
  await addAddress(page, agent.name, port);
  await expect(page.getByLabel('HTTPS')).toBeChecked();
  await expect(page.getByText("From Let's Encrypt, ADCS or any other authority, as PEM files.")).toBeVisible();
  await expect(page.getByRole('dialog').getByRole('radio')).toHaveCount(0);
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();

  const address = row(page, `https://localhost:${port}`);
  await expect(address.getByText(/^Uploaded, until /)).toBeVisible();
  await expect(address.getByText(agent.name)).toBeVisible();
  await expect(address.getByText(/^No public authority signed this certificate/)).toBeVisible();
  await checkPhone(page);
  // On a phone the address stays in one piece.
  const desktop = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 844 });
  const link = address.getByText(`https://localhost:${port}`);
  await expect.poll(async () => (await link.boundingBox())!.height).toBeLessThan(30);
  await page.setViewportSize(desktop);

  await address.getByRole('button', { name: 'Test page' }).click();
  await expect(page.getByText('Nothing arrived yet.')).toBeVisible();
  await checkPhone(page);
  const [second] = await Promise.all([page.waitForEvent('popup'), page.getByRole('link', { name: 'Open test page' }).click()]);
  await second.getByLabel('Type anything').fill('Hello');
  await second.getByRole('button', { name: 'Send' }).click();
  await expect(second.getByRole('heading', { name: 'It works' })).toBeVisible();
  const sent = page.getByRole('listitem').filter({ hasText: 'Test page sent' });
  await expect(sent.getByText(/\d\d:\d\d:\d\d/)).toBeVisible();
  await checkPhone(page);
  await page.getByRole('button', { name: 'Close' }).click();

  await address.getByRole('button', { name: 'Remove' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
  await expect(page.getByText('No web address yet.')).toBeVisible();
});

test('from two own files to the agent', async ({ page, newPage, machine }) => {
  test.slow();
  const { agent, company } = await world(newPage, machine);
  const engagement = await openEngagement(page, company);
  await page.goto(await newScenario(page, company, 'Own pages'));
  const saved = zip('pages.zip', {
    'survey.html': '<title>Survey</title><link rel="stylesheet" href="site.css"><h1>Survey</h1><p>Hello {{first_name}}</p><form><label>VPN <input name="vpn"></label><button>Next</button></form>',
    'login.html': '<title>Portal</title><link rel="stylesheet" href="site.css"><h1>Portal</h1><form action="https://portal.example.com/"><p data-message></p><label>User <input name="user"></label><label>Password <input name="pass" type="password"></label><button>Go on</button></form>',
    'site.css': 'h1 { color: rgb(1, 2, 3) }',
  });
  for (const name of ['survey.html', 'login.html']) {
    await page.getByRole('button', { name: 'Add page' }).click();
    await page.getByRole('menuitem', { name: 'Import a page' }).click();
    await page.getByLabel('File', { exact: true }).setInputFiles(saved);
    await page.getByRole('button', { name: 'Import', exact: true }).click();
    await page.getByLabel(name).check();
    await page.getByRole('button', { name: 'Import', exact: true }).click();
    await expect(page.getByRole('heading', { name: /is imported$/ })).toBeVisible();
    if (name === 'survey.html') await page.getByRole('link', { name: 'Go to the scenario' }).click();
  }
  // A text in Design, a rule, and a look at the result.
  await largeWindow(page);
  await page.getByRole('link', { name: 'Open in the editor' }).click();
  const frame = page.frameLocator('iframe[title="The page as people see it"]');
  await select(page, frame.getByRole('heading'));
  await page.getByLabel('Text', { exact: true }).fill('Our portal');
  await page.getByLabel('Text', { exact: true }).press('Tab');
  await page.getByRole('button', { name: 'Add rule' }).click();
  const rules = page.getByRole('region', { name: 'When the form is sent' });
  await pick(rules.getByRole('combobox', { name: 'Field', exact: true }), 'Password');
  await pick(rules.getByRole('combobox', { name: 'Test', exact: true }), 'is empty');
  await pick(rules.getByRole('combobox', { name: 'Then', exact: true }), 'ask again with a message');
  await rules.getByLabel('Message').fill('Something is missing.');
  await page.getByRole('group', { name: 'View' }).getByRole('button', { name: 'Preview' }).click();
  // Until everything is saved, the same page is still there to be changed.
  await expect(page.getByText('As Anna Kowalska sees it.')).toBeVisible();
  await expect(frame.getByRole('heading')).toHaveText('Our portal');
  await frame.getByRole('button', { name: 'Go on' }).click();
  await expect(frame.getByText('Something is missing.')).toBeVisible();

  await page.goto(engagement);
  const port = await freePort();
  await addAddress(page, agent.name, port);
  await pick(page.getByRole('combobox', { name: 'The test link shows' }), 'Own pages');
  await page.getByRole('button', { name: 'Save' }).click();
  const address = row(page, `https://localhost:${port}`);
  await expect(address.getByText(/^Uploaded, until /)).toBeVisible();
  await address.getByRole('button', { name: 'Test page' }).click();
  const [second] = await Promise.all([page.waitForEvent('popup'), page.getByRole('link', { name: 'Open test page' }).click()]);
  await expect(second.getByRole('heading', { name: 'Survey' })).toHaveCSS('color', 'rgb(1, 2, 3)');
  await second.getByLabel('VPN').fill('first answer');
  await second.getByRole('button', { name: 'Next' }).click();
  await expect(second.getByRole('heading')).toHaveText('Our portal');
  await expect(second.getByText('Something is missing.')).toBeHidden();
  await second.getByLabel('User').fill('second answer');
  await second.getByRole('button', { name: 'Go on' }).click();
  await expect(second.getByText('Something is missing.')).toBeVisible();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('listitem').filter({ hasText: 'Survey sent' })).toBeVisible();
  await expect(dialog.getByRole('listitem').filter({ hasText: 'Portal sent' })).toBeVisible();
  // SIPHON learns that it arrived, not what was typed: this is a test.
  const id = (await api(page, 'GET', `/api/v1${engagement}/addresses`))[0].id;
  const test_ = JSON.stringify(await api(page, 'GET', `/api/v1${engagement}/addresses/${id}/test`));
  expect(test_).toContain('submitted');
  expect(test_).not.toContain('answer');
});

test('a script that is back cannot send away what people type', async ({ page, newPage, machine }) => {
  const heard: string[] = [];
  const elsewhere = createHttpServer((request, answer) => {
    heard.push(`${request.method} ${request.url}`);
    answer.writeHead(200, { 'access-control-allow-origin': '*' }).end();
  });
  await new Promise<void>((done) => elsewhere.listen(0, '127.0.0.1', done));
  const other = `http://127.0.0.1:${(elsewhere.address() as AddressInfo).port}`;
  const { agent, company } = await world(newPage, machine);
  const engagement = await openEngagement(page, company);
  await page.goto(await newScenario(page, company, 'Survey'));
  await page.getByRole('button', { name: 'Add page' }).click();
  await page.getByRole('menuitem', { name: 'Import a page' }).click();
  const script = `document.querySelector('form').addEventListener('input', () => {
    fetch('${other}/fetch', { mode: 'no-cors', method: 'POST', body: 'x' }).catch(() => {});
    navigator.sendBeacon('${other}/beacon', 'x');
    new Image().src = '${other}/image';
    document.querySelector('h1').textContent = 'Typing';
  })`;
  const html = `<title>Survey</title><h1>Survey</h1><form><label>Team <input name="team"></label><button>Next</button></form><script>${script}</script>`;
  await page.getByLabel('File', { exact: true }).setInputFiles({ name: 'a.html', mimeType: 'text/html', buffer: Buffer.from(html) });
  await page.getByRole('button', { name: 'Import', exact: true }).click();
  const scripts = page.getByRole('region', { name: 'Scripts that were taken out' });
  await scripts.getByRole('button', { name: 'Put back' }).click();
  await expect(scripts.getByText('It is back')).toBeVisible();

  await page.goto(engagement);
  const port = await freePort();
  await addAddress(page, agent.name, port);
  await pick(page.getByRole('combobox', { name: 'The test link shows' }), 'Survey');
  await page.getByRole('button', { name: 'Save' }).click();
  const address = row(page, `https://localhost:${port}`);
  await expect(address.getByText(/^Uploaded, until /)).toBeVisible();
  await address.getByRole('button', { name: 'Test page' }).click();
  const [second] = await Promise.all([page.waitForEvent('popup'), page.getByRole('link', { name: 'Open test page' }).click()]);
  await second.getByLabel('Team').fill('red');
  await expect(second.getByRole('heading')).toHaveText('Typing');
  // The form of the page itself still works.
  await second.getByRole('button', { name: 'Next' }).click();
  await expect(page.getByRole('dialog').getByRole('listitem').filter({ hasText: 'Survey sent' })).toBeVisible();
  expect(heard).toEqual([]);
  await new Promise((done) => elsewhere.close(done));
});

test('a button is the answer, and the end is at another address', async ({ page, newPage, machine }) => {
  const heard: string[] = [];
  const elsewhere = createHttpServer((request, answer) => {
    if (request.url !== '/favicon.ico') heard.push(`${request.method} ${request.url} ${request.headers.referer ?? 'from nowhere'}`);
    answer.writeHead(200, { 'content-type': 'text/html' }).end('<h1>The real portal</h1>');
  });
  await new Promise<void>((done) => elsewhere.listen(0, '127.0.0.1', done));
  const end = `http://127.0.0.1:${(elsewhere.address() as AddressInfo).port}/welcome`;
  const { agent, company } = await world(newPage, machine);
  const engagement = await openEngagement(page, company);
  const scenario = `/api/v1${await newScenario(page, company, 'Question')}`;
  const html = '<title>Question</title><h1>Do you use the VPN?</h1><form><button name="vpn" value="yes">Yes</button> <button name="vpn" value="no">No</button></form>';
  const { fields } = await api(page, 'POST', `${scenario}/import`, { name: 'Question', html });
  expect(fields).toEqual([{ name: 'vpn', label: 'vpn', handling: 'keep' }]);
  await api(page, 'PATCH', scenario, { redirect_url: end });

  await page.goto(engagement);
  const port = await freePort();
  await addAddress(page, agent.name, port);
  await pick(page.getByRole('combobox', { name: 'The test link shows' }), 'Question');
  await page.getByRole('button', { name: 'Save' }).click();
  const address = row(page, `https://localhost:${port}`);
  await expect(address.getByText(/^Uploaded, until /)).toBeVisible();
  await address.getByRole('button', { name: 'Test page' }).click();
  const [second] = await Promise.all([page.waitForEvent('popup'), page.getByRole('link', { name: 'Open test page' }).click()]);
  await expect(second.getByRole('heading')).toHaveText('Do you use the VPN?');
  const events = page.getByRole('dialog').getByRole('listitem');
  await expect(events.filter({ hasText: 'Question opened' })).toHaveCount(1);
  // Moving is enough, and it is told only once.
  for (const x of [20, 60, 100]) await second.mouse.move(x, 80);
  await expect(events.filter({ hasText: 'Somebody moved or typed on Question' })).toHaveCount(1);
  await second.mouse.move(30, 30);
  await second.getByRole('button', { name: 'Yes' }).click();
  await expect(second.getByRole('heading')).toHaveText('The real portal');
  expect(second.url()).toBe(end);
  await expect(events.filter({ hasText: 'Question sent' })).toHaveCount(1);
  await expect(events.filter({ hasText: 'The end was reached' })).toHaveCount(1);
  await expect(events).toHaveCount(4);
  await checkPhone(page);
  // The other address does not learn from where somebody comes.
  expect(heard).toEqual(['GET /welcome from nowhere']);
  await new Promise((done) => elsewhere.close(done));
});

test('whoever has no link gets the neutral page', async ({ page, newPage, machine }) => {
  const { agent, company } = await world(newPage, machine);
  await openEngagement(page, company);
  for (const [name, html] of [['Nothing here', '<h1>There is nothing here</h1>'], ['Login', '<form><input name="user"><button>Go</button></form>']]) {
    const scenario = await newScenario(page, company, name);
    await api(page, 'POST', `/api/v1${scenario}/import`, { name, html });
  }
  await page.reload();
  const port = await freePort();
  await addAddress(page, agent.name, port);
  const others = page.getByRole('combobox', { name: 'Everybody without a link sees' });
  await pick(others, 'A page of a scenario');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Choose a scenario.')).toBeVisible();
  const scenario = page.getByRole('combobox', { name: 'Scenario', exact: true });
  await scenario.press('ArrowDown');
  await expect(page.getByRole('option')).toHaveText(['Nothing here']);
  await page.getByRole('option', { name: 'Nothing here' }).click();
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  const url = `https://localhost:${port}`;
  const address = row(page, url);
  await expect(address.getByText(/^Uploaded, until /)).toBeVisible();
  await expect(address).toContainText('Without a link: Nothing here');
  const seen = async () => {
    const answer = await page.request.get(`${url}/any`, { maxRedirects: 0 });
    return `${answer.status()} ${answer.headers().location ?? (await answer.text())}`;
  };
  await expect.poll(seen).toContain('404 <h1>There is nothing here</h1>');

  await address.getByRole('button', { name: 'Change' }).click();
  await expect(others).toHaveValue('A page of a scenario');
  await pick(others, 'Another website');
  await page.getByLabel('Website', { exact: true }).fill('localhost');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/^Enter a whole address/)).toBeVisible();
  await page.getByLabel('Website', { exact: true }).fill('https://www.example.com');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(address).toContainText('Without a link: https://www.example.com/');
  await expect.poll(seen).toBe('303 https://www.example.com/');
  await checkPhone(page);

  await address.getByRole('button', { name: 'Change' }).click();
  await pick(others, 'Not found');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(address).not.toContainText('Without a link');
  await expect.poll(seen).toContain('404 ');
  expect(await seen()).not.toContain('nothing here');

  // Somebody tries links out.
  await expect(address).not.toContainText('Wrong links');
  for (let n = 0; n < 12; n++) await page.request.get(`${url}/${'abcdefghijkl'[n].repeat(25)}a/start`);
  await expect(async () => {
    await page.reload();
    await expect(address.getByText(/^Wrong links: 12 since /)).toBeVisible({ timeout: 1000 });
  }).toPass();
  await expect(address.getByText(/^Somebody was trying out links, last on /)).toBeVisible();
  await checkPhone(page);
  await page.getByRole('button', { name: /^Notifications/ }).click();
  await expect(page.getByText('Somebody is trying out links')).toBeVisible();
});

test('removing or moving an address says when its agent is out of reach', async ({ page, newPage, machine }) => {
  const { agent, company } = await world(newPage, machine);
  await openEngagement(page, company);
  const port = await freePort();
  await addAddress(page, agent.name, port);
  await page.getByRole('button', { name: 'Save' }).click();
  const address = row(page, `https://localhost:${port}`);
  await expect(address.getByText(/^Uploaded, until /)).toBeVisible();
  const dialog = page.getByRole('dialog');
  const warning = dialog.getByText(`${agent.name} is offline and may go on serving https://localhost:${port}`);
  const command = dialog.getByText('sudo siphon-agent stop');

  // While the agent is there, it is told at once.
  await address.getByRole('button', { name: 'Remove' }).click();
  await expect(dialog.getByText(`Nothing is served at https://localhost:${port} any more.`)).toBeVisible();
  await expect(command).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Cancel' }).click();

  await machine.stop();
  await page.reload();
  await expect(address.getByText('offline')).toBeVisible();
  await address.getByRole('button', { name: 'Change' }).click();
  await expect(dialog.getByLabel('Port')).toHaveValue(String(port));
  await expect(warning).toHaveCount(0);
  await dialog.getByLabel('Port').fill(String(await freePort()));
  await expect(warning).toBeVisible();
  await expect(command).toBeVisible();
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Cancel' }).click();

  await address.getByRole('button', { name: 'Remove' }).click();
  await expect(warning).toBeVisible();
  await expect(command).toBeVisible();
  await expect(dialog.getByText('Nothing is served')).toHaveCount(0);
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Remove' }).click();
  await expect(page.getByText('No web address yet.')).toBeVisible();
});

test('strangers get what the operator wrote', async ({ page, newPage, machine }) => {
  const { agent, company } = await world(newPage, machine);
  await openEngagement(page, company);
  const port = await freePort();
  await addAddress(page, agent.name, port);
  const dialog = page.getByRole('dialog');
  const others = page.getByRole('combobox', { name: 'Everybody without a link sees' });
  const save = () => dialog.getByRole('button', { name: 'Save' }).click();
  await dialog.getByRole('button', { name: 'Change the page' }).click();
  const code = dialog.getByRole('textbox', { name: 'HTML and CSS' });
  await expect(code).toContainText('<h1>Not found</h1>');
  await expect(code).toContainText('<style>');
  const html = '<style>h1 { color: rgb(1, 2, 3) }</style><h1>Gone fishing</h1>';
  const write = async (editor: Locator, text: string) => {
    await editor.click();
    await page.keyboard.press('Control+a');
    await page.keyboard.insertText(text);
  };
  await write(code, html);
  await dialog.getByRole('button', { name: 'Preview' }).click();
  const seenThere = page.frameLocator('iframe[title="What everybody without a link sees"]').getByRole('heading');
  await expect(seenThere).toHaveText('Gone fishing');
  await expect(seenThere).toHaveCSS('color', 'rgb(1, 2, 3)');
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Code' }).click();
  await write(code, '<form><input name="pin"></form>');
  await save();
  await expect(dialog.getByText(/^There is a field in line 1\. Nobody should be able to type anything here/)).toBeVisible();
  await write(code, html);
  await save();
  const url = `https://localhost:${port}`;
  const address = row(page, url);
  await expect(address).toContainText('Without a link: your own page');
  const get = () => page.request.get(`${url}/any`, { maxRedirects: 0 });
  const seen = async () => `${(await get()).status()} ${await (await get()).text()}`;
  await expect.poll(seen).toBe(`404 ${html}`);

  // It is there again, also after a change of something else.
  await address.getByRole('button', { name: 'Change' }).click();
  await expect(dialog.getByText('This is a page of your own.')).toBeVisible();
  await save();
  await expect(dialog).toHaveCount(0);
  await address.getByRole('button', { name: 'Change' }).click();
  await dialog.getByRole('button', { name: 'Change the page' }).click();
  await expect(code).toContainText('Gone fishing');
  await dialog.getByRole('button', { name: 'Back to the usual page' }).click();
  await expect(code).toContainText('<h1>Not found</h1>');
  await save();
  await expect(address).not.toContainText('Without a link');
  await expect.poll(seen).toContain('<h1>Not found</h1>');

  // An answer of which every part can be chosen.
  await address.getByRole('button', { name: 'Change' }).click();
  await pick(others, 'Custom answer');
  await expect(dialog.getByLabel('Status')).toHaveValue('404');
  await expect(dialog.getByLabel('Name 1')).toHaveValue('Content-Type');
  await checkPhone(page);
  await dialog.getByLabel('Status').fill('99');
  await save();
  await expect(dialog.getByText('Enter a whole number from 200 to 599.')).toBeVisible();
  await dialog.getByLabel('Status').fill('503');
  await dialog.getByLabel('Value 1').fill('application/json');
  await expect(dialog.getByRole('button', { name: 'Preview' })).toHaveCount(0);
  const remove = dialog.getByRole('button', { name: /^Remove header/ });
  for (let left = await remove.count(); left > 1; left--) await remove.last().click();
  await dialog.getByRole('button', { name: 'Add header' }).click();
  await dialog.getByLabel('Name 2').fill('Content-Length');
  await dialog.getByLabel('Value 2').fill('3600');
  await write(dialog.getByRole('textbox', { name: 'Content', exact: true }), '{"error": "closed"}');
  await save();
  await expect(dialog.getByText('“Content-Length”: The agent writes this itself.')).toBeVisible();
  await dialog.getByLabel('Name 2').fill('Retry-After');
  await save();
  await expect(address).toContainText('Without a link: a custom answer with status 503');
  await expect.poll(seen).toBe('503 {"error": "closed"}');
  expect(Object.keys((await get()).headers()).sort()).toEqual(['content-length', 'content-type', 'date', 'retry-after']);
  await checkPhone(page);

  await address.getByRole('button', { name: 'Change' }).click();
  await expect(dialog.getByLabel('Status')).toHaveValue('503');
  await expect(dialog.getByLabel('Value 2')).toHaveValue('3600');
  await expect(dialog.getByRole('textbox', { name: 'Content', exact: true })).toHaveText('{"error": "closed"}');
});

test('a certificate is uploaded with its key', async ({ page, newPage, machine }) => {
  const { agent, company } = await world(newPage, machine);
  await openEngagement(page, company);
  const [right, other] = await Promise.all([certificateFor('localhost'), certificateFor('other.example.com')]);
  const only = (what: 'CERTIFICATE' | 'PRIVATE KEY', text: string) => pemFile(`${what}.pem`, new RegExp(`-----BEGIN ${what}[^]*END ${what}-----`).exec(text)![0]);
  const port = await freePort();
  await addAddress(page, agent.name, port);
  await page.getByLabel('Certificate file').setInputFiles([]);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Choose the file with the certificate.')).toBeVisible();
  await page.getByLabel('Certificate file').setInputFiles(only('CERTIFICATE', other));
  await page.getByLabel('Key file').setInputFiles(only('PRIVATE KEY', right));
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('The certificate is for other.example.com, not for localhost.')).toBeVisible();
  await page.getByLabel('Certificate file').setInputFiles(only('CERTIFICATE', right));
  await page.getByLabel('Key file').setInputFiles(only('PRIVATE KEY', other));
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/This key does not belong to this certificate/)).toBeVisible();
  await page.getByLabel('Key file').setInputFiles(only('PRIVATE KEY', right));
  await page.getByRole('button', { name: 'Save' }).click();
  const address = row(page, `https://localhost:${port}`);
  await expect(address).toHaveCount(1);
  await expect(address.getByText(/^Uploaded, until /)).toBeVisible();

  // Changing something else keeps it, and needs no file.
  await address.getByRole('button', { name: 'Change' }).click();
  const another = await freePort();
  await page.getByLabel('Port').fill(String(another));
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(row(page, `https://localhost:${another}`).getByText(/^Uploaded, until /)).toBeVisible();
});

test('a certificate from before stays until another one is uploaded', async ({ page, newPage }) => {
  const { company } = await newAccounts(newPage);
  await openEngagement(page, company);
  const before = { kind: 'local', status: 'ready', not_after: '2027-03-01T00:00:00Z', problem: null };
  const address = {
    id: '7a1f3a52-3a63-4c39-8f0e-0a4a1b2c3d4e', agent: { id: '7a1f3a52-3a63-4c39-8f0e-0a4a1b2c3d4f', name: 'Old agent', address: '', online: true, removed: false }, host: 'portal.example.com', port: 443, https: true, url: 'https://portal.example.com',
    certificate: before, test_scenario: null, neutral: { kind: 'not_found', scenario: null, url: null, status: null, own: false }, wrong_links: null, problem: null,
  };
  const asked: string[] = [];
  await page.route('**/addresses', (route) => route.fulfill({ json: [address] }));
  await page.route(`**/addresses/${address.id}**`, (route) => {
    asked.push(`${route.request().method()} ${route.request().postDataJSON()?.certificate}`);
    return route.fulfill({ json: address });
  });
  await page.route(`**/addresses/${address.id}/certificate`, (route) => {
    asked.push('PUT');
    address.certificate = { ...before, kind: 'own' };
    return route.fulfill({ json: address });
  });
  await page.reload();
  const line = row(page, 'https://portal.example.com');
  await expect(line.getByText(/^From SIPHON, until /)).toBeVisible();
  await line.getByRole('button', { name: 'Change' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('This address still has a certificate from SIPHON.')).toBeVisible();
  const authority = page.waitForEvent('download');
  await dialog.getByRole('link', { name: "Download the authority's certificate" }).click();
  expect(await readFile(await (await authority).path(), 'utf8')).toContain('BEGIN CERTIFICATE');
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  expect(asked).toEqual(['PATCH undefined']);

  // It is for this name only.
  await line.getByRole('button', { name: 'Change' }).click();
  await dialog.getByLabel('Host name').fill('new.example.com');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog.getByText('Choose the file with the certificate.')).toBeVisible();
  await dialog.getByLabel('Host name').fill('portal.example.com');
  await dialog.getByLabel('Certificate file').setInputFiles(pemFile('new.pem', await certificateFor('portal.example.com')));
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(line.getByText(/^Uploaded, until /)).toBeVisible();
  expect(asked).toEqual(['PATCH undefined', 'PATCH undefined', 'PUT']);
});

test('a port that another program uses is named', async ({ page, newPage, machine }) => {
  const { admin, agent, company } = await world(newPage, machine);
  await openEngagement(page, company);
  const other = createServer().listen(0);
  try {
    await new Promise((done) => other.once('listening', done));
    const { port } = other.address() as AddressInfo;
    await addAddress(page, agent.name, port);
    await page.getByLabel('HTTPS').uncheck();
    await page.getByRole('button', { name: 'Save' }).click();
    const problem = `Port ${port} is used by another program on this machine.`;
    await expect(row(page, `http://localhost:${port}`).getByText(problem)).toBeVisible();
    await admin.goto(`/admin/agents/${agent.id}`);
    await expect(admin.getByText(problem)).toBeVisible();
  } finally {
    other.close();
  }
});

test('a stop counts only when the agent confirms it', async ({ page, newPage, machine }) => {
  const { agent, company } = await world(newPage, machine);
  await openEngagement(page, company);
  await addAddress(page, agent.name, await freePort());
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/^Uploaded, until /)).toBeVisible();
  await machine.stop();
  await page.reload();
  await expect(row(page, 'https://localhost').getByText('offline')).toBeVisible();

  await page.getByRole('button', { name: 'Stop everything' }).click();
  await expect(page.getByRole('dialog').getByText(`${agent.name} is offline`)).toBeVisible();
  await checkPhone(page);
  await page.getByRole('button', { name: 'Stop', exact: true }).click();
  await expect(engagementState(page)).toHaveText('Stop not confirmed');
  const notice = page.getByRole('region', { name: /did not confirm/ });
  await expect(notice.getByText(agent.name)).toBeVisible();
  await expect(notice.getByText('sudo siphon-agent stop')).toBeVisible();
  await expect(page.getByText('Test pages do not answer while the engagement is stopped.')).toBeVisible();
  await expect(page.getByText('Nothing is sent or served for this engagement')).toHaveCount(0);
  await checkPhone(page);
  await page.goto(`/companies/${company.id}/engagements`);
  await expect(engagementState(page)).toHaveText('Stop not confirmed');
  await page.goBack();

  machine.start();
  await expect(engagementState(page)).toHaveText('Stopped');
  await expect(page.getByText('Nothing is sent or served for this engagement')).toBeVisible();
  await expect(notice).toHaveCount(0);
});
