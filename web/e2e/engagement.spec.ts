import { api, checkPhone, choose, day, enableAdmin, engagementState as state, expect, login, newAccounts, newCompany, pdf, quietAgent, running, test, slowDelete } from './helpers';

test('an operator changes the engagement header, takes it off and puts it back', async ({ page, newPage }) => {
  const { company, operator, viewer } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const engagement = await running(page, company);
  await page.goto(engagement);
  await expect(page.getByText(/^X-Engagement: [0-9a-f]{32}$/)).toBeVisible();
  const open = () => page.getByRole('button', { name: 'Change header' }).click();
  const form = page.getByRole('dialog');
  await open();
  await form.getByLabel('Name', { exact: true }).fill('X Test');
  await form.getByLabel('Value', { exact: true }).fill('acme 2026');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(form.getByText('Use only letters, digits and - in the name, as in X-Mailer.')).toBeVisible();
  await checkPhone(page);
  await form.getByLabel('Name', { exact: true }).fill('X-Phish-Test');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('X-Phish-Test: acme 2026', { exact: true })).toBeVisible();

  await open();
  await form.getByLabel('Every email carries this header').uncheck();
  await expect(form.getByText(/can no longer recognise these emails/)).toBeVisible();
  await expect(form.getByLabel('Name', { exact: true })).toHaveCount(0);
  await checkPhone(page);
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('The client cannot recognise the emails by a header.')).toBeVisible();
  await checkPhone(page);

  await open();
  await form.getByLabel('Every email carries this header').check();
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/^X-Engagement: [0-9a-f]{32}$/)).toBeVisible();

  const other = await newPage();
  await login(other, viewer.username, viewer.password);
  await other.goto(engagement);
  await expect(other.getByText(/^X-Engagement: /)).toBeVisible();
  await expect(other.getByRole('button', { name: 'Change header' })).toHaveCount(0);
});

test('an engagement from the first name to the kill switch', async ({ page, newPage }) => {
  const admin = await newPage();
  await login(admin);
  await enableAdmin(admin);
  const company = await newCompany(admin, ['operator']);
  const [operator] = company.people;

  await login(page, operator.username, operator.password);
  await page.goto(`/companies/${company.id}/engagements`);
  await page.getByRole('button', { name: 'New engagement' }).click();
  await page.getByLabel('Name', { exact: true }).fill('Staff test Q1');
  await page.getByRole('button', { name: 'Create' }).click();
  await expect(page.getByRole('heading', { name: 'Staff test Q1' })).toBeVisible();
  await expect(state(page)).toHaveText('Not ready');
  const missing = page.getByRole('region', { name: /missing/ });
  await expect(missing.getByRole('listitem')).toHaveCount(5);
  await checkPhone(page);

  await missing.getByRole('button', { name: 'Domains' }).click();
  await page.getByLabel('Domains').fill('jan@acme.com');
  await page.getByLabel('First day').fill(day(-2));
  await page.getByLabel('Last day').fill(day(30));
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('jan@acme.com: Enter only the part after the @.')).toBeVisible();
  await page.getByLabel('Domains').fill('@Acme.COM, mail.acme.com');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(missing.getByRole('listitem')).toHaveCount(3);
  await expect(page.getByText('acme.com', { exact: true })).toBeVisible();

  await missing.getByRole('button', { name: 'Emergency contact' }).click();
  await page.getByLabel('Approved by').fill('Anna Kowalska');
  await page.getByLabel('Role').fill('CISO');
  await page.getByLabel('Email or phone').fill('anna@acme.com');
  await page.getByLabel('Emergency contact').fill('Service desk');
  await page.getByLabel('Emergency phone').fill('+48 22 555 01 00');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(missing.getByRole('listitem')).toHaveCount(1);

  await page.getByLabel('Signed authorization').setInputFiles(pdf('Zgoda – ąę.pdf'));
  await expect(state(page)).toHaveText('Running');
  await expect(missing).toHaveCount(0);
  const file = page.getByRole('row').filter({ hasText: 'Zgoda – ąę.pdf' });
  await expect(file.getByText('covers the scope')).toBeVisible();
  const [download] = await Promise.all([page.waitForEvent('download'), file.getByRole('link').click()]);
  expect(download.suggestedFilename()).toBe('Zgoda – ąę.pdf');
  await checkPhone(page);

  // A wider scope needs a new signature.
  await page.getByRole('button', { name: 'Change scope' }).click();
  await page.getByLabel('Domains').fill('acme.com\nmail.acme.com\nacme.pl');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/The client must approve a wider scope/)).toBeVisible();
  await page.getByLabel('New signed file', { exact: true }).setInputFiles(pdf('Annex.pdf'));
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('acme.pl', { exact: true })).toBeVisible();
  await expect(page.getByRole('row').filter({ hasText: 'Annex.pdf' }).getByText('covers the scope')).toBeVisible();
  await expect(file.getByText('covers the scope')).toHaveCount(0);

  await page.getByRole('button', { name: 'Stop everything' }).click();
  await page.getByLabel('Reason').fill('Service desk is overloaded');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Stop', exact: true }).click();
  await expect(state(page)).toHaveText('Stopped');
  await expect(page.getByText(`Stopped by ${operator.username}`)).toBeVisible();
  await expect(page.getByText('Service desk is overloaded')).toBeVisible();
  await checkPhone(page);

  const resume = page.getByRole('dialog').getByRole('button', { name: 'Resume' });
  await page.getByRole('button', { name: 'Resume' }).click();
  await resume.click();
  await expect(page.getByText('Say why it can go on.')).toBeVisible();
  await page.getByLabel('Reason').fill('Agreed with the client');
  await resume.click();
  await expect(state(page)).toHaveText('Running');

  await page.goto('/companies');
  await expect(page.getByRole('row').filter({ hasText: company.name }).getByText('1 running')).toBeVisible();
  await page.goto(`/companies/${company.id}/engagements`);
  await expect(page.getByRole('row').filter({ hasText: 'Staff test Q1' }).getByText('Running')).toBeVisible();
  await checkPhone(page);
});

