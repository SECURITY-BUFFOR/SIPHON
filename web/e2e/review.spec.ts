import type { Page } from '@playwright/test';
import { answer, button, emailTo, linkIn, PATIENT, ready, signIn, start } from './campaigns';
import { adminMode, api, checkPhone, enableAdmin, expect, login, mailServer, newUser, password, secondFactor, totp, username } from './helpers';
import { test, world } from './machine';

// This browser does not know who signed the certificates here.
test.use({ ignoreHTTPSErrors: true });

/** One person and what they typed. */
const entry = (page: Page, name: string) => page.getByRole('group', { name, exact: true });
const verdict = (page: Page, name: string, what: string) => page.getByRole('group', { name: `Verdict for ${name}` }).getByRole('button', { name: what, exact: true });

test('a reviewer finds out which passwords are real', async ({ page, newPage, machine }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const operator = await newPage();
  const { url } = await ready(operator, admin, company, agent.id, mail, ['anna@acme.com', 'ewa@acme.com', 'jan@acme.com']);
  // With this SIPHON can tell whose username it is.
  const [service] = await api(operator, 'GET', `/api/v1/companies/${company.id}/services`);
  await api(operator, 'PATCH', `/api/v1/companies/${company.id}/services/${service.id}`, { username_pattern: '{first}' });
  const reviewer = await newUser(admin);
  await api(admin, 'PUT', `/api/v1/companies/${company.id}/members/${reviewer.id}`, { roles: ['reviewer'] });

  // Without a second factor the review stays closed for them.
  await login(page, reviewer.username, reviewer.password);
  await page.goto(`${url}/review`);
  await expect(page.getByText('Reviewers need a second factor.')).toBeVisible();
  await expect(page.getByRole('link', { name: 'Add one' })).toHaveAttribute('href', '/users/self/security');
  await checkPhone(page);
  await page.context().clearCookies();
  const secret = await secondFactor(page, reviewer);

  await start(operator, url, mail, 3);
  await page.goto(url);
  await page.getByRole('navigation', { name: 'Campaign' }).getByRole('link', { name: 'Review' }).click();
  await expect(page.getByText('Nobody gave a password yet.')).toBeVisible();
  await checkPhone(page);

  const visitor = await newPage();
  await answer(visitor, linkIn(emailTo(mail, 'anna@acme.com')));
  await signIn(visitor, 'anna', 'example-text-1');
  const other = await newPage();
  await answer(other, linkIn(emailTo(mail, 'ewa@acme.com')));
  await signIn(other, 'somebody', 'nothing');

  // They appear without a click.
  await expect(page.getByText('2 of 2 to decide')).toBeVisible(PATIENT);
  const anna = entry(page, 'anna Nowak');
  await expect(anna).toContainText('fits this person');
  await expect(anna).toContainText('14 characters');
  await expect(entry(page, 'ewa Nowak')).toContainText('does not fit this person');
  await expect(page.getByText('example-text-1')).toHaveCount(0);
  await checkPhone(page);

  // It needs a sign-in with the second factor, which leads back here.
  await anna.getByRole('button', { name: 'Show' }).click();
  await expect(page).toHaveURL(/\/login\/reauth/);
  await page.getByLabel('Password').fill(reviewer.password);
  await page.getByRole('button', { name: 'Continue' }).click();
  await page.getByLabel('Code').fill(totp(secret, 1));
  await page.getByRole('button', { name: 'Verify' }).click();
  await expect(page).toHaveURL(new RegExp(`${url}/review$`));
  await expect(page.getByText('You signed in with your second factor less than a minute ago.')).toBeVisible();
  await page.clock.install();
  await anna.getByRole('button', { name: 'Show' }).click();
  await expect(anna).toContainText('example-text-1');
  await expect(anna).toContainText(/hidden in \d+ s/);
  await checkPhone(page);
  // Only one at a time, for half a minute.
  await entry(page, 'ewa Nowak').getByRole('button', { name: 'Show' }).click();
  await expect(entry(page, 'ewa Nowak')).toContainText('nothing');
  await expect(page.getByText('example-text-1')).toHaveCount(0);
  await page.clock.fastForward(31_000);
  await expect(entry(page, 'ewa Nowak').getByRole('button', { name: 'Show' })).toBeVisible();
  await expect(page.getByText('nothing', { exact: true })).toHaveCount(0);
  // It is gone as soon as somebody looks at something else.
  await anna.getByRole('button', { name: 'Show' }).click();
  await expect(anna).toContainText('example-text-1');
  await page.evaluate(() => {
    Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
    Object.defineProperty(document, 'visibilityState', { value: 'visible', configurable: true });
  });
  await expect(page.getByText('example-text-1')).toHaveCount(0);

  await verdict(page, 'anna Nowak', 'Real').click();
  await expect(page.getByText('1 of 2 to decide')).toBeVisible();
  await expect(verdict(page, 'anna Nowak', 'Real')).toHaveAttribute('aria-pressed', 'true');
  await verdict(page, 'ewa Nowak', 'Not real').click();
  await expect(page.getByText('Everything is decided')).toBeVisible();
  await entry(page, 'ewa Nowak').getByRole('button', { name: 'Add a note' }).click();
  await page.getByRole('dialog').getByLabel('Note').fill('Never worked there');
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Save' }).click();
  await expect(entry(page, 'ewa Nowak')).toContainText('Never worked there');
  // Taking a verdict back takes the note away, so it asks first.
  await verdict(page, 'ewa Nowak', 'Not real').click();
  await expect(page.getByRole('dialog')).toContainText('The note is deleted with it.');
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
  await expect(verdict(page, 'ewa Nowak', 'Not real')).toHaveAttribute('aria-pressed', 'true');
  await expect(entry(page, 'ewa Nowak')).toContainText('Never worked there');
  await verdict(page, 'anna Nowak', 'Real').click();
  await expect(page.getByText('1 of 2 to decide')).toBeVisible();
  await verdict(page, 'anna Nowak', 'Real').click();
  await expect(page.getByText('Everything is decided')).toBeVisible();

  await button(page, 'Close review').click();
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Close review' }).click();
  await expect(page.getByRole('region', { name: 'This review is closed' })).toContainText(reviewer.username);
  await expect(verdict(page, 'anna Nowak', 'Real')).toBeDisabled();
  await anna.getByRole('button', { name: 'Show' }).click();
  await expect(anna).toContainText('example-text-1');
  await checkPhone(page);

  // Somebody types one more: it opens by itself.
  const late = await newPage();
  await answer(late, linkIn(emailTo(mail, 'jan@acme.com')));
  await signIn(late, 'jan', 'another-one');
  const notice = page.getByRole('region', { name: 'This review is open again' });
  await expect(notice).toBeVisible(PATIENT);
  await expect(entry(page, 'jan Nowak')).toContainText('New');
  await expect(entry(page, 'anna Nowak')).not.toContainText('New');
  await checkPhone(page);
  await button(page, 'Close review').click();
  await expect(page.getByRole('dialog')).toContainText('1 is not decided.');
  await page.getByRole('dialog').getByRole('button', { name: 'Close review' }).click();
  await button(page, 'Open again').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Open again' }).click();
  await expect(page.getByRole('dialog')).toContainText('Say why it is opened again.');
  await page.getByRole('dialog').getByLabel('Reason').fill('The client called');
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Open again' }).click();
  await expect(notice).toContainText('The client called');

  // A very long one is several megabytes: it is asked for less often.
  const real = await api(page, 'GET', `/api/v1${url}/review`);
  let asked = 0;
  await page.route(`**/api/v1${url}/review`, (route) => {
    asked++;
    const entries = Array.from({ length: 1001 }, (_, n) => ({ ...real.entries[0], participation: String(n) }));
    return route.fulfill({ json: { ...real, total: 1001, to_decide: 1001, entries } });
  });
  await page.reload();
  await expect(page.getByText('1,001 of 1,001 to decide')).toBeVisible();
  await page.clock.fastForward(8000);
  await page.waitForTimeout(500);
  expect(asked).toBe(1);
  await page.clock.fastForward(30_000);
  await expect.poll(() => asked).toBe(2);

  // Every showing is in the audit log.
  await admin.goto('/admin/auditlog?type=review.password_shown');
  await expect(admin.getByText('Password shown').first()).toBeVisible();
  // Operators have no review.
  await operator.goto(url);
  await expect(operator.getByRole('heading', { name: 'Remote work' })).toBeVisible();
  await expect(operator.getByRole('link', { name: 'Review' })).toHaveCount(0);
  mail.close();
});

