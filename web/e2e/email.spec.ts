import type { Page } from '@playwright/test';
import { api, checkPhone, expect, largeWindow, login, mailServer, newAccounts, newScenario, pick, png, quietAgent, running, test } from './helpers';

const part = (page: Page, name: string | RegExp) => page.getByRole('region', { name });
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });
const frame = (page: Page) => page.frameLocator('iframe[title="The email as people see it"]');
const view = (page: Page, name: 'Design' | 'Code' | 'Preview') => page.getByRole('group', { name: 'View' }).getByRole('button', { name }).click();
const subject = (page: Page) => page.getByRole('textbox', { name: 'Subject' });

/** An email as a mail program saves it. */
function eml(): Buffer {
  const lines = [
    'Subject: =?UTF-8?Q?Nowe_zasady_=E2=80=93_odpowied=C5=BA?=',
    'MIME-Version: 1.0',
    'Content-Type: multipart/related; boundary=b',
    '',
    '--b',
    'Content-Type: text/html; charset=utf-8',
    '',
    '<body><h1>Nowe zasady</h1><p>Proszę <a href="https://forms.example.com/a?b=1">odpowiedzieć tutaj</a>.</p>',
    '<img src="cid:logo" alt="Logo"><img src="https://pixel.example.net/o" width="1" height="1">',
    '<img src="https://www.example.com/photo.png" alt="Photo"><script>x()</script></body>',
    '--b',
    'Content-Type: image/png; name="logo.png"',
    'Content-ID: <logo>',
    'Content-Transfer-Encoding: base64',
    '',
    png.toString('base64'),
    '--b--',
    '',
  ];
  return Buffer.from(lines.join('\r\n'));
}

test('an operator imports an email and lets its links lead to the campaign', async ({ page, newPage }) => {
  const { operator, company } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'New rules');
  await page.goto(scenario);
  const card = part(page, 'Email');
  await expect(card).toContainText('There is no email yet');
  await card.getByRole('button', { name: 'Import an email' }).click();
  const form = page.getByRole('dialog');
  await form.getByLabel('File', { exact: true }).setInputFiles({ name: 'nowe.eml', mimeType: 'message/rfc822', buffer: eml() });
  await form.getByRole('button', { name: 'Import' }).click();

  await expect(page.getByRole('heading', { name: 'The email is imported' })).toBeVisible();
  await expect(part(page, 'Changed so that the email works here')).toContainText('pixel.example.net');
  await expect(part(page, /To correct/)).toContainText('There is no link to the pages');
  await expect(part(page, 'From other servers')).toContainText('https://www.example.com/photo.png');
  await checkPhone(page);
  await page.getByRole('link', { name: 'Open in the editor' }).click();

  await expect(frame(page).getByRole('heading', { name: 'Nowe zasady' })).toBeVisible();
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' })).toContainText('Email');
  await expect(subject(page)).toHaveValue('Nowe zasady – odpowiedź');
  await expect(part(page, 'Fields on this page')).toHaveCount(0);
  await expect(part(page, 'When the form is sent')).toHaveCount(0);
  const links = part(page, 'Links');
  await expect(links).toContainText('odpowiedzieć tutaj');
  await expect(links).toContainText('https://forms.example.com/a?b=1');
  await links.getByRole('button', { name: 'Point all links at the campaign' }).click();
  await expect(links).toContainText('The first page of the campaign');
  await expect(links.getByRole('button')).toHaveCount(0);
  await expect(part(page, 'To correct')).toHaveCount(0);

  // It is one step, and the subject has its own.
  await subject(page).fill('Zasady dla {{ first_name }}');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();
  await button(page, 'Undo').click();
  await expect(subject(page)).toHaveValue('Nowe zasady – odpowiedź');
  await button(page, 'Undo').click();
  await expect(links).toContainText('https://forms.example.com/a?b=1');
  await button(page, 'Redo').click();
  await button(page, 'Redo').click();
  await expect(subject(page)).toHaveValue('Zasady dla {{ first_name }}');
  await expect(button(page, 'Save')).toBeDisabled();
  await checkPhone(page);

  await view(page, 'Preview');
  await expect(page.getByTestId('subject')).toHaveText('Zasady dla Anna');
  await expect(frame(page).getByRole('img', { name: 'Logo' })).toBeVisible();
  await expect(frame(page).getByText('Photo')).toBeVisible();
  const kind = page.getByRole('group', { name: 'What people see' });
  await kind.getByRole('button', { name: 'No pictures' }).click();
  await expect(frame(page).getByText('Logo')).toBeVisible();
  await expect(frame(page).getByRole('img')).toHaveCount(0);
  await kind.getByRole('button', { name: 'Text only' }).click();
  await expect(page.getByTestId('plain')).toContainText('odpowiedzieć tutaj: https://');
  await checkPhone(page);

  await page.goto(scenario);
  await expect(part(page, 'Email')).toContainText('Zasady dla {{ first_name }}');
});