test('a wrong signed file is replaced, and the days have a time zone of their own', async ({ page, newPage }) => {
  const admin = await newPage();
  await login(admin);
  await enableAdmin(admin);
  const company = await newCompany(admin, ['operator']);
  await login(page, company.people[0].username, company.people[0].password);
  await page.goto(await running(page, company));
  const row = (name: string) => page.getByRole('row').filter({ hasText: name });
  await expect(row('Signed.pdf').getByText('covers the scope')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Use for the scope' })).toHaveCount(0);
  await page.getByLabel('Signed authorization').setInputFiles(pdf('Right.pdf'));
  await row('Right.pdf').getByRole('button', { name: 'Use for the scope' }).click();
  await expect(row('Right.pdf').getByText('covers the scope')).toBeVisible();
  await expect(row('Signed.pdf').getByText('covers the scope')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Use for the scope' })).toHaveCount(0);
  await checkPhone(page);

  // The wrong one goes. The last one can go, too, but then nothing can start.
  const removes = async (name: string, says: string) => {
    await row(name).getByRole('button', { name: `Remove ${name}` }).click();
    await expect(page.getByRole('dialog')).toContainText(says);
    await checkPhone(page);
    await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
    await expect(row(name)).toHaveCount(0);
  };
  await removes('Signed.pdf', 'Its name stays in the audit log.');
  await expect(state(page)).toHaveText('Running');
  await removes('Right.pdf', 'No campaign can start until another file covers it.');
  await expect(state(page)).toHaveText('Not ready');
  await expect(page.getByRole('region', { name: /missing before a campaign can start/ })).toContainText('Signed authorization');
  await page.getByLabel('Signed authorization').setInputFiles(pdf('Newest.pdf'));
  await expect(row('Newest.pdf').getByText('covers the scope')).toBeVisible();
  await expect(state(page)).toHaveText('Running');

  await page.getByRole('button', { name: 'Change scope' }).click();
  await choose(page, 'Time zone', 'America/Los_Angeles');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/The client must approve a wider scope/)).toBeVisible();
});

test('an operator says from where people can open the pages', async ({ page, newPage }) => {
  const { company, operator, viewer } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const address = await running(page, company);
  await page.goto(address);
  const card = page.getByRole('region', { name: 'Who can open the pages' });
  await expect(card).toContainText('Everybody with a link');
  await expect(card.getByLabel('Try an address')).toHaveCount(0);
  await card.getByRole('button', { name: 'Change visitors' }).click();
  await page.getByLabel('Networks').fill('192.0.2.77/24\nacme.com');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/^acme\.com: This is not a network\./)).toBeVisible();
  await page.getByLabel('Networks').fill('192.0.2.77/24, 2001:db8::/32');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(card).toContainText('192.0.2.0/24');
  await expect(card).toContainText('2001:db8::/32');
  await expect(card).not.toContainText('Everybody with a link');
  await checkPhone(page);

  const tried = card.getByLabel('Try an address');
  for (const [ip, answer] of [['192.0.2.9', 'People at 192.0.2.9 can open the pages.'], ['198.51.100.1', 'People at 198.51.100.1 cannot open the pages.']]) {
    await tried.fill(ip);
    await card.getByRole('button', { name: 'Try', exact: true }).click();
    await expect(card.getByRole('status')).toHaveText(answer);
  }
  await tried.fill('acme.com');
  await tried.press('Enter');
  await expect(card.getByText('Enter one address, such as 192.0.2.10.')).toBeVisible();
  await expect(card.getByRole('status')).toBeEmpty();
  await checkPhone(page);

  const other = await newPage();
  await login(other, viewer.username, viewer.password);
  await other.goto(address);
  const seen = other.getByRole('region', { name: 'Who can open the pages' });
  await expect(seen).toContainText('192.0.2.0/24');
  await expect(seen.getByRole('button', { name: 'Change visitors' })).toHaveCount(0);

  await card.getByRole('button', { name: 'Change visitors' }).click();
  await page.getByLabel('Networks').fill('');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(card).toContainText('Everybody with a link');
});

