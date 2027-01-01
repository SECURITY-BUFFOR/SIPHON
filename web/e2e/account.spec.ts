import { adminMode, api, checkPhone, enableAdmin, expect, login, newUser, password, pick, test, totp, unique, username } from './helpers';

test('signing in and out', async ({ page }) => {
  await page.goto('/users/self');
  await expect(page).toHaveURL(/\/login\?redirect=/);
  await checkPhone(page);
  await page.getByLabel('Username').fill(username);
  await page.getByLabel('Password').fill('wrong-password');
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page.getByRole('alert')).toBeVisible();

  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page).toHaveURL(/\/users\/self$/);
  await expect(page.getByRole('heading', { name: 'Profile' })).toBeVisible();
  await checkPhone(page);

  await page.getByRole('button', { name: /^Account menu/ }).click();
  await page.getByText('Log out').click();
  await expect(page).toHaveURL(/\/login\?local=1$/);
  await page.goto('/users/self');
  await expect(page).toHaveURL(/\/login\?/);
});

test('to confirm who you are, you only type your password', async ({ page }) => {
  await login(page);
  await adminMode(page, 'on').click();
  await expect(page.getByLabel('Username')).toHaveValue(username);
  await expect(page.getByLabel('Password')).toBeFocused();
  await page.keyboard.type(password);
  await page.keyboard.press('Enter');
  await expect(page.getByTitle('Administrator mode is on')).toBeVisible();
});

test('administrator mode is one click away for administrators only', async ({ page, newPage }) => {
  await login(page);
  await checkPhone(page);
  await enableAdmin(page);
  await checkPhone(page);
  const { username, password } = await newUser(page);
  // Nothing is left on a page that only administrators see.
  await page.goto('/admin/auditlog');
  await expect(page.getByText(/^Log unbroken/)).toBeVisible();
  await adminMode(page, 'off').click();
  await expect(page).toHaveURL(/\/companies$/);
  await expect(page.getByTitle('Administrator mode is on')).toHaveCount(0);
  // Not long after the password was typed it is not asked for again, and people stay where they are.
  await page.goto('/users/self');
  await adminMode(page, 'on').click();
  await expect(adminMode(page, 'off')).toBeVisible();
  await expect(page).toHaveURL(/\/users\/self$/);

  const user = await newPage();
  await login(user, username, password);
  await expect(user.getByRole('banner').getByRole('button', { name: /^Account menu/ })).toBeVisible();
  await expect(user.getByRole('button', { name: /administrator mode/ })).toHaveCount(0);
});

test('a second factor is asked for once it is set up', async ({ page, newPage }) => {
  const admin = await newPage();
  await login(admin);
  await enableAdmin(admin);
  const user = await newUser(admin);

  await login(page, user.username, user.password);
  await page.goto('/users/self/security');
  await expect(page.getByText('No second factor yet')).toBeVisible();
  // They are for the day when somebody does not have the app with them.
  const codes = page.getByRole('button', { name: 'Backup codes' });
  await expect(codes).toBeDisabled();
  await checkPhone(page);
  // Adding one needs a confirmed identity.
  await page.getByRole('button', { name: 'Add authenticator app' }).click();
  await expect(page).toHaveURL(/\/login\/reauth/);
  await page.getByLabel('Password').fill(user.password);
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page).toHaveURL(/\/security$/);
  await page.getByRole('button', { name: 'Add authenticator app' }).click();
  const secret = (await page.getByTestId('totp-secret').textContent())!.trim();
  await page.getByLabel('Code from the app').fill(totp(secret));
  await page.getByRole('button', { name: 'Activate' }).click();
  await expect(page.getByRole('cell', { name: 'Authenticator app' })).toBeVisible();
  await codes.click();
  await page.getByRole('button', { name: 'Saved, activate' }).click();
  await expect(page.getByRole('cell', { name: 'Backup codes' })).toBeVisible();
  await expect(codes).toBeDisabled();

  const again = await newPage();
  await again.goto('/login');
  await again.getByLabel('Username').fill(user.username);
  await again.getByLabel('Password').fill(user.password);
  await again.getByRole('button', { name: 'Continue' }).click();
  await again.getByLabel('Code').fill('000000');
  await again.getByRole('button', { name: 'Verify' }).click();
  await expect(again.getByRole('alert')).toBeVisible();
  // Backup codes have letters, which the keyboard of a phone for numbers does not.
  await pick(again.getByRole('combobox', { name: 'Method' }), 'Backup codes');
  await expect(again.getByLabel('Code')).toHaveAttribute('inputmode', 'text');
  await pick(again.getByRole('combobox', { name: 'Method' }), 'Authenticator app');
  await expect(again.getByLabel('Code')).toHaveAttribute('inputmode', 'numeric');
  // A code works once, so this is the next one.
  await again.getByLabel('Code').fill(totp(secret, 1));
  await again.getByRole('button', { name: 'Verify' }).click();
  await expect(again).not.toHaveURL(/\/login/);
});