test('an email is written by hand, and its text too', async ({ page, newPage }) => {
  const { operator, company } = await newAccounts(newPage);
  await largeWindow(page);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'Questionnaire');
  await page.goto(scenario);
  await button(page, 'Write an email').click();
  await expect(subject(page)).toHaveValue('Questionnaire');
  await expect(frame(page).getByText('Hello')).toBeVisible();
  // Nothing in an email can be filled in, so nothing like it is offered.
  const blocks = part(page, 'Blocks and layers');
  await expect(blocks.getByRole('button', { name: 'Text', exact: true })).toBeVisible();
  await expect(blocks.getByRole('button', { name: /field|form|password|choice/i })).toHaveCount(0);

  const text = part(page, 'Without HTML');
  await expect(text).toContainText('Open the page: {{ link }}');
  await text.getByRole('button', { name: 'Write your own' }).click();
  await text.getByRole('textbox').fill('Hello, please look at the page.');
  await button(page, 'Save').click();
  await expect(part(page, 'To correct')).toContainText('There is no link to the pages');
  await text.getByRole('textbox').fill('Hello, please look at {{ link }}');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();
  expect((await api(page, 'GET', `/api/v1${scenario}/email`)).text).toBe('Hello, please look at {{ link }}');
  await text.getByRole('button', { name: 'Make it from the HTML again' }).click();
  await expect(text).toContainText('Open the page: {{ link }}');

  // A link that leads elsewhere is changed where it stands.
  await frame(page).getByRole('link', { name: 'Open the page' }).click();
  const leads = part(page, /^Selected/).getByLabel('Leads to');
  await expect(leads).toHaveValue('{{ link }}');
  await leads.fill('https://www.example.com');
  await leads.press('Enter');
  await expect(part(page, 'To correct')).toContainText('There is no link to the pages');
  await part(page, /^Selected/).getByRole('button', { name: 'Lead to the campaign' }).click();
  await expect(leads).toHaveValue('{{ link }}');
  await expect(part(page, 'To correct')).toHaveCount(0);
});

test('an email that is not saved yet goes with its writer to every view', async ({ page, newPage }) => {
  const { operator, company } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'Questionnaire');
  await page.goto(scenario);
  await button(page, 'Write an email').click();
  await expect(frame(page).getByText('Hello')).toBeVisible();
  await subject(page).fill('Other rules');
  const leave = page.getByRole('dialog');
  await view(page, 'Code');
  await expect(page).toHaveURL(/view=code$/);
  await expect(leave).toHaveCount(0);
  await view(page, 'Design');
  await expect(page).toHaveURL(/\/email$/);
  await expect(leave).toHaveCount(0);
  await expect(subject(page)).toHaveValue('Other rules');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();

  // The browser asks before it closes a page with something that was just typed.
  await subject(page).press('End');
  await subject(page).pressSequentially('!');
  const asked = page.waitForEvent('dialog');
  await page.close({ runBeforeUnload: true });
  const dialog = await asked;
  expect(dialog.type()).toBe('beforeunload');
  await dialog.dismiss();
  await expect(subject(page)).toHaveValue('Other rules!');
  // Leaving it for another page asks, too.
  await page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('link', { name: 'Questionnaire' }).click();
  await expect(leave).toBeVisible();
});

