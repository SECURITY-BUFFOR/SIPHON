import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { api, checkPhone, expect, largeWindow, login, mailServer, newAccounts, newScenario, pick, png, quietAgent, running, test, zip } from './helpers';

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

test('an email shows everybody a QR code with their own link', async ({ page, newPage }) => {
  const { operator, company } = await newAccounts(newPage);
  await largeWindow(page);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'Questionnaire');
  await page.goto(scenario);
  await button(page, 'Write an email').click();
  await frame(page).getByText('Hello').click();
  await part(page, 'Blocks and layers').getByRole('button', { name: 'QR code' }).click();
  const code = frame(page).getByRole('img', { name: 'QR code' });
  await expect(code).toBeVisible();
  await expect.poll(() => code.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBeGreaterThan(100);
  await expect(part(page, /^Selected/).getByRole('combobox', { name: 'Picture' })).toHaveValue('A QR code with the link');
  await expect(part(page, 'Links')).toContainText('A QR code');

  // It leads to the pages, so the email needs no other link. Whoever has no pictures sees the address.
  await frame(page).getByRole('link', { name: 'Open the page' }).click();
  await page.keyboard.press('Delete');
  await expect(frame(page).getByRole('link')).toHaveCount(0);
  await expect(part(page, 'Without HTML')).toContainText('{{ link }}');
  await expect(part(page, 'To correct')).toHaveCount(0);
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();
  expect((await api(page, 'GET', `/api/v1${scenario}/email`)).html).toContain('src="{{ qrcode }}"');

  // Any picture can become one.
  await part(page, 'Blocks and layers').getByRole('button', { name: 'Picture' }).click();
  await pick(part(page, /^Selected/).getByRole('combobox', { name: 'Picture' }), 'A QR code with the link');
  await expect(frame(page).getByRole('img')).toHaveCount(2);
  await view(page, 'Preview');
  await expect(frame(page).getByRole('img', { name: 'QR code' })).toBeVisible();
});

const add = (page: Page) => part(page, 'Attachments').getByRole('button', { name: 'Add an attachment' }).click();

test('an email brings files that tell whether somebody opened them', async ({ page, newPage }) => {
  const { operator, viewer, company } = await newAccounts(newPage);
  await largeWindow(page);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'Invoice');
  await page.goto(scenario);
  await button(page, 'Write an email').click();
  const files = part(page, 'Attachments');
  await expect(files).toContainText('This email brings no files.');
  await add(page);
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('combobox', { name: 'Kind of file' })).toHaveValue('Word document');
  // Nobody should wonder later why so few of them were opened.
  await expect(dialog).toContainText('Enable Editing');
  await dialog.getByLabel('Name of the file').fill('Invoice for {{ last_name }}');
  await dialog.getByText('Voucher', { exact: true }).click();
  const [sample] = await Promise.all([page.waitForEvent('download'), dialog.getByRole('button', { name: 'Download a sample' }).click()]);
  expect(sample.suggestedFilename()).toBe('Invoice for Kowalska.docx');
  expect((await readFile(await sample.path())).subarray(0, 2).toString()).toBe('PK');
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Add and design' }).click();
  // It is designed in an editor of its own, and the email has it already.
  await expect(page.getByRole('heading', { name: 'Invoice for {{ last_name }}.docx' })).toBeVisible();
  const saved = async () => (await api(page, 'GET', `/api/v1${scenario}/email`)).attachments;
  expect(await saved()).toMatchObject([{ kind: 'docx', name: 'Invoice for {{ last_name }}.docx', html: expect.stringContaining('Lunch voucher'), title: '', button: '' }]);
  await page.goBack();
  await expect(files.getByRole('listitem')).toContainText('Invoice for {{ last_name }}.docx');
  await expect(files.getByRole('listitem')).toContainText('SIPHON sees when it is opened and when its QR code is scanned.');

  // Another kind of file has another ending, and says what it cannot do.
  await add(page);
  await pick(dialog.getByRole('combobox', { name: 'Kind of file' }), 'PDF document');
  await expect(dialog).toContainText('A PDF cannot tell that somebody opened it.');
  await expect(dialog.getByLabel('Name of the file')).toHaveValue('Document.pdf');
  await pick(dialog.getByRole('combobox', { name: 'Kind of file' }), 'Calendar invitation');
  await expect(dialog.getByText('Voucher', { exact: true })).toHaveCount(0);
  await expect(dialog.getByLabel('Begins at')).toHaveValue('10:00');
  await expect(dialog.getByLabel('Minutes')).toHaveValue('30');
  await dialog.getByLabel('Name of the file').fill('Meeting');
  await dialog.getByLabel('Heading').fill('Results of the survey');
  await dialog.getByLabel('Working days after the email').fill('2');
  await dialog.getByLabel('Begins at').fill('14:30');
  await dialog.getByLabel('Minutes').fill('45');
  await dialog.getByRole('button', { name: 'Add', exact: true }).click();
  // It is a step like every other.
  await expect(files.getByRole('listitem')).toHaveCount(2);
  await button(page, 'Undo').click();
  await expect(files.getByRole('listitem')).toHaveCount(1);
  await button(page, 'Redo').click();
  // It is changed where it was made.
  await files.getByRole('button', { name: 'Meeting.ics', exact: true }).click();
  await dialog.getByLabel('Name of the file').fill('');
  await expect(dialog.getByRole('button', { name: 'Apply' })).toBeDisabled();
  await dialog.getByLabel('Name of the file').fill('Meeting');
  await dialog.getByRole('button', { name: 'Apply' }).click();
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();
  expect((await saved())[1]).toMatchObject({ kind: 'ics', name: 'Meeting.ics', title: 'Results of the survey', html: '', days: 2, time: '14:30', minutes: 45, qrcode: false });
  await checkPhone(page);

  await view(page, 'Preview');
  await expect(page.getByTestId('attached')).toHaveText('Invoice for Kowalska.docx, Meeting.ics');
  await view(page, 'Design');
  await files.getByRole('button', { name: 'Remove Meeting.ics' }).click();
  await expect(files.getByRole('listitem')).toHaveCount(1);

  // A viewer looks at a file and changes nothing.
  const other = await newPage();
  await login(other, viewer.username, viewer.password);
  await other.goto(`${scenario}/email`);
  const shown = part(other, 'Attachments');
  await expect(shown.getByRole('listitem')).toHaveCount(2);
  await expect(shown.getByRole('button', { name: /Add|Remove/ })).toHaveCount(0);
  const [seen] = await Promise.all([other.waitForEvent('download'), shown.getByRole('button', { name: 'Download a sample of Meeting.ics' }).click()]);
  expect(await readFile(await seen.path(), 'utf8')).toContain('SUMMARY:Results of the survey');
});

