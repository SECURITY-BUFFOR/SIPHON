import { join } from 'node:path';
import { readFile } from 'node:fs/promises';
import { api, backupKey, checkPhone, enableAdmin, expect, login, newUser, pick, test, unique } from './helpers';

test('administration appears only in administrator mode', async ({ page }) => {
  await login(page);
  await expect(page).toHaveURL(/\/companies$/);
  const nav = page.getByRole('navigation').filter({ hasNot: page.getByLabel('Breadcrumb') });
  await expect(nav.getByRole('link', { name: 'Companies' })).toBeVisible();
  await expect(nav.getByRole('link', { name: 'Users' })).toHaveCount(0);
  await enableAdmin(page);
  await expect(nav.getByRole('link', { name: 'Users' })).toBeVisible();
});

test('everybody finds the documentation and who made SIPHON', async ({ page }) => {
  await login(page);
  await page.getByRole('navigation').getByRole('link', { name: 'About', exact: true }).click();
  await expect(page).toHaveURL(/\/about$/);
  await expect(page.getByRole('heading', { name: 'About SIPHON' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Documentation' })).toHaveAttribute('href', 'https://siphon.securitybuffor.com/docs/');
  await expect(page.getByRole('link', { name: 'SECURITY-BUFFOR' })).toHaveAttribute('href', 'https://securitybuffor.com/');
  await expect(page.getByRole('link', { name: 'About the creator' })).toHaveAttribute('href', 'https://securitybuffor.com/about/');
  await checkPhone(page);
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

test('what was changed last about a user is saved, wherever somebody goes', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  const [anna, ewa] = [await newUser(page), await newUser(page)];
  const now = (id: string) => api(page, 'GET', `/api/v1/users/${id}`);
  const open = async (name: string) => {
    await page.getByRole('navigation').getByRole('link', { name: 'Users' }).first().click();
    await page.getByPlaceholder('Search').fill(name);
    await page.getByRole('cell', { name, exact: true }).first().click();
    await expect(page.getByRole('heading', { level: 1, name })).toBeVisible();
    await expect(page.getByLabel('Username')).toHaveValue(name);
  };
  await page.goto('/users');
  await open(anna.username);
  await open(ewa.username);
  // Straight to the list.
  await page.getByLabel('Active').uncheck();
  await page.getByRole('navigation').getByRole('link', { name: 'Users' }).first().click();
  await expect.poll(async () => (await now(ewa.id)).is_active).toBe(false);

  // From one user straight to another one.
  await open(ewa.username);
  await page.getByLabel('Phone').fill('112');
  await page.evaluate(() => history.go(-4));
  await expect(page.getByLabel('Username')).toHaveValue(anna.username);
  await expect.poll(async () => (await now(ewa.id)).phone).toBe('112');
  expect((await now(anna.id)).phone).not.toBe('112');
});

test('a change that is taken back while it is saved is taken back on the server, too', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  const { id } = await newUser(page);
  let arrived = () => {};
  let goOn = () => {};
  const [there, go] = [new Promise<void>((done) => (arrived = done)), new Promise<void>((done) => (goOn = done))];
  await page.route(`**/users/${id}`, async (route) => {
    if (route.request().method() !== 'PATCH') return route.fallback();
    arrived();
    await go;
    await route.continue();
  });
  await page.goto(`/users/${id}`);
  await page.getByLabel('Administrator', { exact: true }).check();
  await there;
  await page.getByLabel('Administrator', { exact: true }).uncheck();
  const second = page.waitForResponse((r) => r.request().method() === 'PATCH' && r.request().postDataJSON().is_superuser === false);
  goOn();
  await second;
  await expect(page.getByText('Saved', { exact: true })).toBeVisible();
  expect((await api(page, 'GET', `/api/v1/users/${id}`)).is_superuser).toBe(false);
});

test('nothing of a new user is left for the next one', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  await page.goto('/users/new');
  const name = unique('first');
  await page.getByLabel('Username').fill(name);
  await page.getByLabel('Initial password').fill('Another-Pass-91!');
  await page.getByLabel('Administrator', { exact: true }).check();
  await page.getByRole('button', { name: 'Create' }).click();
  await expect(page.getByRole('heading', { name })).toBeVisible();
  await page.getByRole('button', { name: 'Reset password' }).click();
  const password = page.getByLabel('New password');
  await expect(password).toHaveValue('');
  await password.fill('Half a passw');
  await page.getByRole('button', { name: 'Cancel' }).click();
  await page.getByRole('button', { name: 'Reset password' }).click();
  await expect(password).toHaveValue('');
  await page.getByRole('button', { name: 'Cancel' }).click();

  await page.goBack();
  await expect(page.getByRole('heading', { name: 'New user' })).toBeVisible();
  await expect(page.getByLabel('Username')).toHaveValue('');
  await expect(page.getByLabel('Initial password')).toHaveValue('');
  await expect(page.getByLabel('Administrator', { exact: true })).not.toBeChecked();
  await expect(page.getByLabel('Active')).toBeChecked();
});

test('ways to sign in that cannot be read are not taken for none', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  const { id } = await newUser(page);
  const methods = page.locator('.v-card').filter({ hasText: 'Sign-in methods' });
  await page.goto(`/users/${id}`);
  await expect(methods.getByText('None', { exact: true })).toHaveCount(3);
  await page.route(`**/users/${id}/apitokens`, (route) => route.fulfill({ status: 409, json: { detail: 'Not now.' } }));
  await page.reload();
  await expect(methods.getByText('Single sign-on identities')).toBeVisible();
  await expect(methods.getByText('None', { exact: true })).toHaveCount(2);
  await expect(methods.getByRole('alert')).toHaveText('SIPHON could not read them, so there may be some. Load the page again.');
  await checkPhone(page);
});

test('an administrator confirms who they are before they remove their own ways to sign in', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  const { id } = await api(page, 'GET', '/api/v1/users/self');
  const refused = { status: 403, json: { detail: 'Confirm that it is you.', code: 'reauth-required' } };
  await page.route(`**/users/${id}/mfa`, (route) => route.fulfill({ json: [{ id: 'm1', name: 'My key', method_type: 'fido2', is_primary: true }] }));
  await page.route(`**/users/${id}/mfa/m1`, (route) => route.fulfill(refused));
  for (const remove of [
    () => page.getByRole('row', { name: 'My key' }).getByRole('button', { name: 'Remove' }).click(),
    async () => {
      await page.getByRole('button', { name: 'Remove second factors' }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
    },
  ]) {
    await page.goto(`/users/${id}`);
    await remove();
    await expect(page).toHaveURL(new RegExp(`/login/reauth\\?redirect=/users/${id}$`));
  }
});

test('the key of a backup is sent once, however often somebody presses Enter', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  await page.goto('/admin/backup');
  let sent = 0;
  await page.route('**/api/v1/utils/backup', async (route) => {
    if (route.request().method() !== 'POST') return route.fallback();
    sent++;
    await page.waitForTimeout(500);
    await route.fulfill({ status: 400, json: { detail: 'This is not the BACKUP_KEY of this server.' } });
  });
  const key = page.getByLabel('Backup key', { exact: true });
  await key.fill('wrong');
  await key.press('Enter');
  await key.press('Enter');
  await expect(page.getByText('This is not the BACKUP_KEY of this server.').first()).toBeVisible();
  expect(sent).toBe(1);
  // Somebody can try again.
  await Promise.all([page.waitForResponse((r) => r.request().method() === 'POST'), key.press('Enter')]);
  expect(sent).toBe(2);
});

test('the audit log shows what was chosen last, whatever is still on its way', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  await newUser(page);
  let goOn = () => {};
  const go = new Promise<void>((done) => (goOn = done));
  await page.route('**/api/v1/utils/auditlog', async (route) => {
    await go;
    await route.continue();
  });
  await page.goto('/admin/auditlog');
  const events = page.locator('tbody').getByRole('row');
  await pick(page.getByRole('combobox', { name: 'Show' }), 'User created');
  await expect(events.first()).toContainText('User created');
  const late = page.waitForResponse('**/api/v1/utils/auditlog');
  goOn();
  await (await late).finished();
  await page.waitForTimeout(300);
  await expect(events.filter({ hasNotText: 'User created' })).toHaveCount(0);
  await expect(events.first()).toBeVisible();
});

test('the page about AXIOM says where somebody is', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  await page.goto('/admin/axiom');
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' })).toContainText('AXIOM');
});
