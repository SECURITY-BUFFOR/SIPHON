import type { Page } from '@playwright/test';
import { emailTo, part, ready, start } from './campaigns';
import { checkPhone, expect, mailServer } from './helpers';
import { test, world } from './machine';

test.use({ ignoreHTTPSErrors: true });

type Dropped = { name: string; text: string };

/** An email with another one attached, as people send it to whoever looks after such emails. */
const report = (from: string, email: string) =>
  [
    `From: ${from}`, 'To: phishing@acme.com', 'Subject: Is this real?', `Date: ${new Date().toUTCString().replace('GMT', '+0000')}`, 'MIME-Version: 1.0',
    'Content-Type: multipart/mixed; boundary="b1"', '', '--b1', 'Content-Type: message/rfc822', '', email, '--b1--', '',
  ].join('\r\n');

/** Drops files on the dialog, as from a folder. */
async function drop(page: Page, files: Dropped[]) {
  const data = await page.evaluateHandle((all) => {
    const transfer = new DataTransfer();
    for (const f of all) transfer.items.add(new File([f.text], f.name));
    return transfer;
  }, files);
  await page.getByText('Drop files here').dispatchEvent('drop', { dataTransfer: data });
}

test('reports are entered from files', async ({ page, newPage, machine }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const { url } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com', 'ewa@acme.com', 'jan@acme.com', 'ola@acme.com']);
  await start(page, url, mail, 4);
  const to = (name: string) => emailTo(mail, `${name}@acme.com`);
  const files = [
    { name: 'ewa.eml', text: report('Ewa Nowak <ewa@acme.com>', to('ewa')) },
    // This one says nothing about when it was reported.
    { name: 'jan.eml', text: to('jan') },
    { name: 'lunch.eml', text: report('Jan Nowak <jan@acme.com>', 'Subject: Lunch\r\n\r\nAt twelve?') },
  ];

  await part(page, 'Sending').getByRole('button', { name: 'Enter a report' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'From files' }).click();
  await expect(dialog.getByRole('button', { name: 'Enter reports' })).toBeDisabled();
  await checkPhone(page);
  await drop(page, files);
  await expect(dialog).toContainText('2 people reported the email');
  await expect(dialog).toContainText('1 file or line cannot be used');
  await dialog.getByText('Show why').click();
  await expect(dialog.getByRole('listitem').filter({ hasText: 'lunch.eml' })).toContainText('names nobody of this campaign');
  await dialog.getByText('Show who').click();
  await expect(dialog.getByRole('listitem').filter({ hasText: 'ewa Nowak' })).toContainText('sent in by ewa@acme.com');
  await expect(dialog.getByRole('listitem').filter({ hasText: 'jan Nowak' })).toContainText('no time');
  await expect(dialog.getByLabel('When, for 1 person without a time')).toBeVisible();
  await checkPhone(page);
  const when = dialog.getByLabel('When, for 1 person without a time');
  const now = await when.inputValue();
  await when.fill('2020-01-02T10:00');
  await dialog.getByRole('button', { name: 'Enter 2 reports' }).click();
  await expect(dialog).toContainText('This is before the campaign was started.');
  await when.fill(now);
  await dialog.getByRole('button', { name: 'Enter 2 reports' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByText('2 reports entered')).toBeVisible();
  await expect(part(page, 'Sending')).toContainText('2 people');

  // Once more, and with a list: what is known is not entered again.
  await part(page, 'Sending').getByRole('button', { name: 'Enter a report' }).click();
  await dialog.getByRole('button', { name: 'From files' }).click();
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), dialog.getByRole('button', { name: 'choose them' }).click()]);
  expect(chooser.isMultiple()).toBe(true);
  await chooser.setFiles([
    { name: 'ewa.eml', mimeType: 'message/rfc822', buffer: Buffer.from(files[0].text) },
    { name: 'list.csv', mimeType: 'text/csv', buffer: Buffer.from(`Who,When\nanna@acme.com,${new Date().toISOString()}\nola@acme.com,11/03/2026 09:14\n`) },
  ]);
  await expect(dialog).toContainText('2 people reported the email');
  await expect(dialog).toContainText('1 of them was known already');
  await dialog.getByText('Show why').click();
  await expect(dialog.getByRole('listitem').filter({ hasText: 'list.csv, line 3' })).toContainText('can mean two days');
  await dialog.getByRole('button', { name: 'Enter 1 report' }).click();
  await expect(part(page, 'Sending')).toContainText('3 people');

  // The page of a person says how it is known.
  await part(page, 'Sending').locator('a[href$="step=reported"]').click();
  await page.getByRole('table').getByRole('link', { name: 'ewa Nowak' }).click();
  const line = part(page, 'What happened').getByRole('listitem').filter({ hasText: 'Reported the email' });
  await expect(line).toContainText('found in a file, entered by');
  await expect(line).toContainText('sent in by ewa@acme.com');
  mail.close();
});