test('an engagement can be only for some countries', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await page.goto(await running(page, company));
  const card = page.getByRole('region', { name: 'Who can open the pages' });
  await card.getByRole('button', { name: 'Change visitors' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('link', { name: 'IP Geolocation by DB-IP' })).toHaveAttribute('href', 'https://db-ip.com');
  for (const name of ['Poland', 'Czechia']) await choose(page, 'Countries', name);
  await page.keyboard.press('Escape');
  await checkPhone(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(card).toContainText('Poland');
  await expect(card).toContainText('Czechia');
  await expect(card.getByRole('link', { name: 'IP Geolocation by DB-IP' })).toBeVisible();
  for (const [ip, answer] of [['194.204.159.1', 'People at 194.204.159.1 (Poland) can open the pages.'], ['193.0.6.139', 'People at 193.0.6.139 (Netherlands) cannot open the pages.'], ['10.0.0.1', 'People at 10.0.0.1 cannot open the pages.']]) {
    await card.getByLabel('Try an address').fill(ip);
    await card.getByRole('button', { name: 'Try', exact: true }).click();
    await expect(card.getByRole('status')).toHaveText(answer);
  }
  await checkPhone(page);
});

test('a viewer can stop an engagement and change nothing else', async ({ page, newPage }) => {
  const admin = await newPage();
  await login(admin);
  await enableAdmin(admin);
  const company = await newCompany(admin, ['operator'], ['viewer']);
  const operator = await newPage();
  await login(operator, company.people[0].username, company.people[0].password);
  const address = await running(operator, company);

  await login(page, company.people[1].username, company.people[1].password);
  await page.goto(`/companies/${company.id}/engagements`);
  await page.getByRole('link', { name: 'Staff test' }).click();
  await expect(page).toHaveURL(new RegExp(`${address}$`));
  await expect(state(page)).toHaveText('Running');
  await expect(page.getByRole('button', { name: /Change|Upload/ })).toHaveCount(0);
  await page.getByRole('button', { name: 'Stop everything' }).click();
  await page.getByRole('button', { name: 'Stop', exact: true }).click();
  await expect(state(page)).toHaveText('Stopped');
  await expect(page.getByRole('button', { name: 'Resume' })).toHaveCount(0);
});

test('only an administrator deletes an engagement, by typing its name', async ({ page, newPage }) => {
  await login(page);
  await enableAdmin(page);
  const company = await newCompany(page, ['operator']);
  const operator = await newPage();
  await login(operator, company.people[0].username, company.people[0].password);
  const address = await running(operator, company);
  await operator.goto(address);
  await expect(state(operator)).toBeVisible();
  await expect(operator.getByRole('button', { name: 'Delete engagement' })).toHaveCount(0);

  await slowDelete(page);
  await page.goto(address);
  await page.getByRole('button', { name: 'Delete engagement' }).click();
  const confirm = page.getByRole('button', { name: 'Delete', exact: true });
  await expect(confirm).toBeDisabled();
  const typed = page.getByLabel(/^Type .* to confirm$/);
  await typed.fill('Staff test');
  // Whoever thinks better of it has to type it again.
  await page.getByRole('button', { name: 'Cancel' }).click();
  await page.getByRole('button', { name: 'Delete engagement' }).click();
  await expect(typed).toHaveValue('');
  await expect(confirm).toBeDisabled();
  await typed.fill('Staff test');
  await confirm.click();
  await expect(page).toHaveURL(new RegExp(`/companies/${company.id}/engagements$`));
  await expect(page.getByText('No engagements yet.')).toBeVisible();
});

test('a web address keeps its port when somebody only looks at it', async ({ page, newPage }) => {
  const { admin, company, operator } = await newAccounts(newPage);
  const agent = await quietAgent(admin);
  await login(page, operator.username, operator.password);
  const engagement = await running(page, company);
  await api(page, 'POST', `/api/v1${engagement}/addresses`, { agent: agent.id, host: 'portal.example.com', port: 443, https: false });
  await page.goto(engagement);
  const dialog = page.getByRole('dialog');
  const port = dialog.getByLabel('Port');
  const https = dialog.getByLabel('HTTPS');
  await page.getByRole('row').filter({ hasText: 'portal.example.com' }).getByRole('button', { name: 'Change' }).click();
  await expect(https).not.toBeChecked();
  await expect(dialog.getByRole('combobox', { name: 'Agent' })).toHaveValue(new RegExp(agent.name));
  await expect(port).toHaveValue('443');
  await dialog.getByRole('button', { name: 'Cancel' }).click();

  // The usual port goes with the switch, and one that somebody chose stays.
  await page.getByRole('button', { name: 'Add address' }).click();
  await expect(port).toHaveValue('443');
  await https.uncheck();
  await expect(port).toHaveValue('80');
  await https.check();
  await expect(port).toHaveValue('443');
  await port.fill('8443');
  await https.uncheck();
  await expect(port).toHaveValue('8443');
});
