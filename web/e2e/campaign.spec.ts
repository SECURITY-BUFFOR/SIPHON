import { another, button, line, linkIn, part, PATIENT, ready, row, save, start, state, stocked } from './campaigns';
import { api, checkPhone, day, engagementState, expect, largeWindow, login, mailServer, newAccounts, newUser, pick, quietAgent, running, unique, slowDelete } from './helpers';
import { newAddress, test, world } from './machine';

// This browser does not know who signed the certificates here.
test.use({ ignoreHTTPSErrors: true });

test('a campaign from an empty engagement to its first emails', async ({ page, newPage, machine }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  await login(page, company.people[0].username, company.people[0].password);
  const engagement = await running(page, company);
  await stocked(page, admin, company, mail, ['anna@acme.com', 'ewa@acme.com', 'jan@acme.de']);
  await newAddress(page, engagement, agent.id);

  await page.goto(engagement);
  const campaigns = part(page, 'Campaigns');
  await expect(campaigns.getByText(/^No campaign yet\./)).toBeVisible();
  await campaigns.getByRole('button', { name: 'New campaign' }).click();
  await pick(page.getByRole('combobox', { name: 'Scenario' }), 'Remote work');
  await page.getByRole('dialog').getByLabel('Name').fill('Remote work check');
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Create' }).click();
  await expect(page.getByRole('heading', { name: 'Remote work check' })).toBeVisible();
  await expect(state(page)).toHaveText('Not started');
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' })).toContainText('Staff test');
  await expect(button(page, 'Start')).toBeDisabled();
  await checkPhone(page);

  // What is missing leads to where it is chosen.
  await line(page, /asks a password for/).getByRole('button', { name: 'Choose' }).click();
  await pick(page.getByRole('combobox', { name: 'Service' }), 'Company VPN');
  await save(page);
  await expect(line(page, /asks a password for/)).toHaveCount(0);
  await line(page, 'Choose a list with people.').getByRole('button', { name: 'Choose' }).click();
  await page.getByLabel('All staff').check();
  await checkPhone(page);
  await save(page);
  await expect(row(page, 'People')).toContainText('All staff');
  const outside = line(page, '1 person has an address at acme.de, which the engagement does not cover.');
  await checkPhone(page);
  await outside.getByRole('button', { name: 'Leave them out' }).click();
  await expect(outside).toHaveCount(0);
  await expect(line(page, '2 people from 1 list, 1 is left out.')).toContainText('Ready');
  await line(page, 'Choose from where it is sent.').getByRole('button', { name: 'Choose' }).click();
  await pick(page.getByRole('combobox', { name: 'Sender' }), 'Relay');
  await save(page);
  await expect(line(page, /accepts the sign-in/)).toContainText('Ready');
  await expect(row(page, 'Sent from')).toContainText('hr@acme-portal.example');
  await line(page, 'Choose the web address where the pages are.').getByRole('button', { name: 'Choose' }).click();
  await pick(page.getByRole('combobox', { name: 'Web address' }), /^https:\/\/localhost:\d+/);
  await save(page);
  // Its certificate, its agent and the way to it are looked at without being asked.
  await expect(part(page, 'Ready to start')).toContainText('leads to the agent', PATIENT);
  await expect(row(page, 'Web address')).toContainText(agent.name);
  await expect(row(page, 'Schedule')).toContainText('Right after the start, over 1 day');
  await button(page, 'Change Schedule').click();
  await page.getByRole('dialog').getByLabel('Days for all emails').fill('0');
  await save(page);
  await expect(row(page, 'Schedule')).toContainText('as fast as the sender may');
  await checkPhone(page);

  // A test email goes only to whoever asks for it.
  await button(page, 'Send me a test').click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Send me the email' }).click();
  await expect(dialog.getByText('Sent to jan@tester.example. Its link opens the pages.')).toBeVisible();
  await checkPhone(page);
  const [second] = await Promise.all([page.waitForEvent('popup'), dialog.getByRole('link', { name: 'Open the pages' }).click()]);
  await expect(second.getByRole('heading').first()).toBeVisible();
  await second.close();
  await expect(dialog.getByText('Questionnaire opened')).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(part(page, 'Ready to start').getByText('Test email: sent and opened.')).toBeVisible();
  expect(mail.emails).toHaveLength(1);

  await button(page, 'Start').click();
  await expect(dialog.getByText('2 people from 1 list, 1 is left out.')).toBeVisible();
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Start' }).click();
  await expect(state(page)).toHaveText('Running');
  await expect(part(page, 'Ready to start')).toHaveCount(0);
  await expect(part(page, 'Sending')).toContainText('2 of 2', PATIENT);
  await checkPhone(page);
  expect(mail.emails).toHaveLength(3);
  const to = mail.emails.slice(1).map((email) => /^To: .*<(.*)>/m.exec(email)?.[1]);
  expect(to.sort()).toEqual(['anna@acme.com', 'ewa@acme.com']);
  // Nobody can put other people in its place any more.
  await expect(button(page, 'Change People')).toHaveCount(0);
  await expect(button(page, 'Change Sent from')).toBeVisible();

  await page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('link', { name: 'Staff test' }).click();
  const listed = campaigns.getByRole('row').filter({ hasText: 'Remote work check' });
  await expect(listed).toContainText('Running');
  await expect(listed).toContainText('2 of 2');
  await checkPhone(page);
  mail.close();
});