test('single sign-on asks for the second factor and leads back', async ({ page, newPage }) => {
  const admin = await newPage();
  await login(admin);
  await enableAdmin(admin);
  const account = await newUser(admin);
  await secondFactor(page, account);
  const asked = { status: 'mfa-required', mfa: [{ id: 'm1', name: 'Authenticator app', method_type: 'totp', primary: true }] };
  await page.route('**/api/v1/auth/login/oidc/idp/complete*', (route) => route.fulfill({ json: asked }));
  await page.route('**/api/v1/auth/login/code', (route) => route.fulfill({ json: { status: 'success' } }));
  await page.goto('/users/self/security');
  await page.evaluate(() => sessionStorage.setItem('after-sso', '/users/self/security?from=sso'));
  await page.goto('/login/oidc/idp/callback?code=1&state=2');
  await expect(page.getByText('Enter your second factor.')).toBeVisible();
  await page.getByLabel('Code').fill('123456');
  await page.getByRole('button', { name: 'Verify' }).click();
  await expect(page).toHaveURL(/\/users\/self\/security\?from=sso$/);
});

test('administrator mode is on after single sign-on confirmed who somebody is', async ({ page }) => {
  await login(page);
  await page.route('**/api/public/utils/settings', async (route) => {
    const answer = await route.fetch();
    const settings = await answer.json();
    await route.fulfill({ response: answer, json: { ...settings, auth_providers: [...settings.auth_providers, { id: 'idp', type: 'oidc', name: 'Company login' }] } });
  });
  // What the provider and SIPHON do: the session knows afterwards that somebody was there just now.
  let asked: object | null = null;
  await page.route('**/api/v1/auth/login/oidc/idp/begin*', (route) => route.fulfill({ contentType: 'text/html', body: '<script>location.replace("/login/oidc/idp/callback?code=1&state=2")</script>' }));
  await page.route('**/api/v1/auth/login/oidc/idp/complete*', async (route) => route.fulfill({ json: asked ?? (await api(page, 'POST', '/api/v1/auth/login', { username, password })) }));
  await page.route('**/api/v1/auth/login/code', async (route) => route.fulfill({ json: await api(page, 'POST', '/api/v1/auth/login', { username, password }) }));
  const on = page.getByTitle('Administrator mode is on');
  await page.goto('/users/self');
  await adminMode(page, 'on').click();
  await page.getByRole('button', { name: 'Sign in with Company login' }).click();
  await expect(page).toHaveURL(/\/users\/self$/);
  await expect(on).toBeVisible();

  // Also when a second factor is asked for in between, and only for whoever wanted it.
  await adminMode(page, 'off').click();
  await page.goto('/login/reauth?redirect=/users/self');
  await page.getByRole('button', { name: 'Sign in with Company login' }).click();
  await expect(page).toHaveURL(/\/users\/self$/);
  await expect(page.getByTitle('Administrator mode is off')).toBeVisible();
  asked = { status: 'mfa-required', mfa: [{ id: 'm1', name: 'Authenticator app', method_type: 'totp', primary: true }] };
  await page.goto('/login/reauth?redirect=/users/self&then=admin');
  await page.getByRole('button', { name: 'Sign in with Company login' }).click();
  await page.getByLabel('Code').fill('123456');
  await page.getByRole('button', { name: 'Verify' }).click();
  await expect(page).toHaveURL(/\/users\/self$/);
  await expect(on).toBeVisible();
});

