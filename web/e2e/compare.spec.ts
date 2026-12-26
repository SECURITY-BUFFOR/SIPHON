import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { another, answer, linkIn, part, PATIENT, ready, signIn, start, type Mail } from './campaigns';
import { api, checkPhone, enableAdmin, expect, login, mailServer, newCompany, pick } from './helpers';
import { test, world } from './machine';

// This browser does not know who signed the certificates here.
test.use({ ignoreHTTPSErrors: true });

const row = (page: Page, table: string, name: string) => part(page, table).getByRole('row').filter({ hasText: name });

/** A line of "How far people went". */
const step = (page: Page, name: string) => part(page, 'How far people went').getByRole('listitem').filter({ hasText: name });

/** The newest email to this person. */
const lastTo = (mail: Mail, address: string) => mail.emails.findLast((email) => email.includes(`<${address}>`))!;

test('the campaigns of a client stand side by side', async ({ page, newPage, machine }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const { url, engagement, list, made } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com', 'jan@acme.com']);
  const { results: onList } = await api(page, 'GET', `/api/v1/lists/${list}/people`);
  for (const p of onList) await api(page, 'PUT', `/api/v1/lists/${list}/people/${p.id}`, { ...p, department: p.first_name === 'jan' ? 'Sales' : 'Finance' });
  const results = `/companies/${company.id}/results`;
  await page.goto(results);
  await expect(page.getByText('No campaign has started yet.')).toBeVisible();
  await checkPhone(page);

  // One is not enough.
  await start(page, url, mail, 2);
  const visitor = await newPage();
  await answer(visitor, linkIn(lastTo(mail, 'anna@acme.com')));
  await signIn(visitor, 'anna', 'example-text-1');
  await expect(step(page, 'Gave a password')).toContainText('50%', PATIENT);
  await page.goto(results);
  await expect(page.getByText('With a second campaign you can compare them here.')).toBeVisible();
  await expect(row(page, 'Campaigns', 'Remote work')).toContainText('50%');

  const second = await another(page, engagement, company, agent.id, made);
  await api(page, 'PATCH', `/api/v1${second}`, { name: 'Payroll portal' });
  await start(page, second, mail, 4);
  const again = await newPage();
  await answer(again, linkIn(lastTo(mail, 'anna@acme.com')));
  await signIn(again, 'anna', 'example-text-2');
  const other = await newPage();
  await other.goto(linkIn(lastTo(mail, 'jan@acme.com')));
  await other.mouse.move(100, 100);
  await other.mouse.move(200, 200);
  await expect(step(page, 'Clicked')).toContainText('100%', PATIENT);
  await expect(step(page, 'Gave a password')).toContainText('50%', PATIENT);

  // The page of the campaign is left while it still reads. It asks for nothing else then.
  let leave = () => {};
  const left = new Promise<void>((done) => (leave = done));
  await page.route(`**/api/v1${second}`, async (route) => {
    const response = await route.fetch();
    await left;
    await route.fulfill({ response });
  });
  await page.waitForRequest(`**/api/v1${second}`);
  await page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('link', { name: company.name }).click();
  await page.getByRole('navigation', { name: 'Company' }).getByRole('link', { name: 'Results' }).click();
  leave();
  await page.unrouteAll({ behavior: 'wait' });
  await expect(page.getByText('are not equally hard to see through')).toBeVisible();
  await expect(row(page, 'Campaigns', 'Payroll portal')).toContainText('100%');
  await expect(row(page, 'Campaigns', 'Payroll portal')).toContainText('2 people');
  await expect(row(page, 'Campaigns', 'Remote work')).toContainText('1 person');
  await expect(row(page, 'Departments', 'Finance')).toContainText('100%100%');
  await expect(row(page, 'Departments', 'Sales')).toContainText('0%0%');
  await pick(page.getByRole('combobox', { name: 'Share that' }), 'clicked');
  await expect(row(page, 'Departments', 'Sales')).toContainText('0%100%');
  await expect(page.getByText('example-text')).toHaveCount(0);
  await checkPhone(page);
  // On a phone each campaign is a block with everything in it.
  await page.setViewportSize({ width: 390, height: 844 });
  const block = (await row(page, 'Campaigns', 'Payroll portal').boundingBox())!;
  expect(block.height).toBeGreaterThan(200);
  expect(block.width).toBeLessThanOrEqual(390);
  await page.setViewportSize({ width: 1280, height: 720 });

  // As a file.
  await page.getByRole('button', { name: 'Save results' }).click();
  await expect(page.getByRole('dialog')).toContainText('The file has names and what people typed.');
  await expect(page.getByRole('dialog').getByText('With whole passwords')).toHaveCount(0);
  await page.getByLabel('CSV').check();
  await pick(page.getByRole('combobox', { name: 'Table' }), 'Gave a password again');
  const [file] = await Promise.all([page.waitForEvent('download'), page.getByRole('dialog').getByRole('button', { name: 'Save' }).click()]);
  expect(file.suggestedFilename()).toMatch(/ results again \d{4}-\d\d-\d\d\.csv$/);
  expect((await readFile(await file.path())).toString()).toContain('anna@acme.com,Finance,2,2,"Remote work, Payroll portal"');

  // What people typed in all of them stands in one table.
  await page.getByRole('button', { name: 'Save results' }).click();
  await page.getByLabel('CSV').check();
  await pick(page.getByRole('combobox', { name: 'Table' }), 'Forms');
  const [typed] = await Promise.all([page.waitForEvent('download'), page.getByRole('dialog').getByRole('button', { name: 'Save' }).click()]);
  const forms = (await readFile(await typed.path())).toString();
  expect(forms).toMatch(/^Remote work,.*anna@acme\.com.*3 or 4 days/m);
  expect(forms).toMatch(/^Payroll portal,.*anna@acme\.com.*e•+2 \(14 characters\)/m);

  // Who did it again.
  const anna = row(page, 'Gave a password more than once', 'anna@acme.com');
  await expect(anna).toContainText('2 of 2');
  await expect(part(page, 'Gave a password more than once').getByRole('row')).toHaveCount(2);
  await anna.getByRole('link', { name: 'Remote work' }).click();
  await expect(page.getByRole('heading', { name: 'anna Nowak' })).toBeVisible();
  await page.goBack();

  // The choice stands in the address.
  await page.getByRole('button', { name: 'Choose campaigns: 2' }).click();
  await page.getByRole('dialog').getByLabel('Remote work').uncheck();
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Show' }).click();
  await expect(page).toHaveURL(new RegExp(`campaigns=${second.split('/').pop()}$`));
  await expect(page.getByRole('button', { name: 'Choose campaigns: 1' })).toBeVisible();
  await expect(row(page, 'Campaigns', 'Remote work')).toHaveCount(0);
  await page.reload();
  await expect(row(page, 'Campaigns', 'Payroll portal')).toHaveCount(1);
  await expect(page.getByText('Choose a second campaign to compare them.')).toBeVisible();
  await page.goto(`${results}?campaigns=nothing`);
  await expect(page.getByText('Choose campaigns from the list.')).toBeVisible();
  await page.getByRole('link', { name: 'Show the last campaigns' }).click();
  await expect(row(page, 'Campaigns', 'Remote work')).toHaveCount(1);
});

