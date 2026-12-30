import { createHmac, generateKeyPairSync } from 'node:crypto';
import { createServer } from 'node:net';
import { crc32 } from 'node:zlib';
import { expect, test as base, type Locator, type Page } from '@playwright/test';

/** An administrator that no other worker uses. */
export const username = `${process.env.E2E_USERNAME}-${process.env.TEST_PARALLEL_INDEX ?? 0}`;
export const password = process.env.E2E_PASSWORD || '';
export const backupKey = process.env.E2E_BACKUP_KEY || '';

/** Answers the pages expect: not signed in yet, wrong input, no right, a rule in the way. */
const EXPECTED = [400, 401, 403, 409];

/** What the frame for pages that others wrote says when it keeps them from loading something. */
const LOCKED = /violates the following Content Security Policy directive: "(img-src data:|media-src data:|font-src data:|style-src 'unsafe-inline' data:|default-src 'none')"/;

function watchConsole(page: Page, problems: string[], expected = EXPECTED) {
  page.on('console', (m) => {
    const status = Number(/^Failed to load resource: .* status of (\d+)/.exec(m.text())?.[1]);
    if (m.type() === 'error' && !expected.includes(status) && !LOCKED.test(m.text())) problems.push(`${m.text()} ${m.location().url}`);
  });
  page.on('pageerror', (e) => problems.push(String(e)));
}

/** A test that fails when a page writes an error to the browser's console. */
export const test = base.extend<{ newPage: (alsoExpected?: number) => Promise<Page> }>({
  page: async ({ page }, use) => {
    const problems: string[] = [];
    watchConsole(page, problems);
    await use(page);
    expect(problems, 'errors in the console').toEqual([]);
  },
  /** A browser of its own, for a second person. */
  newPage: async ({ browser }, use) => {
    const problems: string[] = [];
    const open: Page[] = [];
    await use(async (alsoExpected) => {
      const page = await (await browser.newContext()).newPage();
      watchConsole(page, problems, alsoExpected ? [...EXPECTED, alsoExpected] : EXPECTED);
      open.push(page);
      return page;
    });
    for (const page of open) await page.context().close();
    expect(problems, 'errors in the console').toEqual([]);
  },
});
export { expect };

/** Checks the current page at phone width: nothing may stick out sideways. */
export async function checkPhone(page: Page) {
  const size = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 844 });
  await expect
    .poll(() => page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), { message: `${page.url()} is too wide for a phone` })
    .toBeLessThanOrEqual(0);
  await page.setViewportSize(size);
}

/** With all the room that a page in Design needs. Playwright does not find its places in a page that is shown smaller. */
/**
 * In a page that is opened after this, a minute goes by while the answer to a DELETE is on its way:
 * whatever the page does again and again happens then.
 */
export async function slowDelete(page: Page) {
  await page.clock.install();
  await page.route('**/api/v1/**', async (route) => {
    if (route.request().method() !== 'DELETE') return route.fallback();
    const response = await route.fetch();
    await page.clock.fastForward(60_000);
    await page.waitForTimeout(500);
    await route.fulfill({ response });
  });
}

export const largeWindow = (page: Page) => page.setViewportSize({ width: 1960, height: 1000 });

export async function login(page: Page, name = username, secret = password) {
  await page.goto('/login');
  await page.getByLabel('Username').fill(name);
  await page.getByLabel('Password').fill(secret);
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page).not.toHaveURL(/\/login/);
}

/** The button for administrator mode in the bar at the top. */
export const adminMode = (page: Page, turn: 'on' | 'off') => page.getByRole('banner').getByRole('button', { name: `Switch ${turn} administrator mode` });

/** Switches administrator mode on, confirming the password if asked. */
export async function enableAdmin(page: Page) {
  await adminMode(page, 'on').click();
  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page.getByTitle('Administrator mode is on')).toBeVisible();
}

/** A request with the session of the page; fails the test when it is refused. */
export async function api<T = any>(page: Page, method: string, path: string, body?: unknown): Promise<T> {
  const csrf = (await page.context().cookies()).find((c) => c.name === 'siphon_csrf')?.value ?? '';
  const res = await page.request.fetch(path, { method, headers: { 'X-CSRFToken': csrf }, data: body });
  expect(res.ok(), `${method} ${path}: ${res.status()} ${await res.text()}`).toBeTruthy();
  return res.status() === 204 ? (null as T) : await res.json();
}

