// Companies that want no passwords collected: only the first and the last character and the length leave the browser.
import type { Page } from '@playwright/test';
import { answer, emailTo, linkIn, PATIENT, ready, signIn, start } from './campaigns';
import { button, code, DESIGN, fields, files, frame, htmlOf, openFile, part, save, type, view, world as opened } from './editing';
import { api, checkPhone, expect, mailServer, newUser, secondFactor } from './helpers';
import { test, world } from './machine';

test.use({ ignoreHTTPSErrors: true });

const option = (page: Page) => fields(page).getByRole('checkbox', { name: 'Do not collect passwords' });
const handling = (page: Page, name: string) => page.getByRole('combobox', { name: `What happens with ${name}`, exact: true });
const SCRIPT = 'js/form.js';

test('a page leaves passwords out with a script that can be changed', async ({ page, newPage }) => {
  const made = await opened(page, newPage, DESIGN);
  const { version } = await api(page, 'GET', made.api);
  await api(page, 'PATCH', made.api, { version, html: DESIGN });
  await page.goto(made.url);
  await expect(handling(page, 'pass')).toHaveValue('Password');
  await expect(option(page)).not.toBeChecked();
  await option(page).check();
  await expect(handling(page, 'pass')).toHaveValue('Masked password');
  await expect(handling(page, 'user')).toHaveValue('Username');
  await expect(files(page).getByRole('button', { name: SCRIPT, exact: true })).toBeVisible();
  await expect(fields(page)).toContainText('S***!***11');
  await checkPhone(page);
  // One step, and Undo knows it.
  await button(page, 'Undo').click();
  await expect(option(page)).not.toBeChecked();
  await expect(code(page)).not.toContainText(SCRIPT);
  await option(page).check();
  await save(page);
  const tag = `<script src="${SCRIPT}"></script>\n`;
  expect(await htmlOf(page, made)).toBe(DESIGN.replace('</body>', `${tag}</body>`));
  expect((await api(page, 'GET', made.api)).fields.map((f: { handling: string }) => f.handling)).toEqual(['username', 'masked_password']);

  // Nothing whole gets as far as the preview.
  const walk = async (works: boolean) => {
    await view(page, 'Preview');
    await frame(page).getByLabel('User').fill('anna');
    await frame(page).getByLabel('Pass').fill('Summer2024!');
    const sent = page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/preview') && !!r.postData()?.includes('anna'));
    await frame(page).getByRole('button', { name: 'Go on' }).click();
    const said = (await sent).postData()!;
    await expect(part(page, 'What SIPHON would store')).toContainText('S***!***11');
    // Whoever changes the script finds out here whether it still works.
    await expect(part(page, 'What SIPHON would store').getByText('It left the browser whole.')).toHaveCount(works ? 0 : 1);
    await view(page, 'Code');
    return said;
  };
  const sent = await walk(true);
  expect(sent).toContain('S***!***11');
  expect(sent).not.toContain('Summer2024!');

  // The script is a file like any other. A broken one gives nothing away to SIPHON either.
  await fields(page).getByRole('button', { name: SCRIPT }).click();
  const script = code(page, SCRIPT);
  await expect(script).toContainText('formdata');
  await expect(script).not.toContainText(/siphon/i);
  await script.press('Control+a');
  await page.keyboard.insertText("document.title = 'Mine';");
  await save(page);
  expect(await walk(false)).toContain('Summer2024!');

  // Another password field of the page is left out like the first one.
  await openFile(page, 'The page');
  await type(page, 'name="pass"', '<input type="password" name="again" aria-label="Again">');
  await expect(handling(page, 'again')).toHaveValue('Masked password');
  await option(page).uncheck();
  await expect(handling(page, 'pass')).toHaveValue('Password');
  await expect(handling(page, 'again')).toHaveValue('Password');
  await expect(code(page)).not.toContainText(SCRIPT);
  // The file stays with what was changed in it, and comes back as it is.
  await option(page).check();
  await expect(code(page)).toContainText(SCRIPT);
  // It can also be from somebody else, whose page was imported.
  await expect(page.getByText('This page already had js/form.js, and uses it as it is. Look at what it does.').last()).toBeVisible();
  await save(page);
  await fields(page).getByRole('button', { name: SCRIPT }).click();
  await expect(script).toContainText("document.title = 'Mine';");
});

test('no whole password leaves the browser, and never the agent', async ({ page, newPage, machine, browser }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const operator = await newPage();
  const { url } = await ready(operator, admin, company, agent.id, mail, ['anna@acme.com', 'ewa@acme.com']);
  const { scenario } = await api(operator, 'GET', `/api/v1${url}`);
  const [, page2] = (await api(operator, 'GET', `/api/v1/scenarios/${scenario.id}`)).stages;
  await operator.goto(`/scenarios/${scenario.id}/pages/${page2.id}?view=code`);
  await option(operator).check();
  await save(operator);
  await operator.goto(url);
  await expect(operator.getByText('Passwords: not collected')).toBeVisible(PATIENT);
  const reviewer = await newUser(admin);
  await api(admin, 'PUT', `/api/v1/companies/${company.id}/members/${reviewer.id}`, { roles: ['reviewer'] });
  await secondFactor(page, reviewer);
  await start(operator, url, mail, 2);

  const visitor = await newPage();
  await answer(visitor, linkIn(emailTo(mail, 'anna@acme.com')));
  const sent = visitor.waitForRequest((r) => !!r.postData()?.includes('username='));
  await signIn(visitor, 'anna', 'Summer2024!');
  const body = new URLSearchParams((await sent).postData()!);
  expect([body.get('username'), body.getAll('password')]).toEqual(['anna', ['S***!***11']]);
  await expect(visitor.getByRole('heading', { name: 'Sign in' })).toHaveCount(0);

  // Somebody has no JavaScript: then the agent does it.
  const plain = await (await browser.newContext({ ignoreHTTPSErrors: true, javaScriptEnabled: false })).newPage();
  await answer(plain, linkIn(emailTo(mail, 'ewa@acme.com')));
  await signIn(plain, 'ewa', 'Winter 2023?');
  await expect(plain.getByRole('heading', { name: 'Sign in' })).toHaveCount(0);
  await plain.context().close();

  await page.goto(`${url}/review`);
  const entry = (name: string) => page.getByRole('group', { name, exact: true });
  await expect(entry('anna Nowak')).toContainText('S***!***11', PATIENT);
  await expect(entry('ewa Nowak')).toContainText('W***?***12', PATIENT);
  await expect(entry('ewa Nowak')).toContainText('12 characters');
  await expect(page.getByText('Whole passwords were not collected.')).toBeVisible();
  // There is nothing more to show.
  await expect(page.getByRole('button', { name: 'Show', exact: true })).toHaveCount(0);
  await checkPhone(page);
  await page.getByRole('group', { name: 'Verdict for anna Nowak' }).getByRole('button', { name: 'Real', exact: true }).click();
  await expect(page.getByText('1 of 2 to decide')).toBeVisible();
  mail.close();
});