test('twelve campaigns with long names fit', async ({ page, newPage }) => {
  const admin = await newPage();
  await login(admin);
  await enableAdmin(admin);
  const company = await newCompany(admin, ['operator']);
  await login(page, company.people[0].username, company.people[0].password);
  const names = ['Holiday request', 'Payroll portal', 'Parcel notice', 'Mandatory_security_awareness_training_for_everybody_2026'];
  const campaigns = Array.from({ length: 12 }, (_, i) => ({
    id: `00000000-0000-4000-8000-${String(i).padStart(12, '0')}`,
    name: names[i % 4], label: `${names[i % 4]} (12.${i + 1})`, engagement: { id: company.id, name: i < 6 ? 'Spring 2026' : 'Autumn 2026' }, started_at: `2026-${String(i + 1).padStart(2, '0')}-12T08:00:00Z`,
    sent: 388, clicked: 171 - 9 * i, password: 88 - 6 * i, real: 61 - 5 * i, reported: 12 + 11 * i, first_report: i ? 60 * (190 - 15 * i) : null, to_decide: i === 11 ? 4 : 0,
  }));
  const departments = ['Accounting', 'Board', 'Customer service', 'Finance', 'Human resources', 'Information technology', 'Legal', 'Logistics', 'Marketing', 'Production', 'Purchasing', 'Research and development', 'Sales', null].map((name, d) => ({
    name,
    campaigns: campaigns.map((_, i) => (d === 1 && i % 3 === 0 ? null : { sent: 40, clicked: 20 - i, password: (d * 5 + i) % 17, real: (d * 3 + i) % 9, reported: i })),
  }));
  const people = ['Anna Nowak', 'Jan Kowalski', 'Ewa Wojciechowska-Brzęczyszczykiewicz'].map((name, i) => ({
    email: `${name.split(' ')[0].toLowerCase()}@acme.com`, first_name: name.split(' ')[0], last_name: name.split(' ')[1], department: 'Finance', of: 12 - i,
    campaigns: campaigns.slice(0, 5 - i).map((c) => ({ id: c.id, label: c.label, participation: c.id })),
  }));
  let shown = 12;
  await page.route(`**/api/v1/companies/${company.id}/results*`, (route) =>
    route.fulfill({
      json: {
        available: [...campaigns].reverse(), campaigns: campaigns.slice(-shown), again: { total: 1204, people },
        departments: departments.map((d) => ({ ...d, campaigns: d.campaigns.slice(-shown) })),
      },
    }),
  );
  await page.goto(`/companies/${company.id}/results`);
  await expect(row(page, 'Campaigns', 'Holiday request')).toHaveCount(3);
  await expect(page.getByText('These are the first 3 of 1,204')).toBeVisible();
  // Those with the lowest share in the last campaign are left out at first.
  await expect(row(page, 'Departments', 'Marketing')).toHaveCount(0);
  await page.getByRole('button', { name: 'Show all 14' }).click();
  await expect(row(page, 'Departments', 'Marketing')).toHaveCount(1);
  await expect(row(page, 'Departments', 'Board')).toContainText('Not in this campaign');
  await expect(row(page, 'Departments', 'No department')).toHaveCount(1);
  await checkPhone(page);
  // The same share has the same length everywhere, whatever the campaigns are called.
  const widths = async (table: string) => {
    const all = await part(page, table).locator('tbody tr').first().locator('.track').evaluateAll((tracks) => tracks.map((t) => Math.round(t.getBoundingClientRect().width)));
    return new Set(all).size;
  };
  expect([await widths('Campaigns'), await widths('Departments')]).toEqual([1, 1]);
  const cut = page.locator('th:visible').evaluateAll((all) => all.filter((th) => th.scrollWidth > th.clientWidth).map((th) => th.textContent));
  expect(await cut).toEqual([]);
  // Whose numbers these are stays in sight.
  await row(page, 'Departments', 'Production').getByRole('link').last().scrollIntoViewIfNeeded();
  await expect(row(page, 'Departments', 'Production').getByRole('cell').first()).toBeInViewport({ ratio: 1 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
  await page.getByRole('button', { name: 'Choose campaigns: 12' }).click();
  await expect(page.getByRole('dialog').getByRole('checkbox')).toHaveCount(12);
  await page.keyboard.press('Escape');
});