/** Uploads a file as a form does. */
export async function apiUpload(page: Page, path: string, name: string, content: string | Buffer) {
  const csrf = (await page.context().cookies()).find((c) => c.name === 'siphon_csrf')?.value ?? '';
  const mimeType = name.endsWith('.css') ? 'text/css' : 'image/png';
  const res = await page.request.post(path, { headers: { 'X-CSRFToken': csrf }, multipart: { file: { name: name.split('/').pop()!, mimeType, buffer: Buffer.from(content) } } });
  expect(res.ok(), `${path}: ${res.status()} ${await res.text()}`).toBeTruthy();
}

let counter = 0;
/** A name no other test uses. */
export const unique = (prefix: string) => `${prefix}-${process.pid}-${Date.now().toString(36)}${counter++}`;

export type Account = { id: string; username: string; password: string };

/** A new account; `page` must be in administrator mode. */
export async function newUser(page: Page, more: Record<string, unknown> = {}): Promise<Account> {
  const account = { username: unique('user'), password: 'Another-Pass-91!' };
  const { id } = await api(page, 'POST', '/api/v1/users', { ...account, ...more });
  return { id, ...account };
}

export type Client = { id: string; name: string; people: Account[] };

/** A company with one new account for each list of roles; `page` must be in administrator mode. */
export async function newCompany(page: Page, ...people: string[][]): Promise<Client> {
  const name = unique('Acme');
  const { id } = await api(page, 'POST', '/api/v1/companies', { name, time_zone: 'Europe/Warsaw' });
  const accounts: Account[] = [];
  for (const roles of people) {
    const account = await newUser(page);
    await api(page, 'PUT', `/api/v1/companies/${id}/members/${account.id}`, { roles });
    accounts.push(account);
  }
  return { id, name, people: accounts };
}

/** An administrator, and a company with an operator and a viewer. */
export async function newAccounts(newPage: () => Promise<Page>) {
  const admin = await newPage();
  await login(admin);
  await enableAdmin(admin);
  const company = await newCompany(admin, ['operator'], ['viewer']);
  const [operator, viewer] = company.people;
  return { admin, company, operator, viewer };
}

/** A date this many days from today, as a date field takes it. */
export const day = (offset: number) => new Date(Date.now() + offset * 86_400_000).toISOString().slice(0, 10);
export const pdf = (name: string) => ({ name, mimeType: 'application/pdf', buffer: Buffer.from(`%PDF-1.4 ${name}`) });
/** A ZIP with these files, as they are. */
export function zip(name: string, files: Record<string, string | Buffer>) {
  const parts: Buffer[] = [];
  const list: Buffer[] = [];
  let at = 0;
  for (const [path, content] of Object.entries(files)) {
    const data = Buffer.from(content);
    const file = Buffer.from(path);
    const facts = Buffer.alloc(26);
    facts.writeUInt16LE(20, 0);
    facts.writeUInt16LE(0x800, 2); // names in UTF-8
    facts.writeUInt32LE(crc32(data), 10);
    facts.writeUInt32LE(data.length, 14);
    facts.writeUInt32LE(data.length, 18);
    facts.writeUInt16LE(file.length, 22);
    const end = Buffer.alloc(14);
    end.writeUInt32LE(at, 10);
    const [local, central, version] = [Buffer.from('PK\x03\x04'), Buffer.from('PK\x01\x02'), Buffer.from([20, 0])];
    parts.push(local, facts, file, data);
    list.push(central, version, facts, end, file);
    at += 30 + file.length + data.length;
  }
  const directory = Buffer.concat(list);
  const tail = Buffer.alloc(22);
  tail.write('PK\x05\x06', 'latin1');
  tail.writeUInt16LE(Object.keys(files).length, 8);
  tail.writeUInt16LE(Object.keys(files).length, 10);
  tail.writeUInt32LE(directory.length, 12);
  tail.writeUInt32LE(at, 16);
  return { name, mimeType: 'application/zip', buffer: Buffer.concat([...parts, directory, tail]) };
}
/** A picture of one dot. */
export const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64');

/** What the library begins with. */
export const EXAMPLE = 'Staff survey with sign-in';
/** A scenario of the company, made by the operator who is signed in on `page`; returns its address. */
export async function newScenario(page: Page, company: Client, name: string, from: 'empty' | 'example' = 'empty'): Promise<string> {
  if (from === 'empty') return `/scenarios/${(await api(page, 'POST', `/api/v1/companies/${company.id}/scenarios`, { name })).id}`;
  const entry = (await api(page, 'GET', '/api/v1/library')).find((s: { name: string }) => s.name === EXAMPLE);
  return `/scenarios/${(await api(page, 'POST', `/api/v1/scenarios/${entry.id}/copy`, { company: company.id, name })).id}`;
}

export const engagementState = (page: Page) => page.getByTestId('engagement-state');

