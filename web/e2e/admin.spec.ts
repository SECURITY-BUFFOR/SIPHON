import { join } from 'node:path';
import { readFile } from 'node:fs/promises';
import { backupKey, checkPhone, enableAdmin, expect, login, test, unique } from './helpers';

test('administration appears only in administrator mode', async ({ page }) => {
  await login(page);
  await expect(page).toHaveURL(/\/companies$/);
  const nav = page.getByRole('navigation').filter({ hasNot: page.getByLabel('Breadcrumb') });
  await expect(nav.getByRole('link', { name: 'Companies' })).toBeVisible();
  await expect(nav.getByRole('link', { name: 'Users' })).toHaveCount(0);
  await enableAdmin(page);
  await expect(nav.getByRole('link', { name: 'Users' })).toBeVisible();
});

test('an administrator creates a user who can sign in', async ({ page, newPage }) => {
  await login(page);
  await enableAdmin(page);
  await page.goto('/users');
  await checkPhone(page);
  await page.getByRole('link', { name: 'New user' }).click();
  await checkPhone(page);
  const name = unique('operator');
  await page.getByLabel('Username').fill(name);
  await page.getByLabel('Initial password').fill('Another-Pass-91!');
  await page.getByLabel('Library editor').check();
  await page.getByRole('button', { name: 'Create' }).click();
  await expect(page.getByRole('heading', { name })).toBeVisible();
  await expect(page.getByLabel('Library editor')).toBeChecked();
  await checkPhone(page);
  // Only what was changed is sent: an old page must not bring removed rights back.
  const saving = page.waitForRequest((r) => r.method() === 'PATCH');
  await page.getByLabel('Phone').fill('112');
  expect((await saving).postDataJSON()).toEqual({ phone: '112' });

  const user = await newPage();
  await login(user, name, 'Another-Pass-91!');
  await expect(user).toHaveURL(/\/companies$/);

  await page.goto('/admin/auditlog?type=user.created');
  await expect(page.getByRole('row').filter({ hasText: name }).getByText('User created')).toBeVisible();
  await expect(page.getByText(/^Log unbroken/)).toBeVisible();
  await checkPhone(page);
});

test('a backup can be downloaded', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  await page.goto('/admin/backup');
  await checkPhone(page);
  const create = page.getByRole('button', { name: 'Create and download' });
  await page.getByLabel('Backup key', { exact: true }).fill('wrong');
  await create.click();
  await expect(page.getByText('This is not the BACKUP_KEY of this server.')).toBeVisible();
  await page.getByLabel('Backup key', { exact: true }).fill(backupKey);
  const [download] = await Promise.all([page.waitForEvent('download'), create.click()]);
  expect(download.suggestedFilename()).toMatch(/^siphon-.*\.siphonbak$/);
  const content = await readFile(await download.path());
  expect(content.subarray(0, 8).toString()).toBe('SIPHBK01');
});

test('the backup page says when files are missing', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  await page.route('**/api/v1/utils/backup', async (route) => {
    const answer = await route.fetch();
    await route.fulfill({ response: answer, json: { ...(await answer.json()), missing_files: 2 } });
  });
  await page.goto('/admin/backup');
  await expect(page.getByRole('alert').filter({ hasText: '2 stored files are missing' })).toBeVisible();
  await checkPhone(page);
});

test('an administrator uploads newer country data and goes back', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  await page.getByRole('navigation').getByRole('link', { name: 'Country data' }).click();
  await expect(page.getByText('DBIP-Country-Lite')).toBeVisible();
  await expect(page.getByText('Comes with SIPHON')).toBeVisible();
  await expect(page.getByRole('link', { name: 'IP Geolocation by DB-IP' })).toBeVisible();
  await checkPhone(page);
  const file = page.getByLabel('File with country data');
  await file.setInputFiles({ name: 'list.csv', mimeType: 'text/csv', buffer: Buffer.from('PL,192.0.2.0/24') });
  await expect(page.getByText(/^This is not country data\./)).toBeVisible();
  await expect(page.getByText('Comes with SIPHON')).toBeVisible();
  // The same data as before: other tests use it meanwhile.
  await file.setInputFiles(join(__dirname, '../../crates/siphon-core/src/countries/dbip-country-lite.mmdb.gz'));
  await expect(page.getByText(/^Uploaded on /)).toBeVisible();
  await expect(page.getByText(/^This is not country data\./)).toHaveCount(0);
  await checkPhone(page);
  await page.getByRole('button', { name: 'Use the built-in data' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Use the built-in data' }).click();
  await expect(page.getByText('Comes with SIPHON')).toBeVisible();
});

test('after an update of SIPHON a page loads itself again, once', async ({ newPage }) => {
  const page = await newPage(404);
  await login(page);
  await enableAdmin(page);
  const nav = page.getByRole('navigation');
  let loads = 0;
  page.on('load', () => loads++);
  // The files of the version that this page belongs to are not there any more.
  let gone = () => loads === 0;
  await page.route(/\/static\/assets\/(Backup|Tasks)-.*\.js$/, (route) => (gone() ? route.fulfill({ status: 404, body: '' }) : route.continue()));
  await nav.getByRole('link', { name: 'Backup' }).click();
  await expect(page.getByRole('heading', { name: 'Backup', exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/admin\/backup$/);
  expect(loads).toBe(1);

  gone = () => true;
  await nav.getByRole('link', { name: 'Tasks' }).click();
  await expect(page.getByText('This page could not be loaded. Try again in a minute.')).toBeVisible();
  expect(loads).toBe(2);
});

test('settings, tasks and unknown addresses', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  await page.goto('/settings');
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
  await expect(page.getByText('LOCAL_USER_AUTH_ENABLED')).toBeVisible();
  await checkPhone(page);
  await page.goto('/admin/tasks');
  await expect(page.getByText('Nightly backup', { exact: true })).toBeVisible();
  await checkPhone(page);
  await page.goto('/no/such/page');
  await expect(page.getByRole('heading', { name: 'Page not found' })).toBeVisible();
  await checkPhone(page);
});