test('somebody attaches a file that they made themselves', async ({ page, newPage }) => {
  const { operator, company } = await newAccounts(newPage);
  await largeWindow(page);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'Plan');
  await page.goto(scenario);
  await button(page, 'Write an email').click();
  const files = part(page, 'Attachments');
  const dialog = page.getByRole('dialog');
  const upload = dialog.getByLabel('File', { exact: true });
  const stored = async () => (await api(page, 'GET', `/api/v1${scenario}/email/files`)).map((f: { path: string }) => f.path);
  const own = (text: string) => ({ name: 'Plan for you.html', mimeType: 'text/html', buffer: Buffer.from(`<!doctype html><title>Plan</title><h1>${text}</h1><p><a href="{{ link }}">More</a></p>`) });

  await add(page);
  await pick(dialog.getByRole('combobox', { name: 'Kind of file' }), 'A file of your own');
  await expect(dialog).toContainText('{{ qrcode }}');
  await expect(dialog.getByRole('button', { name: 'Add' })).toBeDisabled();
  // Nothing that runs a program goes along.
  await upload.setInputFiles(zip('Plan.docm', { 'word/vbaProject.bin': 'x' }));
  const refused = dialog.getByText(/^Files with macros are not possible/);
  await expect(refused).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Add' })).toBeDisabled();

  // Whoever changes their mind leaves nothing behind.
  await upload.setInputFiles(own('First'));
  await expect(dialog.getByLabel('Name of the file')).toHaveValue('Plan for you.html');
  expect(await stored()).toHaveLength(1);
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await expect.poll(stored).toEqual([]);

  await add(page);
  await pick(dialog.getByRole('combobox', { name: 'Kind of file' }), 'A file of your own');
  await upload.setInputFiles(own('First'));
  await expect(refused).toHaveCount(0);
  await upload.setInputFiles(own('Second for {{ first_name }}'));
  await expect(dialog.getByRole('button', { name: 'Add' })).toBeEnabled();
  await dialog.getByRole('button', { name: 'Add' }).click();
  await expect(files.getByRole('listitem')).toContainText('SIPHON sees when it is opened and when its link is used.');
  // It is listed once, under its own name.
  await expect(part(page, 'Files of this email')).toHaveCount(0);
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();
  await expect.poll(stored).toHaveLength(1);

  const [sample] = await Promise.all([page.waitForEvent('download'), files.getByRole('button', { name: 'Download a sample of Plan for you.html' }).click()]);
  expect(sample.suggestedFilename()).toBe('Plan for you.html');
  const text = await readFile(await sample.path(), 'utf8');
  expect(text).toContain('Second for Anna');
  expect(text).not.toContain('{{');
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

test('an invitation has only numbers that make a meeting', async ({ page, newPage }) => {
  const { operator, company } = await newAccounts(newPage);
  await largeWindow(page);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'Meeting');
  await page.goto(scenario);
  await button(page, 'Write an email').click();
  await add(page);
  const dialog = page.getByRole('dialog');
  await pick(dialog.getByRole('combobox', { name: 'Kind of file' }), 'Calendar invitation');
  const [days, minutes] = [dialog.getByLabel('Working days after the email'), dialog.getByLabel('Minutes')];
  // What cannot be is changed at once, where somebody sees it.
  await days.fill('-1');
  await minutes.fill('2000');
  await minutes.press('Tab');
  await expect(days).toHaveValue('0');
  await expect(minutes).toHaveValue('1440');
  await minutes.fill('');
  await days.fill('99');
  await days.press('Tab');
  await expect(days).toHaveValue('60');
  await expect(minutes).toHaveValue('30');
  // Also without leaving the field.
  await minutes.fill('0.6');
  await minutes.press('Enter');
  await expect(dialog).toHaveCount(0);
  await subject(page).fill('Please come');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();
  expect((await api(page, 'GET', `/api/v1${scenario}/email`)).attachments).toMatchObject([{ kind: 'ics', days: 60, minutes: 1 }]);
});

test('whoever leaves with the keyboard is asked about what they are typing', async ({ page, newPage }) => {
  const { operator, company } = await newAccounts(newPage);
  await largeWindow(page);
  await login(page, operator.username, operator.password);
  const scenario = await newScenario(page, company, 'News');
  await page.goto(scenario);
  await button(page, 'Write an email').click();
  await subject(page).fill('Old news');
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();
  await subject(page).fill('New news');
  // The cursor is still in the field.
  await page.goBack();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(page).toHaveURL(new RegExp(`${scenario}$`));
  expect((await api(page, 'GET', `/api/v1${scenario}/email`)).subject).toBe('New news');
});