test('changing the email address asks to confirm the identity and keeps what was typed', async ({ page, newPage }) => {
  const admin = await newPage();
  await login(admin);
  await enableAdmin(admin);
  const user = await newUser(admin);
  await login(page, user.username, user.password);
  await page.goto('/users/self');

  // Personal data saves by itself, without a confirmation.
  const phone = `+48 ${Date.now()}`;
  await page.getByLabel('Phone').fill(phone);
  await expect(page.getByText('Saved')).toBeVisible();

  const email = `e2e-${Date.now()}@example.test`;
  await page.getByLabel('Email').fill(email);
  await page.waitForTimeout(1500); // Longer than the autosave delay: nothing happens before Save.
  await expect(page).toHaveURL(/\/users\/self$/);
  await page.getByRole('button', { name: 'Save sign-in details' }).click();

  await expect(page).toHaveURL(/\/login\/reauth/);
  await page.getByLabel('Password').fill(user.password);
  await page.getByRole('button', { name: 'Continue' }).click();

  await expect(page).toHaveURL(/\/users\/self$/);
  await expect(page.getByLabel('Email')).toHaveValue(email);
  await page.getByRole('button', { name: 'Save sign-in details' }).click();
  await expect(page.getByText('Sign-in details saved')).toBeVisible();

  await page.reload();
  await expect(page.getByLabel('Email')).toHaveValue(email);
  await expect(page.getByLabel('Phone')).toHaveValue(phone);
});

for (const reducedMotion of ['no-preference', 'reduce'] as const)
  test(`menus open beside their buttons, motion: ${reducedMotion}`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion });
    await login(page);
    const button = page.getByRole('button', { name: /^Account menu/ });
    await button.click();
    const item = page.getByText('Security and sign-in');
    await item.click({ trial: true });
    const [from, to] = [await button.boundingBox(), await item.boundingBox()];
    expect(Math.abs(to!.x + to!.width - from!.x - from!.width)).toBeLessThan(60);
    expect(to!.y).toBeGreaterThan(from!.y);
  });

test('a new token is shown once, and it says when it was not copied', async ({ page }) => {
  await login(page);
  // Making one needs a second sign-in.
  await api(page, 'POST', '/api/v1/auth/login', { username, password });
  await page.goto('/users/self/security');
  const open = page.getByRole('button', { name: 'New token' });
  const dialog = page.getByRole('dialog');
  await open.click();
  await dialog.getByLabel('Name').fill(unique('script'));
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(dialog).toContainText('It is shown only once.');
  const refuses = (on: boolean) =>
    page.evaluate((on) => Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async () => (on ? Promise.reject(new Error('no')) : undefined) } }), on);
  await refuses(true);
  await dialog.locator('.mdi-content-copy').click();
  await expect(page.getByText('The browser does not allow copying here. Select the token and copy it.')).toBeVisible();
  await expect(page.getByText('Copied', { exact: true })).toHaveCount(0);
  await refuses(false);
  await dialog.locator('.mdi-content-copy').click();
  await expect(page.getByText('Copied', { exact: true })).toBeVisible();

  // However somebody closes it.
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await open.click();
  await expect(dialog.getByLabel('Name')).toHaveValue('');
  await expect(dialog.getByRole('button', { name: 'Create' })).toBeDisabled();
});

test('whoever is signed out meanwhile is told so, and goes on where they were', async ({ page, context }) => {
  await login(page);
  await page.goto('/users/self');
  const ended = page.getByRole('dialog', { name: 'You are signed out' });
  await expect(page.getByLabel('Phone')).toBeVisible();
  await context.clearCookies();
  await page.getByLabel('Phone').fill('112');
  await expect(ended).toBeVisible();
  await expect(page.getByText('Authentication credentials were not provided.')).toHaveCount(0);
  await checkPhone(page);

  // In another tab, and nothing that was typed here is lost.
  const [other] = await Promise.all([context.waitForEvent('page'), ended.getByRole('link', { name: 'Sign in in a new tab' }).click()]);
  // It stays until somebody is there again.
  const back = () => page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
  await back();
  await page.waitForTimeout(300);
  await expect(ended).toBeVisible();
  await other.getByLabel('Username').fill(username);
  await other.getByLabel('Password').fill(password);
  await other.getByRole('button', { name: 'Continue' }).click();
  await expect(other).toHaveURL(/\/companies$/);
  await other.close();
  await back();
  await expect(ended).toHaveCount(0);
  await expect(page.getByLabel('Phone')).toHaveValue('112');
  await page.getByLabel('Phone').fill('113');
  await expect(page.getByText('Saved', { exact: true })).toBeVisible();
  expect((await api(page, 'GET', '/api/v1/users/self')).phone).toBe('113');

  // Or here.
  await context.clearCookies();
  await page.getByRole('navigation').getByRole('link', { name: 'Companies' }).first().click();
  await ended.getByRole('link', { name: 'Sign in here' }).click();
  await expect(page).toHaveURL(/\/login\?redirect=(%2F|\/)companies$/);
  await page.getByLabel('Username').fill(username);
  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page).toHaveURL(/\/companies$/);
  await expect(ended).toHaveCount(0);
});

test('administrator mode leads back to the page, however early somebody clicks', async ({ page }) => {
  await login(page);
  // The page itself takes longer than the bar above it.
  let goOn = () => {};
  const go = new Promise<void>((done) => (goOn = done));
  await page.route('**/assets/Self-*.js', async (route) => {
    await go;
    await route.continue();
  });
  await page.goto('/users/self', { waitUntil: 'commit' });
  const early = await adminMode(page, 'on').click({ timeout: 2000 }).then(() => true, () => false);
  goOn();
  if (!early) await adminMode(page, 'on').click();
  await expect(page).toHaveURL(/\/login\/reauth\?redirect=\/users\/self&then=admin$/);
});