test('the usual provider is taken without asking, but not after signing out', async ({ page }) => {
  await login(page);
  await page.route('**/api/public/utils/settings', async (route) => {
    const answer = await route.fetch();
    const settings = await answer.json();
    const idp = { id: 'idp', type: 'oidc', name: 'Company login' };
    const usual = { default_auth_provider: 'idp', default_reauth_provider: 'idp' };
    await route.fulfill({ response: answer, json: { ...settings, ...usual, auth_providers: [...settings.auth_providers, idp] } });
  });
  const wanted: string[] = [];
  await page.route('**/api/v1/auth/login/oidc/idp/begin*', (route) => {
    wanted.push(new URL(route.request().url()).search);
    return route.fulfill({ contentType: 'text/html', body: '<title>Company</title>' });
  });
  await page.goto('/login/reauth?redirect=/users/self/security');
  await expect(page).toHaveTitle('Company');
  await page.goto('/companies');
  await page.getByRole('button', { name: /^Account menu/ }).click();
  await page.getByText('Log out').click();
  await expect(page.getByLabel('Username')).toBeVisible();
  expect(wanted).toEqual(['?reauth=1']);
  await page.goto('/companies');
  await expect(page).toHaveTitle('Company');
  expect(wanted).toEqual(['?reauth=1', '']);

  // Whoever was refused there is not sent back at once.
  const refused = { status: 403, json: { detail: 'Nobody knows you here.' } };
  await page.route('**/api/v1/auth/login/oidc/idp/complete*', (route) => route.fulfill(refused));
  await page.goto('/login/oidc/idp/callback?code=1&state=2');
  await page.getByRole('link', { name: 'Back to sign in' }).click();
  await expect(page.getByLabel('Username')).toBeVisible();
});

test('a server that does not answer is not taken for being signed out', async ({ newPage }) => {
  const page = await newPage(500);
  await login(page);
  const own = '**/api/v1/users/self';
  await page.route(own, (route) => route.fulfill({ status: 500, json: { detail: 'Something went wrong.' } }));
  await page.goto('/companies?search=mine');
  await expect(page.getByText('The server does not answer')).toBeVisible();
  await page.unrouteAll();
  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(page).toHaveURL(/\/companies\?search=mine$/);
  await expect(page.getByRole('button', { name: /^Account menu/ })).toBeVisible();
});
