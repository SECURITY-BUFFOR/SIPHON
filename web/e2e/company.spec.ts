import { checkPhone, choose, enableAdmin, expect, login, newCompany, newUser, test, unique } from './helpers';

/** One violet pixel. */
const LOGO = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mPIsj/yHwAEYwJ2S3bmRgAAAABJRU5ErkJggg==', 'base64');

test('an administrator sets up a company, its operator adds a service', async ({ page, newPage }) => {
  await login(page);
  await enableAdmin(page);
  const operator = await newUser(page);
  await newCompany(page); // the operator must not see this one

  const acme = unique('Acme');
  await page.goto('/companies');
  await page.getByRole('button', { name: 'New company' }).click();
  await page.getByLabel('Name', { exact: true }).fill(acme);
  await choose(page, 'Time zone', 'Europe/Warsaw');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Create' }).click();
  await expect(page).toHaveURL(/\/companies\/[0-9a-f-]+\/settings$/);
  await expect(page.getByLabel('Name', { exact: true })).toHaveValue(acme);

  await page.getByLabel('Logo file').setInputFiles({ name: 'logo.svg', mimeType: 'image/svg+xml', buffer: Buffer.from('<svg/>') });
  await expect(page.getByText('Use a PNG, JPEG or WebP image.')).toBeVisible();
  await page.getByLabel('Logo file').setInputFiles({ name: 'logo.png', mimeType: 'image/png', buffer: LOGO });
  const logo = page.getByRole('img', { name: `Logo of ${acme}` });
  await expect.poll(() => logo.evaluate((i) => (i as HTMLImageElement).naturalWidth)).toBe(1);
  await page.getByLabel('Support address').fill('it@acme.example');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Company saved')).toBeVisible();
  await checkPhone(page);

  await page.getByRole('link', { name: 'Members' }).click();
  await expect(page.getByText('Viewers see results with usernames and kept answers, never passwords.')).toBeVisible();
  await choose(page, 'Add a person', operator.username);
  const member = page.getByRole('row').filter({ hasText: operator.username });
  await member.getByLabel('Operator').check();
  await member.getByLabel('Reviewer').check();
  await expect(member.getByText('needs a second factor')).toBeVisible();
  await member.getByLabel('Reviewer').uncheck();
  await expect(member.getByText('needs a second factor')).toHaveCount(0);
  await page.reload();
  await expect(member.getByLabel('Operator')).toBeChecked();
  await expect(member.getByLabel('Reviewer')).not.toBeChecked();
  await checkPhone(page);
  const members = new URL(page.url()).pathname;

  const user = await newPage();
  await login(user, operator.username, operator.password);
  await expect(user.getByRole('row')).toHaveCount(2); // the head and Acme
  await expect(user.getByRole('button', { name: 'New company' })).toHaveCount(0);
  await checkPhone(user);
  await user.getByRole('link', { name: acme }).click();
  await expect(user.getByRole('link', { name: 'Services' })).toBeVisible();
  await expect(user.getByRole('link', { name: 'Members' })).toHaveCount(0);
  await expect(user.getByRole('link', { name: 'Settings' })).toHaveCount(0);
  await checkPhone(user);
  await user.goto(members);
  await expect(user).toHaveURL(/\/engagements$/);

  await user.getByRole('link', { name: 'Services' }).click();
  await user.getByRole('button', { name: 'New service' }).click();
  await user.getByLabel('Name', { exact: true }).fill('Acme VPN');
  await user.getByLabel('Username pattern').fill('{name}');
  await user.getByRole('button', { name: 'Create' }).click();
  await expect(user.getByText('Use only {first}, {last}, {f}, {l}, {email} and {local}.')).toBeVisible();
  await user.getByLabel('Username pattern').fill('{f}.{last}');
  await user.getByRole('button', { name: 'Create' }).click();
  const service = user.getByRole('row').filter({ hasText: 'Acme VPN' });
  await expect(service.getByText('{f}.{last}')).toBeVisible();
  await checkPhone(user);

  await service.getByRole('button', { name: 'Change Acme VPN' }).click();
  await user.getByLabel('Shortest password').fill('12');
  await user.getByRole('button', { name: 'Save' }).click();
  await expect(service.getByText('12 characters')).toBeVisible();
  await service.getByRole('button', { name: 'Delete Acme VPN' }).click();
  await user.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(service).toHaveCount(0);
});

