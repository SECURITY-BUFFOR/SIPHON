// What tests of campaigns have in common.
import type { Page } from '@playwright/test';
import { api, expect, login, mailServer, newScenario, running, type Client } from './helpers';
import { newAddress } from './machine';

export const state = (page: Page) => page.getByTestId('campaign-state');
export const button = (page: Page, name: string | RegExp) => page.getByRole('button', { name, exact: true });
export const part = (page: Page, name: string) => page.getByRole('region', { name });
/** One thing that a campaign needs. */
export const line = (page: Page, text: string | RegExp) => part(page, 'Before it can start').getByRole('listitem').filter({ hasText: text });
/** One row of what was chosen. */
export const row = (page: Page, name: string) => page.getByRole('group', { name, exact: true });
export const save = (page: Page) => page.getByRole('dialog').getByRole('button', { name: 'Save' }).click();
/** The backup at the start takes a while with this many tests side by side. */
export const PATIENT = { timeout: 30_000 };

export type Mail = Awaited<ReturnType<typeof mailServer>>;
export type Made = Record<'sender' | 'list' | 'scenario', string>;

/** What a company needs for a campaign; `page` belongs to its operator, `admin` to an administrator. */
export async function stocked(page: Page, admin: Page, company: Client, mail: Mail, people: string[]): Promise<Made> {
  const operator = company.people[0];
  await api(admin, 'PATCH', `/api/v1/companies/${company.id}`, { support_address: 'help@acme.com' });
  await api(admin, 'PATCH', `/api/v1/users/${operator.id}`, { email: 'jan@tester.example', first_name: 'Jan' });
  const of = `/api/v1/companies/${company.id}`;
  const scenario = (await newScenario(page, company, 'Remote work', 'example')).split('/').pop()!;
  await api(page, 'POST', `${of}/services`, { name: 'Company VPN', kind: 'vpn' });
  const sender = await api(page, 'POST', `${of}/senders`, {
    name: 'Relay', host: '127.0.0.1', port: mail.port, encryption: 'none', username: 'campaigns', password: 'Right-pass-1', from_name: 'HR team', from_address: 'hr@acme-portal.example', per_minute: 600,
  });
  const list = await api(page, 'POST', `${of}/lists`, { name: 'All staff' });
  for (const email of people) await api(page, 'POST', `/api/v1/lists/${list.id}/people`, { email, first_name: email.split('@')[0], last_name: 'Nowak' });
  return { sender: sender.id, list: list.id, scenario };
}

/** A campaign with all of it at an agent that runs. */
export async function another(page: Page, engagement: string, company: Client, agent: string, { sender, list, scenario }: Made) {
  const address = await newAddress(page, engagement, agent);
  const made = await api(page, 'POST', `/api/v1${engagement}/campaigns`, { scenario });
  const url = `/campaigns/${made.id}`;
  await api(page, 'PATCH', `/api/v1${url}`, { sender, address: address.id, lists: [list], schedule: { days: 0 } });
  const copy = `/api/v1/scenarios/${made.scenario.id}`;
  const [service] = await api(page, 'GET', `/api/v1/companies/${company.id}/services`);
  const signIn = (await api(page, 'GET', copy)).stages[1];
  await api(page, 'PATCH', `${copy}/stages/${signIn.id}`, { service: service.id, version: signIn.version });
  return url;
}

/** Everything that a company needs, and a campaign with it. */
export async function ready(page: Page, admin: Page, company: Client, agent: string, mail: Mail, people: string[]) {
  await login(page, company.people[0].username, company.people[0].password);
  const engagement = await running(page, company);
  const made = await stocked(page, admin, company, mail, people);
  const url = await another(page, engagement, company, agent, made);
  return { url, engagement, list: made.list, made };
}

/** The link in an email. */
export const linkIn = (email: string) => /https:\/\/localhost:\d+\/[^\s"<]+/.exec(email.replace(/=\r\n/g, '').replace(/=3D/g, '='))![0];

/** A file in an email, as whoever saves it has it. */
export function fileIn(email: string, name: string): string {
  const parts = email.split(/\r\n--[^\r\n]+/);
  const part = parts.find((p) => p.split('\r\n\r\n')[0].includes(`"${name}"`))!;
  return Buffer.from(part.slice(part.indexOf('\r\n\r\n')), 'base64').toString();
}

/** Starts a campaign and waits until all its emails are there. */
export async function start(page: Page, url: string, mail: Mail, people: number) {
  await page.goto(url);
  await expect(button(page, 'Start')).toBeEnabled(PATIENT);
  await button(page, 'Start').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Start' }).click();
  await expect.poll(() => mail.emails.length, PATIENT).toBe(people);
}

/** The email to this person. */
export const emailTo = (mail: Mail, address: string) => mail.emails.find((email) => email.includes(`<${address}>`))!;

/** Opens a link and answers the questionnaire of the example. */
export async function answer(visitor: Page, link: string) {
  await visitor.goto(link);
  await visitor.getByLabel('How many days a week do you work from home?').selectOption('3 or 4 days');
  await visitor.getByLabel('Both').check();
  await visitor.getByRole('button', { name: 'Continue' }).click();
  await expect(visitor.getByRole('heading', { name: 'Sign in' })).toBeVisible();
}

/** Types something on the sign-in page of the example. */
export async function signIn(visitor: Page, username: string, password: string) {
  await visitor.getByLabel('User name').fill(username);
  await visitor.getByLabel('Password').fill(password);
  await visitor.getByRole('button', { name: 'Sign in' }).click();
}