test('a page is corrected while the campaign runs, then it is paused, continued and ended', async ({ page, newPage, machine }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const { url } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com']);
  await page.goto(url);
  await expect(button(page, 'Start')).toBeEnabled(PATIENT);
  await button(page, 'Start').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Start' }).click();
  await expect(part(page, 'Sending')).toContainText('1 of 1', PATIENT);
  const visitor = await newPage();
  const link = linkIn(mail.emails[0]);
  await visitor.goto(link);
  const old = await visitor.getByRole('heading').first().innerText();

  await row(page, 'Pages and email').getByRole('link', { name: 'Edit' }).click();
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' })).toContainText('Remote work');
  await expect(page.getByText('People get what you save here right away.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'More about this scenario' })).toHaveCount(0);
  await checkPhone(page);
  await largeWindow(page);
  await page.getByTestId('page-name').first().click();
  const frame = page.frameLocator('iframe[title="The page as people see it"]');
  await expect(async () => {
    await frame.getByRole('heading').first().click();
    await page.getByLabel('Text', { exact: true }).fill(`Corrected by ${company.name}`, { timeout: 1000 });
  }).toPass();
  await page.getByLabel('Text', { exact: true }).press('Tab');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('button', { name: 'Save' })).toBeDisabled();
  await expect
    .poll(async () => {
      await visitor.goto(link);
      return visitor.getByRole('heading').first().innerText();
    })
    .toBe(`Corrected by ${company.name}`);

  // What people saw before stays, with its dates.
  await page.goto(url);
  const versions = part(page, 'Earlier versions');
  await versions.getByRole('button', { name: 'Show 1 that lasted less than a minute' }).click();
  await versions.getByRole('link', { name: 'Version 1' }).click();
  await expect(page.getByRole('heading', { name: 'Version 1' })).toBeVisible();
  // It takes the whole place of the page.
  await expect.poll(async () => (await page.locator('iframe').boundingBox())?.width).toBeGreaterThan(900);
  await expect(page.frameLocator('iframe[title="The email as people see it"]').getByText('Hello Anna')).toBeVisible();
  await checkPhone(page);
  await page.getByRole('group', { name: 'Part' }).getByRole('button', { name: 'Questionnaire' }).click();
  await expect(frame.getByRole('heading').first()).toHaveText(old);
  await page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('link', { name: 'Remote work' }).click();

  await button(page, 'Pause sending').click();
  await expect(state(page)).toHaveText('Paused');
  await expect(part(page, 'No emails go out')).toContainText('Its pages stay open.');
  await checkPhone(page);
  await button(page, 'Continue').click();
  await expect(state(page)).toHaveText('Running');
  await button(page, 'Finish campaign').click();
  await expect(page.getByRole('dialog').getByText(/There is no way back/)).toBeVisible();
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Finish campaign' }).click();
  await expect(state(page)).toHaveText('Ended');
  await expect(button(page, /^(Start|Pause sending|Continue|Finish campaign|Send me a test)$/)).toHaveCount(0);
  await expect.poll(async () => (await visitor.request.get(link)).status()).toBe(404);

  // Its pages can be read and not changed.
  await row(page, 'Pages and email').getByRole('link', { name: 'Open' }).click();
  await expect(page.getByTestId('page-name').first()).toBeVisible();
  await expect(page.getByRole('button', { name: 'Add page' })).toHaveCount(0);

  // It proved itself, so others get it, without the name of this client.
  await api(admin, 'PATCH', `/api/v1/users/${company.people[0].id}`, { is_library_editor: true });
  await page.goto(url);
  await page.getByRole('button', { name: 'More about this campaign' }).click();
  await page.getByRole('menuitem', { name: 'Save to the library' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('list', { name: 'What names the client' })).toContainText(`“${company.name}” once in the page`);
  await dialog.getByLabel('Name', { exact: true }).fill(unique('Proven'));
  await dialog.getByLabel(/^Put/).check();
  await dialog.getByLabel(/^I have looked/).check();
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' })).toContainText('Library');
  const entry = `/api/v1${new URL(page.url()).pathname}`;
  const { stages } = await api(page, 'GET', entry);
  const parts = [entry, `${entry}/email`, ...stages.map((s: { id: string }) => `${entry}/stages/${s.id}`)];
  const texts = await Promise.all(parts.map((part) => api(page, 'GET', part)));
  expect(JSON.stringify(texts)).toContain('Corrected by {{ company.name }}');
  expect(JSON.stringify(texts)).not.toContain(company.name);
  mail.close();
});

test('the campaigns of a stopped engagement are finished without resuming it', async ({ page, newPage, machine }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const { url, engagement, made } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com']);
  await start(page, url, mail, 1);
  const second = await another(page, engagement, company, agent.id, made);
  await api(page, 'PATCH', `/api/v1${second}`, { name: 'Payroll portal' });
  await start(page, second, mail, 2);
  const draft = await another(page, engagement, company, agent.id, made);
  await api(page, 'PATCH', `/api/v1${draft}`, { name: 'Not yet' });

  await page.goto(engagement);
  const line = (name: string) => part(page, 'Campaigns').getByRole('row').filter({ hasText: name });
  const finish = (name: string) => line(name).getByRole('button', { name: 'Finish campaign' });
  // One that runs is finished on its own page.
  await expect(line('Remote work')).toContainText('Running');
  await expect(finish('Remote work')).toHaveCount(0);
  await page.getByRole('button', { name: 'Stop everything' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Stop', exact: true }).click();
  await expect(line('Remote work')).toContainText('Paused');
  await expect(finish('Not yet')).toHaveCount(0);
  await checkPhone(page);
  await finish('Remote work').click();
  await expect(page.getByRole('dialog')).toContainText('“Remote work”');
  await expect(page.getByRole('dialog')).toContainText('There is no way back');
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Finish campaign' }).click();
  await expect(line('Remote work')).toContainText('Ended');
  await expect(finish('Remote work')).toHaveCount(0);
  // Whoever only looks cannot.
  const viewer = await newUser(admin);
  await api(admin, 'PUT', `/api/v1/companies/${company.id}/members/${viewer.id}`, { roles: ['viewer'] });
  const other = await newPage();
  await login(other, viewer.username, viewer.password);
  await other.goto(engagement);
  await expect(part(other, 'Campaigns').getByRole('row').filter({ hasText: 'Payroll portal' })).toContainText('Paused');
  await expect(other.getByRole('button', { name: 'Finish campaign' })).toHaveCount(0);
  // Nobody was led away, and the other one still waits.
  await expect(page).toHaveURL(new RegExp(`${engagement}$`));
  await expect(line('Payroll portal')).toContainText('Paused');

  // Its own page says that this is possible, too.
  await page.goto(second);
  await expect(part(page, 'No emails go out')).toContainText('Resume it, or finish this campaign.');
  await button(page, 'Finish campaign').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Finish campaign' }).click();
  await expect(state(page)).toHaveText('Ended');
  await expect(page.getByRole('button', { name: 'Save results' })).toBeVisible();
});

test('an email that nobody takes is sent again', async ({ page, newPage, machine }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  mail.unknown.add('ewa@acme.com');
  const { admin, agent, company } = await world(newPage, machine);
  const { url } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com', 'ewa@acme.com']);
  await page.goto(url);
  await expect(button(page, 'Start')).toBeEnabled(PATIENT);
  await button(page, 'Start').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Start' }).click();
  await expect(part(page, 'Sending')).toContainText('1 of 2', PATIENT);
  const problem = part(page, 'Not delivered').getByRole('row').filter({ hasText: 'ewa@acme.com' });
  await expect(problem).toContainText('550 No such mailbox');
  await checkPhone(page);
  // On a phone nothing of it is cut off.
  const desktop = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(async () => ((box) => box!.x + box!.width)(await problem.getByRole('button', { name: 'Send again' }).boundingBox())).toBeLessThan(380);
  await page.setViewportSize(desktop);
  mail.unknown.clear();
  await problem.getByRole('button', { name: 'Send again' }).click();
  await expect(part(page, 'Sending')).toContainText('2 of 2', PATIENT);
  await expect(part(page, 'Not delivered')).toHaveCount(0);
  mail.close();
});

test('schedule, links and name of a campaign', async ({ page, newPage }) => {
  const mail = await mailServer('Right-pass-1');
  const { admin, company } = await newAccounts(newPage);
  const agent = await quietAgent(admin);
  const { url } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com']);
  await slowDelete(page);
  await page.goto(url);
  const dialog = page.getByRole('dialog');
  await button(page, 'Change Schedule').click();
  await dialog.getByLabel('Day of the first email', { exact: true }).fill(day(3));
  await dialog.getByLabel('Time').fill('08:30');
  await dialog.getByLabel('Days for all emails').fill('2');
  await dialog.getByLabel('Only in working hours').check();
  await dialog.getByLabel('From', { exact: true }).fill('09:00');
  await dialog.getByLabel('Until').fill('08:00');
  await checkPhone(page);
  await save(page);
  await expect(dialog.getByText(/the earlier one first/)).toBeVisible();
  await dialog.getByLabel('Until').fill('16:00');
  await save(page);
  await expect(dialog).toHaveCount(0);
  await expect(row(page, 'Schedule')).toContainText('at 08:30, over 2 days');
  await expect(row(page, 'Schedule')).toContainText('Monday to Friday, 09:00 to 16:00, Europe/Warsaw');
  await button(page, 'Change Schedule').click();
  await dialog.getByLabel('Day of the first email', { exact: true }).fill('');
  await dialog.getByLabel('Only in working hours').uncheck();
  await save(page);
  await expect(row(page, 'Schedule')).toContainText('Right after the start, over 2 days');

  await expect(row(page, 'Links')).toContainText('Closed after the last page');
  await button(page, 'Change Links').click();
  await dialog.getByLabel(/^After the last page a link shows only that page/).uncheck();
  await dialog.getByLabel(/^Count who opens the email/).uncheck();
  await checkPhone(page);
  await save(page);
  await expect(row(page, 'Links')).toContainText('Open until the end');
  await expect(row(page, 'Links')).toContainText('Nobody learns who opened the email.');

  await button(page, 'More about this campaign').click();
  await page.getByRole('menuitem', { name: 'Rename' }).click();
  await dialog.getByLabel('Name').fill('Autumn check');
  await save(page);
  await expect(page.getByRole('heading', { name: 'Autumn check' })).toBeVisible();
  await button(page, 'More about this campaign').click();
  await page.getByRole('menuitem', { name: 'Delete' }).click();
  await dialog.getByRole('button', { name: 'Delete' }).click();
  await expect(part(page, 'Campaigns').getByText(/^No campaign yet\./)).toBeVisible();
  await expect(engagementState(page)).toHaveText('Running');
  mail.close();
});

test('what is chosen while SIPHON still checks is checked, too', async ({ page, newPage }) => {
  const mail = await mailServer('Right-pass-1');
  const { admin, company } = await newAccounts(newPage);
  const agent = await quietAgent(admin);
  const { url } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com']);
  const [sender] = await api(page, 'GET', `/api/v1/companies/${company.id}/senders`);
  const other = await api(page, 'POST', `/api/v1/companies/${company.id}/senders`, {
    name: 'Second', host: 'localhost', port: mail.port, encryption: 'none', username: '', from_name: 'IT', from_address: 'it@acme-support.com', per_minute: 30,
  });
  // The first answer comes late and says nothing about what was chosen meanwhile.
  let go = () => {};
  const chosen = new Promise<void>((done) => (go = done));
  let checks = 0;
  await page.route(`**/api/v1${url}/check`, async (route) => {
    if (checks++ > 0) return route.continue();
    await chosen;
    return route.fulfill({ json: await api(page, 'GET', `/api/v1${url}`) });
  });
  await page.goto(url);
  await expect.poll(() => checks).toBe(1);
  await expect(row(page, 'Sent from')).toContainText(sender.name);
  await row(page, 'Sent from').getByRole('button', { name: 'Change' }).click();
  const dialog = page.getByRole('dialog');
  await pick(dialog.getByRole('combobox', { name: 'Sender' }), other.name);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(row(page, 'Sent from')).toContainText('Second');
  go();
  await expect(page.getByText('“Second”:')).toBeVisible();
  await expect(page.getByText('is not checked yet')).toHaveCount(0);
  mail.close();
});

test('what holds a campaign up is said with what to do', async ({ page, newPage }) => {
  const mail = await mailServer('Right-pass-1');
  const { admin, company } = await newAccounts(newPage);
  const agent = await quietAgent(admin);
  const { url, engagement } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com']);
  const draft = await api(page, 'GET', `/api/v1${url}`);
  const counts = { planned: 7, on_its_way: 0, sent: 3, refused: 0, unclear: 1, next: '2026-01-05T09:00:00Z', last: '2026-01-06T09:00:00Z', waits: null };
  const started = { ...draft, checks: [], state: 'running', started_at: '2026-01-05T08:00:00Z', begins: '2026-01-05T08:00:00Z', people: 11, sending: counts, link_origin: draft.address.url, backup: 'made', version_since: '2026-01-05T08:00:00Z' };
  let shown: object = started;
  let problems: object[] = [];
  await page.route(`**/api/v1${url}`, (route) => route.fulfill({ json: shown }));
  await page.route(`**/api/v1${url}/problems`, (route) => route.fulfill({ json: problems }));
  const look = async (now: object) => {
    shown = { ...started, ...now };
    await page.goto(url);
  };

  await look({ sending: { ...counts, waits: 'The agent “Agent 1” is not connected.' } });
  await expect(part(page, 'Sending')).toContainText('The agent “Agent 1” is not connected.');
  await checkPhone(page);
  await look({ state: 'paused', paused: { since: '2026-01-05T10:00:00Z', why: 'sender', reason: 'The mail server refused the sign-in: 535 Wrong password' } });
  const notice = part(page, 'No emails go out');
  await expect(notice).toContainText('535 Wrong password');
  await expect(notice).toContainText('Continue when this is solved.');
  await checkPhone(page);
  await look({ state: 'paused', paused: { since: '2026-01-05T10:00:00Z', why: 'restored', reason: null } });
  await expect(notice).toContainText('SIPHON was restored from a backup.');
  await look({ state: 'paused', paused: { since: '2026-01-05T10:00:00Z', why: 'stopped', reason: null }, engagement: { ...draft.engagement, state: 'stopped' } });
  await expect(notice.getByRole('link', { name: 'Staff test' })).toHaveAttribute('href', engagement);
  await expect(button(page, 'Continue')).toHaveCount(0);
  await look({ backup: 'failed' });
  await expect(page.getByText(/The backup at the start failed\./)).toBeVisible();
  await look({ backup: 'off' });
  await expect(page.getByText(/There was no backup at the start/)).toBeVisible();
  await look({ state: 'waiting', begins: '2027-01-05T08:00:00Z' });
  await expect(state(page)).toHaveText('Waiting');

  // An email that may have arrived is sent again only by somebody who knows that.
  problems = [{ id: 'p1', email: 'ewa@acme.com', first_name: 'Ewa', last_name: 'Nowak', sending: 'unclear', at: '2026-01-05T10:00:00Z', tries: 1, reason: 'The connection broke before the mail server answered.' }];
  let again = 0;
  await page.route('**/api/v1/participations/p1/send_again', (route) => (again++, route.fulfill({ json: { sending: 'planned' } })));
  await look({});
  const problem = part(page, 'Not delivered').getByRole('row').filter({ hasText: 'ewa@acme.com' });
  await expect(problem).toContainText('Unclear');
  await problem.getByRole('button', { name: 'Send again' }).click();
  await expect(page.getByRole('dialog')).toContainText('may get it twice');
  expect(again).toBe(0);
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Send again' }).click();
  await expect.poll(() => again).toBe(1);
  mail.close();
});

test('a viewer sees campaigns and changes nothing', async ({ page, newPage }) => {
  const mail = await mailServer('Right-pass-1');
  const { admin, company, viewer } = await newAccounts(newPage);
  const agent = await quietAgent(admin);
  const operator = await newPage();
  const { url, engagement } = await ready(operator, admin, company, agent.id, mail, ['anna@acme.com']);
  await login(page, viewer.username, viewer.password);
  await page.goto(engagement);
  await expect(button(page, 'New campaign')).toHaveCount(0);
  await part(page, 'Campaigns').getByRole('link', { name: 'Remote work' }).click();
  await expect(page).toHaveURL(new RegExp(`${url}$`));
  await expect(page.locator('.v-navigation-drawer').getByRole('link', { name: 'Companies' })).toHaveClass(/v-list-item--active/);
  await expect(line(page, /is not connected/)).toBeVisible();
  await expect(row(page, 'Sent from')).toContainText('hr@acme-portal.example');
  await expect(page.getByRole('main').getByRole('button', { name: /Start|Choose|Change|Check again|Send me a test|More about/ })).toHaveCount(0);
  await checkPhone(page);
  mail.close();
});