/** An engagement that is ready and runs today, made by the operator who is signed in on `page`. */
export async function running(page: Page, company: Client): Promise<string> {
  const { id } = await api(page, 'POST', `/api/v1/companies/${company.id}/engagements`, { name: 'Staff test' });
  await api(page, 'PATCH', `/api/v1/engagements/${id}`, {
    approver: { name: 'Anna Kowalska', role: 'CISO', contact: 'anna@acme.com' },
    emergency_contact: { name: 'Service desk', contact: '+48 22 555 01 00' },
  });
  await api(page, 'PUT', `/api/v1/engagements/${id}/scope`, { domains: ['acme.com'], starts_on: day(-2), ends_on: day(30) });
  const csrf = (await page.context().cookies()).find((c) => c.name === 'siphon_csrf')!.value;
  const upload = await page.request.post(`/api/v1/engagements/${id}/authorizations`, { headers: { 'X-CSRFToken': csrf }, multipart: { file: pdf('Signed.pdf') } });
  expect(upload.ok()).toBeTruthy();
  return `/engagements/${id}`;
}

/** Types into a field with suggestions and takes the one with this name. */
export async function choose(page: Page, label: string, option: string) {
  await page.getByRole('combobox', { name: label }).click();
  await page.keyboard.type(option);
  await page.getByRole('option', { name: option, exact: true }).click();
}

/** Opens a list and takes the entry with this name. */
export async function pick(list: Locator, option: string | RegExp) {
  await list.press('ArrowDown');
  await list.page().getByRole('option', { name: option, exact: true }).click();
}

/** The code an authenticator app shows; `step` 1 is the one after the current one. */
export function totp(secret: string, step = 0): string {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  const bits = [...secret.replace(/[=\s]/g, '')].map((c) => alphabet.indexOf(c).toString(2).padStart(5, '0')).join('');
  const key = Buffer.from((bits.match(/.{8}/g) ?? []).map((b) => parseInt(b, 2)));
  const time = Buffer.alloc(8);
  time.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30_000) + step));
  const mac = createHmac('sha1', key).update(time).digest();
  const at = mac[19] & 15;
  return String((mac.readUInt32BE(at) & 0x7fffffff) % 1_000_000).padStart(6, '0');
}

/** An agent that is set up and never runs; `admin` must be in administrator mode. */
export async function quietAgent(admin: Page): Promise<{ id: string; name: string }> {
  const name = unique('Quiet');
  const { agent, setup } = await api(admin, 'POST', '/api/v1/agents', { name });
  const key = generateKeyPairSync('ed25519').publicKey.export({ format: 'der', type: 'spki' }).subarray(-32);
  const code = / -- \S+ (\S+)/.exec(setup.command)![1];
  await api(admin, 'POST', '/api/agent/v1/enroll', { code, public_key: key.toString('base64'), version: 'test' });
  return { id: agent.id, name };
}

/**
 * A mail server that takes only this password, without encryption, and keeps the emails it gets.
 * For the addresses in `unknown` it has no mailbox.
 */
export async function mailServer(password: string) {
  const emails: string[] = [];
  const unknown = new Set<string>();
  const server = createServer((socket) => {
    const say = (line: string) => socket.write(`${line}\r\n`);
    let email: string | null = null;
    say('220 mail');
    socket.on('error', () => {});
    socket.on('data', (data) => {
      if (email !== null) {
        email += data.toString();
        if (!email.endsWith('\r\n.\r\n')) return;
        emails.push(email);
        email = null;
        return say('250 ok');
      }
      const said = data.toString().trim();
      if (said.startsWith('EHLO')) say('250-mail\r\n250 AUTH PLAIN');
      else if (said.startsWith('AUTH PLAIN ')) say(Buffer.from(said.slice(11), 'base64').toString().endsWith(`\0${password}`) ? '235 ok' : '535 Wrong password');
      else if (said === 'DATA') {
        email = '';
        say('354 go on');
      } else if (said === 'QUIT') say('221 bye');
      else say(unknown.has(/^RCPT TO:<(.*)>/.exec(said)?.[1] ?? '') ? '550 No such mailbox' : '250 ok');
    });
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  return { emails, unknown, port: (server.address() as { port: number }).port, close: () => server.close() };
}

/** Signs in and gives the account a second factor. Returns what makes its codes. */
export async function secondFactor(page: Page, account: Account): Promise<string> {
  await login(page, account.username, account.password);
  // Adding one needs a second sign-in.
  await api(page, 'POST', '/api/v1/auth/login', { username: account.username, password: account.password });
  const register = '/api/v1/users/self/mfa/register/totp';
  const { s: secret } = await api(page, 'POST', `${register}/begin`, {});
  await api(page, 'POST', `${register}/complete`, { code: totp(secret) });
  return secret;
}