test('a manager creates a company and puts it into the hands of others', async ({ page, newPage }) => {
  await login(page);
  await enableAdmin(page);
  const foreign = await newCompany(page);
  const colleague = await newUser(page);
  await page.goto('/users/new');
  const name = unique('manager');
  await page.getByLabel('Username').fill(name);
  await page.getByLabel('Initial password').fill('Another-Pass-91!');
  await page.getByLabel('Manager').check();
  await page.getByRole('button', { name: 'Create' }).click();
  await expect(page.getByRole('heading', { name })).toBeVisible();
  await expect(page.getByLabel('Manager')).toBeChecked();
  await page.goto('/users');
  await page.getByPlaceholder('Search').fill(name);
  await expect(page.getByRole('row').filter({ hasText: name })).toContainText('manager');

  const manager = await newPage();
  await login(manager, name, 'Another-Pass-91!');
  await expect(manager.getByText('No companies yet. Create one for each client.')).toBeVisible();
  const acme = unique('Acme');
  await manager.getByRole('button', { name: 'New company' }).click();
  await manager.getByLabel('Name', { exact: true }).fill(acme);
  await choose(manager, 'Time zone', 'Europe/Warsaw');
  await manager.getByRole('button', { name: 'Create' }).click();
  await expect(manager).toHaveURL(/\/companies\/[0-9a-f-]+\/settings$/);
  await manager.getByLabel('Support address').fill('it@acme.example');
  await manager.getByRole('button', { name: 'Save' }).click();
  await expect(manager.getByText('Company saved')).toBeVisible();
  // Evidence is only for administrators to remove.
  await expect(manager.getByRole('button', { name: 'Delete company' })).toHaveCount(0);

  await manager.getByRole('link', { name: 'Engagements' }).click();
  await expect(manager.getByRole('button', { name: 'New engagement' })).toHaveCount(0);
  await manager.getByRole('link', { name: 'Give someone this role' }).click();
  await choose(manager, 'Add a person', colleague.username);
  const member = manager.getByRole('row').filter({ hasText: colleague.username });
  await member.getByLabel('Reviewer').check();
  await expect(member.getByText('needs a second factor')).toBeVisible();
  const own = manager.getByRole('row').filter({ hasText: name });
  await expect(own.getByLabel('Manager')).toBeChecked();
  await expect(own.getByLabel('Manager')).toBeDisabled();
  await checkPhone(manager);
  // What they give themselves counts at once.
  await own.getByLabel('Operator').check();
  await manager.getByRole('link', { name: 'Engagements' }).click();
  await expect(manager.getByRole('button', { name: 'New engagement' })).toBeVisible();
  await manager.goto('/companies');
  await expect(manager.getByRole('row')).toHaveCount(2); // the head and Acme
  await expect(manager.getByRole('row').nth(1)).toContainText('manager, operator');
  await expect(manager.getByText(foreign.name)).toHaveCount(0);
});

test('a company is not there for people without a role in it', async ({ page, newPage }) => {
  await login(page);
  await enableAdmin(page);
  const company = await newCompany(page);
  const { username, password } = await newUser(page);
  const user = await newPage(404);
  await login(user, username, password);
  await expect(user.getByText('An administrator or a manager gives you access to companies.')).toBeVisible();
  await user.goto(`/companies/${company.id}/services`);
  await expect(user.getByRole('heading', { name: 'Page not found' })).toBeVisible();
});

test('an administrator deletes an empty company', async ({ page }) => {
  await login(page);
  await enableAdmin(page);
  const company = await newCompany(page);
  await page.goto(`/companies/${company.id}/settings`);
  await page.getByRole('button', { name: 'Delete company' }).click();
  await page.getByLabel(/^Type .* to confirm$/).fill(company.name);
  await page.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(page).toHaveURL(/\/companies$/);
  await expect(page.getByRole('heading', { name: 'Companies' })).toBeVisible();
  await expect(page.getByRole('link', { name: company.name })).toHaveCount(0);
});
