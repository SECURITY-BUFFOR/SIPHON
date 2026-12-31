import { adminMode, checkPhone, enableAdmin, expect, login, newUser, password, test, totp, username } from './helpers';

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
  await expect(page).toHaveURL(/\/login$/);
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
