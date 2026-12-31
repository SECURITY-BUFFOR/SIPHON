import { readFileSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { connect } from 'node:tls';
import { emailTo, part, ready, start } from './campaigns';
import { api, checkPhone, expect, login, mailServer, newAccounts, pick, unique } from './helpers';
import { test, world } from './machine';

test.use({ ignoreHTTPSErrors: true });

const PORT = Number(process.env.E2E_MAILBOX_PORT);
const PASSWORD = process.env.E2E_MAILBOX_PASSWORD!;
const AUTHORITY = process.env.E2E_MAILBOX_CA!;

/** Somebody forwards an email to this mailbox. */
async function forward(mailbox: string, from: string, email: string) {
  const text = [`From: ${from}`, `To: ${mailbox}`, 'Subject: Fwd: suspicious', 'MIME-Version: 1.0', 'Content-Type: multipart/mixed; boundary="b1"', '', '--b1', 'Content-Type: message/rfc822', '', email.replace(/\r\n\.\r\n$/, '\r\n'), '--b1--', ''].join('\r\n');
  const socket = connect({ host: 'localhost', port: PORT, ca: readFileSync(AUTHORITY) });
  let heard = '';
  socket.on('data', (d) => (heard += d));
  const until = (end: RegExp) => expect.poll(() => heard, { timeout: 10_000 }).toMatch(end);
  await until(/^\* OK/);
  socket.write(`a LOGIN ${mailbox} ${PASSWORD}\r\n`);
  await until(/^a OK/m);
  socket.write(`b APPEND INBOX {${Buffer.byteLength(text)}}\r\n`);
  await until(/^\+/m);
  socket.write(`${text}\r\n`);
  await until(/^b OK/m);
  socket.end('c LOGOUT\r\n');
}

test('a reported email in the mailbox counts without anybody entering it', async ({ page, newPage, machine }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const { url } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com', 'ewa@acme.com']);
  const mailbox = `${unique('phishing')}@acme.com`;

  await page.goto(`/companies/${company.id}/senders`);
  const card = part(page, 'Mailbox for reported emails');
  await card.getByRole('button', { name: 'Set up the mailbox' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toContainText('Enter the password.');
  await dialog.getByLabel('Address of the mailbox').fill(mailbox);
  await dialog.getByLabel('Mail server').fill('localhost');
  await dialog.getByLabel('Port').fill(String(PORT));
  await dialog.getByLabel('Password').fill('wrong');
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(card).toContainText(mailbox);
  await expect(card).toContainText('no engagement with a started campaign is running');
  const check = card.getByRole('button', { name: 'Check now' });
  await check.click();
  await expect(card.getByRole('status')).toContainText('upload the certificate of that authority');

  await card.getByRole('button', { name: 'Change' }).click();
  await dialog.locator('input[type=file]').setInputFiles(AUTHORITY);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toContainText('Enter the password again, because the server changes.');
  await dialog.getByLabel('Password').fill('wrong');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  await check.click();
  await expect(card.getByRole('status')).toContainText('refuses the sign-in');
  await card.getByRole('button', { name: 'Change' }).click();
  await dialog.getByLabel('Password').fill(PASSWORD);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);

  // The client tries it out with a test email before the campaign begins.
  await api(page, 'POST', `/api/v1${url}/test_email`, {});
  await expect.poll(() => mail.emails.length).toBe(1);
  await forward(mailbox, 'Jan Tester <jan@tester.example>', mail.emails[0]);
  await forward(mailbox, 'Somebody <somebody@example.com>', 'Subject: Cheap shoes\r\n\r\nOnly today.\r\n');
  await check.click();
  await expect(card.getByRole('status')).toContainText('looked at 2 emails from the last 7 days. Recognised: 1 test email.');
  await expect(card).toContainText('No reports yet');
  await checkPhone(page);

  mail.emails.length = 0;
  await start(page, url, mail, 2);
  await forward(mailbox, 'Ewa Nowak <ewa@acme.com>', emailTo(mail, 'ewa@acme.com'));
  await page.goto(`/companies/${company.id}/senders`);
  await check.click();
  await expect(card.getByRole('status')).toContainText('Recognised: 1 test email and the email of 1 person.');
  await expect(async () => {
    await page.reload();
    await expect(card).toContainText('1 report so far', { timeout: 1_000 });
  }).toPass({ timeout: 30_000 });
  await page.goto(url);
  // It is in both charts and in the files, too.
  const fast = part(page, 'How fast');
  await expect(fast).toContainText('until the first report');
  for (const name of ['After the email', 'Day by day']) {
    const chart = page.getByRole('slider', { name });
    await chart.press('End');
    await expect(chart).toHaveAttribute('aria-valuetext', /, 1 reported$/);
    await chart.press('Escape');
  }
  await page.getByRole('button', { name: 'Save results' }).click();
  await dialog.getByLabel('CSV').check();
  await pick(dialog.getByRole('combobox', { name: 'Table' }), 'Summary');
  const [file] = await Promise.all([page.waitForEvent('download'), dialog.getByRole('button', { name: 'Save' }).click()]);
  expect(await readFile(await file.path(), 'utf8')).toMatch(/^Reported.*,1(,|\r?$)/m);

  await part(page, 'Sending').locator('a[href$="step=reported"]').click();
  await page.getByRole('table').getByRole('link', { name: 'ewa Nowak' }).click();
  const line = part(page, 'What happened').getByRole('listitem').filter({ hasText: 'Reported the email' });
  await expect(line).toContainText(`found in ${mailbox}, sent in by ewa@acme.com`);

  await page.goto(`/companies/${company.id}/senders`);
  await card.getByRole('button', { name: 'Remove' }).click();
  await dialog.getByRole('button', { name: 'Remove' }).click();
  await expect(card.getByRole('button', { name: 'Set up the mailbox' })).toBeVisible();
  mail.close();
});

test('the mailbox says what is wrong, and only operators change it', async ({ page, newPage }) => {
  const { company, operator: changes, viewer } = await newAccounts(newPage);
  await login(page, viewer.username, viewer.password);
  const card = part(page, 'Mailbox for reported emails');
  await page.goto(`/companies/${company.id}/senders`);
  await expect(card).toContainText('None is set up.');
  const problem = { text: 'The secret of the app has expired. Ask the client\'s administrator for a new one and enter it here.', since: '2026-11-03T09:40:00Z' };
  const now = { kind: 'microsoft', address: 'phishing@acme.com', folder: 'INBOX', tenant: 'acme.com', app: '99999999-2222-4333-8444-555555555555', has_secret: true, authority: null, read_at: problem.since, problem, found: 1063, left_out: 2, reads: true };
  await page.route('**/mailbox', (route) => route.fulfill({ json: now }));
  await page.reload();
  await expect(card.getByRole('alert')).toContainText('has expired');
  await expect(card.getByRole('alert')).toContainText('no reports from there are counted');
  await expect(card).toContainText('Microsoft 365, folder INBOX');
  await expect(card).toContainText('1,063 reports so far');
  await expect(card).toContainText('2 emailsThe mail server did not hand them over.');
  await expect(card.getByRole('button')).toHaveCount(0);
  await checkPhone(page);

  const operator = await newPage();
  await login(operator, changes.username, changes.password);
  await operator.route('**/mailbox', (route) => route.fulfill({ json: now }));
  await operator.goto(`/companies/${company.id}/senders`);
  await part(operator, 'Mailbox for reported emails').getByRole('button', { name: 'Change' }).click();
  const dialog = operator.getByRole('dialog');
  await expect(dialog.getByLabel('Application (client) ID')).toHaveValue(now.app);
  await expect(dialog.getByLabel('Client secret')).toHaveValue('');
  await expect(dialog).toContainText('Empty keeps the stored one.');
  await expect(dialog.getByLabel('Mail server')).toHaveCount(0);
  await checkPhone(operator);
  await dialog.getByRole('button', { name: 'Cancel' }).click();

  // Whoever hears nothing does not know whether SIPHON still reads it.
  await operator.route('**/mailbox', (route) => (route.request().method() === 'DELETE' ? route.fulfill({ status: 409, json: { detail: 'The mailbox is being read.' } }) : route.fallback()));
  await part(operator, 'Mailbox for reported emails').getByRole('button', { name: 'Remove' }).click();
  await dialog.getByRole('button', { name: 'Remove' }).click();
  await expect(operator.getByText('The mailbox is being read.')).toBeVisible();
  await expect(dialog).toContainText('Remove the mailbox?');
});