test('a viewer sees the email and cannot change it', async ({ page, newPage }) => {
  const { operator, viewer, company } = await newAccounts(newPage);
  const other = await newPage();
  await login(other, operator.username, operator.password);
  const scenario = await newScenario(other, company, 'Example', 'example');
  await login(page, viewer.username, viewer.password);
  await page.goto(scenario);
  const card = part(page, 'Email');
  await expect(card.getByRole('button')).toHaveCount(0);
  await card.getByRole('link', { name: 'How do you work best?' }).click();
  await expect(frame(page).getByText('The questionnaire is short')).toBeVisible();
  await expect(subject(page)).toHaveAttribute('readonly');
  await expect(button(page, 'Save')).toHaveCount(0);
  await expect(button(page, 'Write your own')).toHaveCount(0);
  await view(page, 'Preview');
  await expect(frame(page).getByText('Hello Anna,')).toBeVisible();
  // A phone has room for it, too.
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(async () => (await page.locator('iframe').boundingBox())?.height).toBeGreaterThan(400);
});

test('an operator sends the email of a scenario to themselves', async ({ page, newPage }) => {
  const mail = await mailServer('Right-pass-1');
  const { admin, company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'Remote work', 'example');
  const engagement = await running(page, company);
  const agent = await quietAgent(admin);
  const address = await api(page, 'POST', `/api/v1${engagement}/addresses`, { agent: agent.id, host: 'portal.example.com', port: 443 });

  await page.goto(engagement);
  await expect(page.getByText(/^X-Engagement: [0-9a-f]{32}$/)).toBeVisible();
  const dialog = page.getByRole('dialog');
  const open = () => page.getByRole('button', { name: 'Test page' }).click();
  await open();
  await expect(dialog.getByText('To send yourself its email, choose a scenario for the test page first.')).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).click();

  await api(page, 'PATCH', `/api/v1${engagement}/addresses/${address.id}`, { test_scenario: scenario.split('/').pop() });
  await page.reload();
  await open();
  await expect(dialog.getByRole('link', { name: 'Add a sender' })).toBeVisible();
  const sender = (name: string, password: string) =>
    api(page, 'POST', `/api/v1/companies/${company.id}/senders`, {
      name, host: '127.0.0.1', port: mail.port, encryption: 'none', username: 'campaigns', password, from_name: 'Service desk', from_address: 'desk@acme-support.com', per_minute: 30,
    });
  await sender('A wrong one', 'Wrong');
  await sender('Relay', 'Right-pass-1');
  await page.reload();
  await open();
  const send = dialog.getByRole('button', { name: 'Send me a test' });
  await expect(dialog.getByRole('combobox', { name: 'Sender' })).toHaveValue('A wrong one');
  await send.click();
  await expect(dialog.getByText('Your account has no email address. Enter one in your profile first.')).toBeVisible();

  await api(admin, 'PATCH', `/api/v1/users/${operator.id}`, { email: 'jan@tester.example', first_name: 'Jan' });
  await send.click();
  await expect(dialog.getByText('The mail server refused the sign-in: 535 Wrong password')).toBeVisible();
  await checkPhone(page);
  await pick(dialog.getByRole('combobox', { name: 'Sender' }), 'Relay');
  await expect(dialog.getByText('Wrong password')).toHaveCount(0);
  await send.click();
  await expect(dialog.getByText('Sent to jan@tester.example. Its link opens the test pages.')).toBeVisible();
  await checkPhone(page);
  expect(mail.emails).toHaveLength(1);
  expect(mail.emails[0]).toContain('Subject: How do you work best?');
  expect(mail.emails[0]).toContain('Hello Jan,');
  mail.close();
});
