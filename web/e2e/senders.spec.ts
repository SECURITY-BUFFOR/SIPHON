import { api, checkPhone, expect, login, mailServer, newAccounts, pick, test } from './helpers';

test('an operator adds a sender and checks the sign-in', async ({ page, newPage }) => {
  const mail = await mailServer('Right-pass-1');
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await page.goto(`/companies/${company.id}`);
  await page.getByRole('navigation', { name: 'Company' }).getByRole('link', { name: 'Senders' }).click();
  await expect(page.getByText('No senders yet.')).toBeVisible();
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' })).toContainText('Senders');
  await page.getByRole('button', { name: 'New sender' }).click();
  const form = page.getByRole('dialog');
  await form.getByLabel('Name', { exact: true }).fill('Client relay');
  await form.getByLabel('Name in emails').fill('Service desk');
  await form.getByLabel('Address in emails').fill('desk@acme-support.com');
  await form.getByLabel('Mail server').fill('127.0.0.1');
  await expect(form.getByLabel('Port')).toHaveValue('587');
  await pick(form.getByRole('combobox', { name: 'Encryption' }), 'TLS from the start');
  await expect(form.getByLabel('Port')).toHaveValue('465');
  await pick(form.getByRole('combobox', { name: 'Encryption' }), 'None');
  await expect(form.getByText('The password and all emails can be read on the way.')).toBeVisible();
  await form.getByLabel('Port').fill(String(mail.port));
  await form.getByLabel('Username').fill('campaigns');
  await form.getByRole('button', { name: 'Create' }).click();
  await expect(form.getByText('Enter the password.')).toBeVisible();
  await form.getByLabel('Password').fill('Wrong');
  await checkPhone(page);
  await form.getByRole('button', { name: 'Create' }).click();

  const row = page.getByRole('row').filter({ hasText: 'Client relay' });
  await expect(row).toContainText('desk@acme-support.com');
  await checkPhone(page);
  const more = row.getByRole('button', { name: 'More about Client relay' });
  await more.click();
  await page.getByRole('menuitem', { name: 'Check the sign-in' }).click();
  await expect(row.getByText('The mail server refused the sign-in: 535 Wrong password')).toBeVisible();
  await checkPhone(page);
  await more.click();
  await page.getByRole('menuitem', { name: 'Change' }).click();
  await expect(form.getByLabel('Password')).toHaveValue('');
  await form.getByLabel('Password').fill('Right-pass-1');
  await form.getByRole('button', { name: 'Save' }).click();
  await more.click();
  await page.getByRole('menuitem', { name: 'Check the sign-in' }).click();
  await expect(row.getByText('The mail server accepts the sign-in.')).toBeVisible();

  // Without typing the password again it stays.
  await more.click();
  await page.getByRole('menuitem', { name: 'Change' }).click();
  await form.getByLabel('Emails per minute').fill('60');
  await pick(form.getByRole('combobox', { name: 'Encryption' }), 'STARTTLS');
  await form.getByLabel('Certificate of an authority', { exact: true }).setInputFiles({ name: 'root.cer', mimeType: 'application/x-x509-ca-cert', buffer: Buffer.from('nothing') });
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(form.getByText(/This is not a certificate/)).toBeVisible();
  await form.getByRole('button', { name: 'Cancel' }).click();
  const [sender] = await api(page, 'GET', `/api/v1/companies/${company.id}/senders`);
  expect(sender).toMatchObject({ per_minute: 30, has_password: true });

  await more.click();
  await page.getByRole('menuitem', { name: 'Delete' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
  await expect(page.getByText('No senders yet.')).toBeVisible();
  mail.close();
});

test('an operator gives a sender headers of its own', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await api(page, 'POST', `/api/v1/companies/${company.id}/senders`, { name: 'Relay', host: 'mail.acme.com', from_address: 'desk@acme.com' });
  await page.goto(`/companies/${company.id}/senders`);
  const row = page.getByRole('row').filter({ hasText: 'Relay' });
  const form = page.getByRole('dialog');
  const change = async () => {
    await row.getByRole('button', { name: 'More about Relay' }).click();
    await page.getByRole('menuitem', { name: 'Change' }).click();
  };
  const add = async (n: number, name: string, value: string) => {
    await form.getByRole('button', { name: 'Add header' }).click();
    await form.getByLabel(`Name ${n}`, { exact: true }).fill(name);
    await form.getByLabel(`Value ${n}`, { exact: true }).fill(value);
  };
  await change();
  await add(1, 'Reply-To', 'help@acme.com');
  await add(2, 'Subject', 'Hello');
  // One that nobody filled in does not matter.
  await form.getByRole('button', { name: 'Add header' }).click();
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(form.getByText('“Subject”: The subject belongs to the email of the scenario.')).toBeVisible();
  await checkPhone(page);
  await form.getByLabel('Name 2', { exact: true }).fill('X-Mailer');
  await form.getByLabel('Value 2', { exact: true }).fill('Outlook 16');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(row).toContainText('With Reply-To, X-Mailer');

  await change();
  await expect(form.getByLabel('Value 1', { exact: true })).toHaveValue('help@acme.com');
  await form.getByRole('button', { name: 'Remove header 1' }).click();
  await expect(form.getByLabel('Name 1', { exact: true })).toHaveValue('X-Mailer');
  await form.getByLabel('Value 1', { exact: true }).fill('Thunderbird');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(row).toContainText('With X-Mailer');
  const [sender] = await api(page, 'GET', `/api/v1/companies/${company.id}/senders`);
  expect(sender.headers).toEqual([{ name: 'X-Mailer', value: 'Thunderbird' }]);
});

test('a viewer sees senders and cannot change them', async ({ page, newPage }) => {
  const { company, operator, viewer } = await newAccounts(newPage);
  const other = await newPage();
  await login(other, operator.username, operator.password);
  await api(other, 'POST', `/api/v1/companies/${company.id}/senders`, { name: 'Relay', host: 'mail.acme.com', from_address: 'desk@acme.com' });
  await login(page, viewer.username, viewer.password);
  await page.goto(`/companies/${company.id}/senders`);
  await expect(page.getByRole('row').filter({ hasText: 'Relay' })).toContainText('desk@acme.com');
  await expect(page.getByRole('button', { name: /New sender|More about/ })).toHaveCount(0);
});
