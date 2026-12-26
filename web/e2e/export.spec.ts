import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { answer, emailTo, linkIn, PATIENT, ready, signIn, start } from './campaigns';
import { api, checkPhone, expect, login, mailServer, newUser, pick, secondFactor, totp } from './helpers';
import { test, world } from './machine';

// This browser does not know who signed the certificates here.
test.use({ ignoreHTTPSErrors: true });

const dialog = (page: Page) => page.getByRole('dialog');
const table = (page: Page) => dialog(page).getByRole('combobox', { name: 'Table' });
const open = (page: Page) => page.getByRole('button', { name: 'Save results' }).click();

/** Saves what is chosen in the dialog. */
async function saved(page: Page) {
  const [file] = await Promise.all([page.waitForEvent('download'), dialog(page).getByRole('button', { name: 'Save' }).click()]);
  await expect(dialog(page)).toHaveCount(0);
  return { name: file.suggestedFilename(), data: await readFile(await file.path()) };
}

/** What the audit log says about files, the newest first. */
async function log(admin: Page, event: string) {
  const { results } = await api(admin, 'GET', `/api/v1/utils/auditlog?type=${event}`);
  return results.length;
}

test('everybody saves results, and only reviewers with whole passwords', async ({ page, newPage, machine }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const operator = await newPage();
  const { url } = await ready(operator, admin, company, agent.id, mail, ['anna@acme.com']);
  const [viewer, reviewer] = [await newUser(admin), await newUser(admin)];
  await api(admin, 'PUT', `/api/v1/companies/${company.id}/members/${viewer.id}`, { roles: ['viewer'] });
  await api(admin, 'PUT', `/api/v1/companies/${company.id}/members/${reviewer.id}`, { roles: ['reviewer'] });
  await login(page, viewer.username, viewer.password);
  await page.goto(url);
  await expect(page.getByRole('heading', { name: 'Remote work' })).toBeVisible();
  // There is nothing to save before it starts.
  await expect(page.getByRole('button', { name: 'Save results' })).toHaveCount(0);
  await start(operator, url, mail, 1);
  const visitor = await newPage();
  await answer(visitor, linkIn(emailTo(mail, 'anna@acme.com')));
  await signIn(visitor, 'anna', 'example-text-1');
  await expect(operator.getByRole('listitem').filter({ hasText: 'Gave a password' })).toContainText('100%', PATIENT);

  // Somebody who only looks.
  await page.reload();
  await open(page);
  await expect(dialog(page)).toContainText('Nothing protects it once it is saved');
  await expect(dialog(page).getByText('With whole passwords')).toHaveCount(0);
  await checkPhone(page);
  const excel = await saved(page);
  expect(excel.name).toMatch(/^Remote work \d{4}-\d\d-\d\d\.xlsx$/);
  expect(excel.data.subarray(0, 2).toString()).toBe('PK');
  await open(page);
  await dialog(page).getByLabel('CSV').check();
  await pick(table(page), 'Passwords');
  await checkPhone(page);
  const csv = await saved(page);
  expect(csv.name).toMatch(/^Remote work passwords \d{4}-\d\d-\d\d\.csv$/);
  expect(csv.data.toString()).toContain(',anna,');
  expect(csv.data.toString()).toContain(',e••••••••••••1,14,');

  // Each form is a row with its answers side by side.
  await open(page);
  await dialog(page).getByLabel('CSV').check();
  await pick(table(page), 'Forms');
  const forms = (await saved(page)).data.toString();
  expect(forms).toContain('How many days a week do you work from home?');
  expect(forms).toContain('3 or 4 days');
  expect(forms).toContain('e••••••••••••1 (14 characters)');
  expect(forms).toContain('Mozilla/5.0');
  expect(csv.data.toString()).not.toContain('example-text-1');

  // Without names there are only numbers.
  await open(page);
  await dialog(page).getByLabel('CSV').check();
  await table(page).press('ArrowDown');
  await expect(page.getByRole('option')).toHaveCount(11);
  await page.getByRole('option', { name: 'People' }).click();
  await dialog(page).getByLabel('Without names').check();
  await expect(dialog(page)).not.toContainText('Nothing protects it');
  await expect(table(page)).toHaveValue('Summary');
  await table(page).press('ArrowDown');
  await expect(page.getByRole('option')).toHaveText(['Summary', 'Departments', 'Services', 'Pages', 'Choices', 'Automatic visits']);
  await page.getByRole('option', { name: 'Departments' }).click();
  const numbers = await saved(page);
  expect(numbers.name).toMatch(/^Remote work departments .* without names\.csv$/);
  expect(numbers.data.toString()).toContain('Share that gave a password');

  // A reviewer signs in once more, and what they chose is still there.
  const own = await newPage();
  const secret = await secondFactor(own, reviewer);
  await own.goto(url);
  await open(own);
  const whole = dialog(own).getByLabel('With whole passwords');
  await expect(whole).not.toBeChecked();
  await dialog(own).getByLabel('Without names').check();
  await expect(whole).toBeDisabled();
  await dialog(own).getByLabel('Without names').uncheck();
  await dialog(own).getByLabel('CSV').check();
  await expect(whole).toHaveCount(0);
  await dialog(own).getByLabel('Excel').check();
  await whole.check();
  await expect(dialog(own)).toContainText('Whoever opens the file reads every password');
  await checkPhone(own);
  await dialog(own).getByRole('button', { name: 'Save' }).click();
  await expect(own).toHaveURL(/\/login\/reauth/);
  await own.getByLabel('Password').fill(reviewer.password);
  await own.getByRole('button', { name: 'Continue' }).click();
  await own.getByLabel('Code').fill(totp(secret, 1));
  await own.getByRole('button', { name: 'Verify' }).click();
  await expect(own).toHaveURL(new RegExp(`${url}$`));
  await expect(whole).toBeChecked();
  const all = await saved(own);
  expect(all.name).toMatch(/^Remote work .* with passwords\.xlsx$/);
  // It is chosen each time.
  await open(own);
  await expect(whole).not.toBeChecked();
  expect([await log(admin, 'campaign.exported'), await log(admin, 'campaign.passwords_exported')]).toEqual([4, 1]);
  await admin.goto('/admin/auditlog?type=campaign.passwords_exported');
  await expect(admin.getByText('Results with whole passwords saved as a file').first()).toBeVisible();

  // The file of all campaigns has the same choice.
  await own.goto(`/companies/${company.id}/results`);
  await open(own);
  await expect(whole).not.toBeChecked();
  await whole.check();
  await expect(dialog(own)).toContainText('Whoever opens the file reads every password');
  await checkPhone(own);
  expect((await saved(own)).name).toMatch(/ results .* with passwords\.xlsx$/);
  expect(await log(admin, 'company.passwords_exported')).toBe(1);
});
