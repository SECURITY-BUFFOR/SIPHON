import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import type { FrameLocator, Page } from '@playwright/test';
import { Axiom, FIELDS, KEY, Refusal, type Data, type Field } from './axiom';
import { answer, linkIn, PATIENT, part, ready, signIn, start } from './campaigns';
import { api, checkPhone, enableAdmin, expect, login, mailServer, newAccounts, type Account } from './helpers';
import { test, world } from './machine';

// This browser does not know who signed the certificates here.
test.use({ ignoreHTTPSErrors: true });

// ---- templates and fields, without a page ----

const values = {
  company: { text: 'Acme | Sons', markdown: 'Acme \\| Sons' },
  service: { text: 'VPN', markdown: 'VPN' },
  people: { text: '3', markdown: '3' },
  share: { text: '%people%', markdown: '%people%' },
  table: { text: null, markdown: '| A |\n| --- |\n| 1 |' },
};
const plugin = () => import('../../crates/siphon-core/src/axiom/plugin/static/findings.js' as string);
const line = (id: string, label: string): Field => ({ id, type: 'string', label });
const without = (...ids: string[]) => FIELDS.filter((f) => !ids.includes(f.id));

test('placeholders in a template are filled in once', async () => {
  const { fill } = await plugin();
  const { data, left } = fill(
    {
      title: '%service% at %company%: 50% of all, %table%',
      cvss: 'n/a',
      description: '%people% of %company%, %share%, 5 % %nobody% 100%.\n\n%table%',
      affected_components: ['%service%', '%company%'],
      retest_status: null,
    },
    values,
    FIELDS,
  );
  expect(data).toEqual({
    title: 'VPN at Acme | Sons: 50% of all, %table%',
    cvss: 'n/a',
    description: '3 of Acme \\| Sons, %people%, 5 % %nobody% 100%.\n\n| A |\n| --- |\n| 1 |',
    affected_components: ['VPN', 'Acme | Sons'],
    retest_status: null,
  });
  // A table has no room in a line, and nobody knows %nobody%.
  expect(left).toEqual(['%table%', '%nobody%']);
});

test('placeholders are filled in at any depth', async () => {
  const { fill } = await plugin();
  const fields: Field[] = [
    { id: 'box', type: 'object', label: 'Box', properties: [{ id: 'long', type: 'markdown', label: 'Long' }, { id: 'short', type: 'string', label: 'Short' }] },
    { id: 'steps', type: 'list', label: 'Steps', items: { type: 'object', properties: [{ id: 'what', type: 'markdown', label: 'What' }] } },
  ];
  const { data, left } = fill({ box: { long: '%company%', short: '%company%', size: 3 }, steps: [{ what: '%company%: %nobody%', done: true }, null] }, values, fields);
  expect(data).toEqual({ box: { long: 'Acme \\| Sons', short: 'Acme | Sons', size: 3 }, steps: [{ what: 'Acme \\| Sons: %nobody%', done: true }, null] });
  expect(left).toEqual(['%nobody%']);
});

test('a design without some of the fields loses nothing', async () => {
  const { fit } = await plugin();
  const all = {
    title: 'T',
    summary: 'S',
    description: 'D',
    impact: 'I',
    recommendation: 'R',
    short_recommendation: 'Short',
    affected_components: ['{ {x', 'b*'],
    references: ['https://example.org/a_b'],
  };
  expect(fit(all, FIELDS)).toEqual({ data: all, lost: [] });
  const less = fit(all, without('impact', 'affected_components', 'references', 'short_recommendation'));
  expect(less.data.description).toBe(
    'D\n\n**Impact**\n\nI\n\n**Affected components**\n\n- \\{ \\{x\n- b\\*\n\n**References**\n\n- <https://example.org/a_b>',
  );
  expect(less.lost).toEqual([]);
  expect(Object.keys(less.data).sort()).toEqual(['description', 'recommendation', 'summary', 'title']);
  // A short recommendation counts only when there is no long one.
  const short = fit({ ...all, recommendation: '' }, without('recommendation', 'short_recommendation'));
  expect(short.data.description).toBe('D\n\n**Recommendation**\n\nShort');

  // Fields of another kind.
  const other: Field[] = [
    { id: 'title', type: 'string', label: 'Title' },
    { id: 'findings_text', type: 'markdown', label: 'Text' },
    { id: 'affected_components', type: 'string', label: 'Where' },
    { id: 'references', type: 'markdown', label: 'Links' },
    { id: 'summary', type: 'number', label: 'Summary' },
  ];
  const { data, lost } = fit(all, other);
  expect(data.affected_components).toBe('{ {x, b*');
  expect(data.references).toBe('- <https://example.org/a_b>');
  expect(data.findings_text).toBe('D\n\n**Summary**\n\nS\n\n**Impact**\n\nI\n\n**Recommendation**\n\nR');
  expect(data).not.toHaveProperty('summary');
  expect(lost).toEqual([]);
  // Nowhere to put a longer text.
  expect(fit(all, [FIELDS[0]])).toEqual({ data: { title: 'T' }, lost: ['Summary', 'Description', 'Impact', 'Recommendation', 'Affected components', 'References'] });
});

test('templates in the language of the project come first', async () => {
  const { templatesFor } = await plugin();
  const translation = (language: string, title: string, is_main = false) => ({ language, is_main, data: { title } });
  const all = [
    { id: 'a', tags: ['siphon:service'], translations: [{ language: 'en-US', is_main: true, data: { title: 'A', impact: 'I' } }] },
    { id: 'b', tags: ['x', 'siphon:service'], translations: [translation('en-US', 'B', true), translation('de-DE', 'B de')] },
    { id: 'c', tags: ['siphon:clicked'], translations: [translation('de-DE', 'C', true)] },
  ];
  const found = (tag: string, language: string) => templatesFor(all, tag, language).map((t: { id: string; data: { title: string } }) => [t.id, t.data.title]);
  expect(found('siphon:service', 'de-DE')).toEqual([['b', 'B de'], ['a', 'A']]);
  expect(found('siphon:service', 'en-US')).toEqual([['a', 'A'], ['b', 'B']]);
  expect(found('siphon:codes', 'en-US')).toEqual([]);
});

test('numbers go into the fields that a design has for them', async () => {
  const { numbersFor, isBlank, isSame } = await import('../../crates/siphon-core/src/axiom/plugin/static/numbers.js' as string);
  const numbers = {
    siphon_people: { sent: 5, clicked: 3, reported: null },
    siphon_campaigns: [{ name: 'A *b*', started: '2026-12-01', sent: 5, first_password: '11 minutes' }],
    siphon_services: [{ name: 'VPN', gave: 1 }],
  };
  const number = (id: string): Field => ({ id, type: 'number', label: id });
  const campaign = [{ id: 'name', type: 'markdown', label: 'Name' }, { id: 'started', type: 'date', label: 'Day' }, { id: 'sent', type: 'string', label: 'Sent' }, number('nothing'), number('first_password')];
  const sections = [
    { id: 'results', label: 'Results', fields: [{ id: 'siphon_people', type: 'object', label: 'People', properties: [number('sent'), number('reported')] }, line('text', 'Text')] },
    { id: 'more', label: 'More', fields: [{ id: 'siphon_campaigns', type: 'list', label: 'Campaigns', items: { type: 'object', properties: campaign } }] },
    // Fields of another kind stay as they are, and so do those that SIPHON does not know.
    { id: 'wrong', label: 'Wrong', fields: [number('siphon_services'), number('siphon_other')] },
  ];
  expect(numbersFor(numbers, sections)).toEqual([
    { id: 'results', data: { siphon_people: { sent: 5, reported: null } } },
    { id: 'more', data: { siphon_campaigns: [{ name: 'A \\*b\\*', started: '2026-12-01', sent: '5' }] } },
  ]);
  expect(numbersFor(numbers, [{ id: 'x', label: 'X', fields: [line('title', 'Title')] }])).toEqual([]);
  for (const blank of [null, undefined, '', [], {}, { sent: null, name: '' }, [{ sent: null }]]) expect(isBlank(blank)).toBe(true);
  for (const value of [0, 'a', [{ sent: 0 }]]) expect(isBlank(value)).toBe(false);
  expect(isSame({ a: 1, b: [{ c: null }] }, { b: [{ c: null }], a: 1 })).toBe(true);
  expect(isSame({ a: 1 }, { a: 2 })).toBe(false);
  expect(isSame([1], [1, 2])).toBe(false);
});

test('screenshots stay when a scenario is imported again', async () => {
  const { keepOwn, numbersFor } = await import('../../crates/siphon-core/src/axiom/plugin/static/numbers.js' as string);
  const page = (name: string, more = {}) => ({ name, goes_on: true, ways: [], ...more });
  const scenario = (name: string, subject: string, pages: object[], more = {}) => ({ name, subject, pages, ...more });
  // Yes and no are kept as they are.
  const fields: Field[] = [{ id: 'siphon_scenarios', type: 'list', label: 'S', items: { type: 'object', properties: [line('name', 'Name'), { id: 'pages', type: 'list', label: 'P', items: { type: 'object', properties: [{ id: 'goes_on', type: 'boolean', label: 'On' }, { id: 'screenshot', type: 'markdown', label: 'Picture' }] } }] } }];
  expect(numbersFor({ siphon_scenarios: [scenario('A', 'x', [page('One')])] }, [{ id: 's', label: 'S', fields }])).toEqual([{ id: 's', data: { siphon_scenarios: [{ name: 'A', pages: [{ goes_on: true }] }] } }]);

  // The first time there is nothing to keep.
  const first = [scenario('May', 'Survey', [page('Ask'), page('Sign in')])];
  expect(keepOwn(first, null)).toEqual({ list: first, lost: [] });
  // Pages and scenarios are known by their names, wherever they stand now.
  const before = [
    scenario('June', 'Parking', [page('Sign in', { screenshot: 'p' })], { email_screenshot: null }),
    scenario('May', 'Survey', [page('Sign in', { screenshot: 's' }), page('Ask', { screenshot: 'a', goes_on: false })], { email_screenshot: 'e', note: 'mine' }),
  ];
  expect(keepOwn(first, before)).toEqual({
    list: [scenario('May', 'Survey', [page('Ask', { screenshot: 'a' }), page('Sign in', { screenshot: 's' })], { email_screenshot: 'e', note: 'mine' })],
    lost: ['June'],
  });
  // One more campaign went like this one, so its name is another. A page that was renamed is in the same place.
  const more = [scenario('May, July', 'Survey', [page('Sign in'), page('Ask')])];
  expect(keepOwn(more, before).list[0]).toMatchObject({ name: 'May, July', email_screenshot: 'e', pages: [{ screenshot: 's' }, { screenshot: 'a' }] });
  const renamed = [scenario('May', 'Other', [page('Log in'), page('Ask')])];
  expect(keepOwn(renamed, [before[1]])).toMatchObject({ list: [{ pages: [{ name: 'Log in', screenshot: 's' }, { screenshot: 'a' }] }], lost: [] });
  // Files that somebody took out of the email are gone from there, too.
  const [withFile, without] = ['Plan.pdf', ''].map((attachments) => scenario('May', 'Survey', [page('Ask')], { attachments }));
  expect(keepOwn([without], [withFile]).list[0]).toMatchObject({ attachments: '' });
  // Another campaign never gets the pictures of this one.
  expect(keepOwn([scenario('August', 'Gift card', [page('Sign in')])], [before[1]])).toEqual({ list: [scenario('August', 'Gift card', [page('Sign in')])], lost: ['May'] });
  // A page that is gone is a loss only with a picture, and one at its place that asks for something else is another.
  const shorter = [scenario('May', 'Survey', [page('Ask')])];
  expect(keepOwn(shorter, [before[1]]).lost).toEqual(['Sign in (May)']);
  expect(keepOwn(shorter, [scenario('May', 'Survey', [page('Ask'), page('Sign in', { screenshot: null })])]).lost).toEqual([]);
  const replaced = [scenario('May', 'Survey', [page('Download', { asks: 'File' }), page('Ask')])];
  expect(keepOwn(replaced, [before[1]])).toMatchObject({ list: [{ pages: [{ name: 'Download' }, { screenshot: 'a' }] }], lost: ['Sign in (May)'] });
  expect(keepOwn(replaced, [before[1]]).list[0].pages[0]).not.toHaveProperty('screenshot');
  // Nothing is lost with an empty one.
  expect(keepOwn(first, [{ name: null, email_screenshot: '', pages: [] }])).toEqual({ list: first, lost: [] });
});

// ---- the tab ----

const finding = (tab: FrameLocator | Page, name: string | RegExp) => tab.getByRole('listitem').filter({ has: tab.getByRole('checkbox', { name }) });
const FORGED = 'Employees opened the link in a forged email';
const GAVE = 'Employees gave their password for "Company VPN"';
const FORM = 'Employees gave internal information in a form';

/** A code from SIPHON for the account that is signed in on `page`. */
async function newCode(page: Page, account: Account): Promise<string> {
  await api(page, 'POST', '/api/v1/auth/login', { username: account.username, password: account.password });
  return (await api(page, 'POST', '/api/v1/users/self/axiom/code', {})).code;
}

/** A campaign in which one of two people gave a password, and an AXIOM. */
async function results(page: Page, newPage: () => Promise<Page>, machine: Parameters<typeof world>[1]) {
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const { url } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com', 'jan@acme.com']);
  await start(page, url, mail, 2);
  const visitor = await newPage();
  await answer(visitor, linkIn(mail.emails.find((email) => email.includes('<anna@acme.com>'))!));
  await signIn(visitor, 'anna', 'example-text-1');
  await expect(part(page, 'How far people went').getByRole('listitem').filter({ hasText: 'Gave a password' })).toContainText('50%', PATIENT);
  return { axiom: await Axiom.start(admin), admin, company, operator: company.people[0] };
}

test('the results of a campaign become findings in a project', async ({ page, newPage, machine }) => {
  test.slow();
  const { axiom, company, operator } = await results(page, newPage, machine);
  const project = axiom.project();
  const browser = await newPage();
  let tab = await axiom.open(browser, project);

  // Connect the account.
  await expect(tab.getByRole('heading', { name: 'Connect your SIPHON account' })).toBeVisible();
  await expect(tab.getByRole('link', { name: 'Open SIPHON' })).toHaveAttribute('href', `${process.env.SIPHON_E2E_URL}/users/self/security`);
  await tab.getByLabel('Code').fill('abcd-efgh-ijkl');
  await tab.getByRole('button', { name: 'Connect' }).click();
  await expect(tab.getByText('This code is wrong or too old. Get a new one in SIPHON')).toBeVisible();
  await tab.getByLabel('Code').fill(await newCode(page, operator));
  await tab.getByRole('button', { name: 'Connect' }).click();
  await expect(tab.getByText(`Connected as ${operator.username}`)).toBeVisible();

  // The only engagement is chosen, with its campaign.
  await expect(tab.getByLabel('Engagement')).toHaveValue(/.+/);
  await expect(tab.getByLabel('Engagement').getByRole('option', { name: 'Staff test' })).toHaveCount(1);
  await expect(tab.getByLabel('Engagement').locator('optgroup')).toHaveAttribute('label', company.name);
  await expect(tab.getByRole('checkbox', { name: 'Remote work' })).toBeChecked();
  for (const name of [FORGED, GAVE, FORM]) await expect(tab.getByRole('checkbox', { name })).toBeChecked();
  await expect(finding(tab, FORGED)).toContainText('1 of 2 people');
  await expect(finding(tab, GAVE)).toContainText('no password real, 1 to decide');
  await expect(tab.getByText('Decide in SIPHON first')).toContainText('1 password still waits for a decision.');
  await expect(tab.getByText('Not offered: how emails are reported')).toBeVisible();
  await expect(tab.getByText('SIPHON gives no rating')).toBeVisible();

  // Read a text before it is a finding.
  await finding(tab, GAVE).getByText('Read the text').click();
  await expect(finding(tab, GAVE).getByRole('heading', { name: 'Impact' })).toBeVisible();
  await expect(finding(tab, GAVE).getByRole('row', { name: /^Remote work .* 2 1 \(50%\) 0$/ })).toBeVisible();
  await expect(finding(tab, GAVE).getByRole('listitem').filter({ hasText: 'Introduce a password manager' })).toBeVisible();

  // Without the campaign there is nothing.
  await tab.getByRole('checkbox', { name: 'Remote work' }).uncheck();
  await expect(tab.getByText('Choose at least one campaign.')).toBeVisible();
  await expect(tab.getByRole('checkbox', { name: GAVE })).toHaveCount(0);
  await tab.getByRole('checkbox', { name: 'Remote work' }).check();
  await tab.getByRole('checkbox', { name: FORM }).uncheck();
  await tab.getByRole('button', { name: 'Import 2 findings' }).click();
  await expect(tab.getByText('2 findings are in the project now.')).toBeVisible();
  await expect(tab.getByRole('link', { name: 'Open the report' })).toHaveAttribute('href', `/projects/${project.id}/reporting`);
  const [clicked, service] = project.findings;
  expect(project.findings).toHaveLength(2);
  expect(clicked.data.title).toBe(FORGED);
  expect(clicked.data.affected_components).toEqual([`Employees of ${company.name}`]);
  expect(clicked.data.cvss).toBe('n/a');
  expect(service.data.title).toBe(GAVE);
  expect(service.data.affected_components).toEqual(['Company VPN']);
  expect(service.data.description).toContain('| 2 | 1 (50%) | 0 |');
  expect(service.data.references).toContain('https://attack.mitre.org/techniques/T1566/002/');
  // The page knows that, too, when somebody chooses other campaigns.
  await tab.getByRole('checkbox', { name: 'Remote work' }).uncheck();
  await expect(tab.getByText('Choose at least one campaign.')).toBeVisible();
  await tab.getByRole('checkbox', { name: 'Remote work' }).check();
  for (const name of [FORGED, GAVE]) {
    await expect(finding(tab, name)).toContainText('In the project');
    await expect(tab.getByRole('checkbox', { name })).not.toBeChecked();
  }
  await expect(tab.getByRole('checkbox', { name: FORM })).toBeChecked();

  // Those in the project are left out from now on, unless somebody wants them again.
  tab = await axiom.open(browser, project);
  await expect(finding(tab, GAVE)).toContainText('In the project');
  await expect(tab.getByRole('checkbox', { name: GAVE })).not.toBeChecked();
  await expect(tab.getByRole('checkbox', { name: FORM })).toBeChecked();
  await expect(tab.getByRole('button', { name: 'Import 1 finding' })).toBeVisible();
  // One that is gone from the project is offered again.
  project.findings = project.findings.filter((f) => f !== service);
  tab = await axiom.open(browser, project);
  await expect(tab.getByRole('checkbox', { name: GAVE })).toBeChecked();
  await expect(finding(tab, GAVE)).not.toContainText('In the project');
  await expect(tab.getByRole('checkbox', { name: FORGED })).not.toBeChecked();
  // SIPHON knows nothing of a finding that somebody typed, but its title is the same.
  project.findings.push({ id: 'typed', template: null, data: { title: ` ${FORM}` } });
  tab = await axiom.open(browser, project);
  await expect(finding(tab, FORM)).toContainText('The project has one with this title');
  await expect(tab.getByRole('checkbox', { name: FORM })).not.toBeChecked();

  // Nobody's name, answer or password went that way.
  const heard = axiom.heard.join('\n').toLowerCase();
  expect(heard).toContain('company vpn');
  for (const secret of ['anna', 'nowak', 'acme.com', 'example-text', '3 or 4 days']) expect(heard).not.toContain(secret);

  // A phone, and the end of the connection.
  await browser.goto(axiom.alone(project));
  await expect(finding(browser, GAVE)).toBeVisible();
  await finding(browser, GAVE).getByText('Read the text').click();
  await checkPhone(browser);
  await browser.getByRole('button', { name: 'Disconnect' }).click();
  await expect(browser.getByRole('heading', { name: 'Connect your SIPHON account' })).toBeVisible();
  await axiom.stop();
});

test('the numbers of the campaigns go into the report', async ({ page, newPage, machine }) => {
  test.slow();
  const { axiom, operator } = await results(page, newPage, machine);
  const numbers = (ids: string[]): Field[] => ids.map((id) => ({ id, type: 'number', label: id }));
  const text: Field = { id: 'summary', type: 'markdown', label: 'Summary' };
  const sections = [
    { id: 'results', label: 'Results', fields: [text, { id: 'siphon_people', type: 'object', label: 'People', properties: numbers(['sent', 'clicked', 'gave', 'reported']) }] },
    { id: 'campaigns', label: 'Campaigns', fields: [{ id: 'siphon_campaigns', type: 'list', label: 'Campaigns', items: { type: 'object', properties: [{ id: 'name', type: 'string', label: 'Name' }, ...numbers(['sent', 'gave'])] } }] },
  ];
  const project = axiom.project({ language: 'pl-PL', report: { summary: 'Mine' } }, FIELDS, sections);
  const browser = await newPage();
  let tab = await axiom.open(browser, project);
  await tab.getByLabel('Code').fill(await newCode(page, operator));
  await browser.keyboard.press('Enter');
  const row = () => finding(tab, 'Numbers of the campaigns');
  await expect(row()).toContainText('2 people were sent an email, 1 opened the link, 1 gave a password, 0 of them a real one');
  await expect(row().getByRole('checkbox')).toBeChecked();
  // The findings are in the language of the project.
  await expect(tab.getByRole('checkbox', { name: 'Pracownicy podali hasło do usługi „Company VPN”' })).toBeChecked();

  // Another program is faster: nothing is half there without a word about it.
  project.readonly = true;
  await tab.getByRole('button', { name: 'Import 3 findings and the numbers' }).click();
  await expect(tab.getByRole('alert')).toContainText('The numbers were not imported: The project is finished (read-only).');
  expect(project.findings).toHaveLength(0);
  project.readonly = false;
  await tab.getByRole('button', { name: 'Import 3 findings and the numbers' }).click();
  await expect(tab.getByText('3 findings and the numbers are in the project now.')).toBeVisible();
  expect(project.report).toEqual({
    summary: 'Mine',
    siphon_people: { sent: 2, clicked: 1, gave: 1, reported: null },
    siphon_campaigns: [{ name: 'Remote work', sent: 2, gave: 1 }],
  });
  expect(project.findings.map((f) => f.data.title)).toContain('Pracownicy podali hasło do usługi „Company VPN”');

  // They are the same now. When they are not, the page says what would happen.
  tab = await axiom.open(browser, project);
  await expect(row()).toContainText('In the project');
  await expect(row().getByRole('checkbox')).not.toBeChecked();
  await expect(tab.getByRole('button', { name: 'Import', exact: true })).toBeDisabled();
  (project.report.siphon_people as Data).sent = 7;
  tab = await axiom.open(browser, project);
  await expect(row()).toContainText('The report has other numbers. These would replace them.');
  await expect(row().getByRole('checkbox')).toBeChecked();
  await tab.getByRole('button', { name: 'Import the numbers', exact: true }).click();
  await expect(tab.getByText('The numbers are in the project now.')).toBeVisible();
  expect((project.report.siphon_people as Data).sent).toBe(2);

  // A design without such fields.
  tab = await axiom.open(browser, axiom.project());
  await expect(tab.getByText('The design of this project has no fields for the numbers of campaigns, so only findings are imported.')).toBeVisible();
  await expect(row()).toHaveCount(0);
  await axiom.stop();
});

test('the scenarios go into the report, and screenshots in there stay', async ({ page, newPage, machine }) => {
  test.slow();
  const { axiom, operator } = await results(page, newPage, machine);
  // The fields of the design that SIPHON has for AXIOM.
  const design = JSON.parse(await readFile(join(__dirname, '../../crates/siphon-core/src/axiom/design/design.json'), 'utf8'));
  const project = axiom.project({}, FIELDS, design.report_sections);
  const browser = await newPage();
  let tab = await axiom.open(browser, project);
  await tab.getByLabel('Code').fill(await newCode(page, operator));
  await browser.keyboard.press('Enter');
  const row = () => finding(tab, 'Scenarios with their flow graph');
  await expect(row()).toContainText('Remote work: 3 pages');
  await expect(row()).toContainText('SIPHON brings no pictures.');
  await expect(row().getByRole('checkbox')).toBeChecked();
  await tab.getByRole('button', { name: 'Import 3 findings, the numbers and the scenarios' }).click();
  await expect(tab.getByText('3 findings, the numbers and the scenarios are in the project now.')).toBeVisible();
  type Shown = { name: string; subject: string; address: string; email_screenshot?: string; pages: { name: string; ways: object[]; screenshot?: string }[] };
  const scenarios = () => project.report.siphon_scenarios as Shown[];
  expect(scenarios()).toHaveLength(1);
  expect(scenarios()[0]).toMatchObject({ name: 'Remote work', subject: 'How do you work best?', address: expect.stringMatching(/^https:\/\/localhost/) });
  expect(scenarios()[0].pages.map((p) => p.name)).toEqual(['Questionnaire', 'Sign in', 'Explanation']);
  expect(scenarios()[0].pages[1].ways).toEqual([{ rule: '“Password” is empty', to: 0 }]);

  tab = await axiom.open(browser, project);
  await expect(row()).toContainText('In the project');
  await expect(row().getByRole('checkbox')).not.toBeChecked();
  // Somebody puts pictures in while the page of the plugin is open, and one name is changed.
  scenarios()[0].subject = 'Mine';
  tab = await axiom.open(browser, project);
  await expect(row()).toContainText('The report has them, but something is different. What SIPHON knows would be replaced, and your pictures stay.');
  scenarios()[0].email_screenshot = '![](/images/name/email.png)';
  scenarios()[0].pages[1].screenshot = '![](/images/name/sign-in.png)';
  await tab.getByRole('button', { name: 'Import the scenarios', exact: true }).click();
  await expect(tab.getByText('The scenarios are in the project now.')).toBeVisible();
  expect(scenarios()[0]).toMatchObject({ subject: 'How do you work best?', email_screenshot: '![](/images/name/email.png)' });
  expect(scenarios()[0].pages[1].screenshot).toBe('![](/images/name/sign-in.png)');

  // Pictures of a campaign that is not among these are never lost without a word.
  Object.assign(scenarios()[0], { name: 'Spring', subject: 'Gift card' });
  tab = await axiom.open(browser, project);
  await expect(row()).toContainText('This would take out of the report, with everything that you put in there: Spring.');
  await expect(row().getByRole('checkbox')).not.toBeChecked();

  // The numbers are for every design, and a graph needs a newer one.
  const older = design.report_sections.map((s: { fields: Field[] }) => ({ ...s, fields: s.fields.filter((f) => f.id !== 'siphon_scenarios') }));
  tab = await axiom.open(browser, axiom.project({}, FIELDS, older));
  await expect(tab.getByText('The design of this project has no field for scenarios, so its reports have no flow graph and no places for screenshots.')).toBeVisible();
  await expect(row()).toHaveCount(0);
  await axiom.stop();
});

test('templates, other designs, and whatever goes wrong on the way', async ({ page, newPage, machine }) => {
  test.slow();
  const { axiom, admin, company, operator } = await results(page, newPage, machine);
  const browser = await newPage(502);
  const project = axiom.project({ language: 'de-DE' }, without('impact', 'affected_components'));
  axiom.template('siphon:service', 9, ['en-US', { title: 'English only', cvss: 'CVSS:3.1/AV:N/AC:L/PR:N/UI:R/S:U/C:H/I:L/A:N' }]);
  const mine = axiom.template(
    'siphon:service',
    3,
    ['en-US', { title: 'Passwords for %service%', cvss: 'CVSS:3.1/AV:N/AC:L/PR:N/UI:R/S:U/C:H/I:H/A:N', impact: 'Main' }],
    ['de-DE', { title: 'Passwörter für %service%', description: '%gave% von %sent%. %foo%\n\n%table%', impact: 'Zugang als %company%.' }],
  );
  let tab = await axiom.open(browser, project);
  await tab.getByLabel('Code').fill(await newCode(page, operator));
  await browser.keyboard.press('Enter');

  // The template in the language of the project, and what is wrong in it.
  const german = finding(tab, 'Passwörter für Company VPN');
  await expect(german).toContainText('"%foo%" stays in the text, because SIPHON does not know it here.');
  await expect(german).toContainText('This text has nothing for: Summary, Recommendation, Short recommendation. AXIOM puts in what the design says there.');
  await expect(german.getByLabel('Text')).toHaveValue(mine.id);
  await german.getByText('Read the text').click();
  await expect(german.getByText('1 von 2. %foo%')).toBeVisible();
  // Another text is one choice away.
  await german.getByLabel('Text').selectOption({ label: 'SIPHON' });
  await expect(finding(tab, GAVE)).toBeVisible();
  await expect(finding(tab, GAVE)).not.toContainText('This text has nothing for');
  await finding(tab, GAVE).getByLabel('Text').selectOption(mine.id);

  // The project is finished while its findings are created: one is there, two are not.
  axiom.before = (p) => (p.readonly = p.findings.length > 0);
  await tab.getByRole('button', { name: 'Import 3 findings' }).click();
  const problem = tab.getByRole('alert');
  await expect(problem).toContainText('1 of 3 findings is in the project.');
  await expect(problem).toContainText('The project is finished (read-only). Reopen it to change its content.');
  expect(project.findings).toHaveLength(1);
  await expect(tab.getByRole('checkbox', { name: FORGED })).not.toBeChecked();

  // Then SIPHON cannot be reached after the next one is created. It is not created twice.
  axiom.before = () => (axiom.siphon = 'http://127.0.0.1:1');
  project.readonly = false;
  await tab.getByRole('button', { name: 'Import 2 findings' }).click();
  await expect(problem).toContainText('SIPHON cannot be reached.');
  expect(project.findings).toHaveLength(2);
  axiom.before = () => {};
  axiom.siphon = process.env.SIPHON_E2E_URL!;
  await tab.getByRole('button', { name: 'Import 2 findings' }).click();
  await expect(tab.getByText('2 findings are in the project now.')).toBeVisible();
  await expect(problem).toHaveCount(0);
  expect(project.findings.map((f) => f.data.title)).toEqual([FORGED, 'Passwörter für Company VPN', FORM]);
  const made = project.findings[1];
  expect(made.template).toBe(mine.id);
  expect(made.data.cvss).toBe('CVSS:3.1/AV:N/AC:L/PR:N/UI:R/S:U/C:H/I:H/A:N');
  expect(made.data.description).toMatch(/^1 von 2\. %foo%\n\n\| Campaign [^]+\*\*Impact\*\*\n\nZugang als Acme[^]+\*\*Affected components\*\*\n\n- Company VPN$/);
  tab = await axiom.open(browser, project);
  for (const name of [FORGED, 'Passwörter für Company VPN', FORM]) await expect(finding(tab, name)).toContainText('In the project');
  await expect(tab.getByRole('button', { name: 'Import', exact: true })).toBeDisabled();

  // AXIOM creates one, but its answer gets lost. Meanwhile nothing else can be chosen.
  const lost = axiom.project();
  tab = await axiom.open(browser, lost);
  await expect(tab.getByRole('checkbox', { name: FORGED })).toBeChecked();
  axiom.after = () => {
    if (lost.findings.length === 2) throw new Refusal(502, { detail: 'Bad gateway' });
  };
  const slow = await browser.context().newCDPSession(browser);
  await slow.send('Network.enable');
  await slow.send('Network.emulateNetworkConditions', { offline: false, latency: 300, downloadThroughput: -1, uploadThroughput: -1 });
  await tab.getByRole('button', { name: 'Import 3 findings' }).click();
  await expect(tab.getByRole('checkbox', { name: 'Remote work' })).toBeDisabled();
  await expect(tab.getByLabel('Engagement')).toBeDisabled();
  await expect(tab.getByRole('alert')).toContainText('2 of 3 findings are in the project.');
  await expect(tab.getByRole('checkbox', { name: 'Remote work' })).toBeEnabled();
  await expect(tab.getByLabel('Engagement')).toBeEnabled();
  await slow.detach();
  expect(lost.findings).toHaveLength(2);
  // The same once more, and this time AXIOM cannot be asked either.
  axiom.after = () => {
    axiom.signedIn = false;
    throw new Refusal(502, { detail: 'Bad gateway' });
  };
  await tab.getByRole('button', { name: 'Import 2 findings' }).click();
  await expect(tab.getByRole('alert')).toContainText(/1 of 2 findings is in the project\. It is not known whether ".+" was created: Bad gateway/);
  expect(lost.findings).toHaveLength(3);
  axiom.after = () => {};
  axiom.signedIn = true;
  await tab.getByRole('button', { name: 'Import 1 finding' }).click();
  await expect(tab.getByText('1 finding is in the project now.')).toBeVisible();
  expect(new Set(lost.findings.map((f) => f.data.title)).size).toBe(3);
  expect(lost.findings).toHaveLength(3);
  // SIPHON knows the one whose answer was lost, too.
  lost.findings.forEach((f, n) => (f.data.title = `Another title ${n}`));
  tab = await axiom.open(browser, lost);
  await expect(tab.getByText('In the project', { exact: true })).toHaveCount(3);

  // Somebody signed out of AXIOM in another tab.
  tab = await axiom.open(browser, project);
  await tab.getByRole('checkbox', { name: FORM }).check();
  axiom.signedIn = false;
  await tab.getByRole('button', { name: 'Import 1 finding' }).click();
  await expect(tab.getByRole('alert')).toContainText('You are signed out of AXIOM. Sign in again in another tab, then try again.');
  axiom.signedIn = true;

  // The engagement of which findings were created last is the one that is open.
  const notes = [{ engagement: 'other', key: 'clicked', finding: 'x' }];
  await browser.route('**/api/engagements', async (route) => {
    const all = await (await route.fetch()).json();
    notes.push({ ...notes[0], engagement: all[0].id });
    await route.fulfill({ json: [all[0], { ...all[0], id: 'other', campaigns: [] }] });
  });
  await browser.route('**/api/projects/*/findings', async (route) => {
    await expect.poll(() => notes).toHaveLength(2);
    await route.fulfill({ json: notes });
  });
  tab = await axiom.open(browser, axiom.project());
  await expect(tab.getByLabel('Engagement')).toHaveValue('other');
  await browser.unrouteAll({ behavior: 'wait' });

  // A finished project says so at once. The texts can still be read.
  const finished = axiom.project({ readonly: true });
  tab = await axiom.open(browser, finished);
  await expect(tab.getByText('This project is finished. Reopen it in AXIOM to add findings.')).toBeVisible();
  await expect(tab.getByRole('checkbox', { name: FORM })).toBeChecked();
  await expect(tab.getByRole('button', { name: 'Import 3 findings' })).toBeDisabled();

  // Nobody answers.
  axiom.siphon = 'http://127.0.0.1:1';
  tab = await axiom.open(browser, axiom.project());
  await expect(tab.getByRole('alert')).toContainText('SIPHON cannot be reached. Try again in a moment.');
  axiom.siphon = process.env.SIPHON_E2E_URL!;
  await tab.getByRole('button', { name: 'Try again' }).click();
  // Here the most used template has the language of the project.
  await expect(tab.getByRole('checkbox', { name: 'English only' })).toBeVisible();

  // Only with the keyboard.
  const last = axiom.project();
  await browser.goto(axiom.alone(last));
  await expect(browser.getByRole('button', { name: 'Import 3 findings' })).toBeEnabled();
  await browser.getByRole('checkbox', { name: FORGED }).focus();
  await browser.keyboard.press('Space');
  const create = browser.getByRole('button', { name: 'Import 2 findings' });
  for (let n = 0; n < 15 && !(await create.evaluate((b) => b === document.activeElement)); n++) await browser.keyboard.press('Tab');
  await browser.keyboard.press('Enter');
  await expect(browser.getByText('2 findings are in the project now.')).toBeVisible();
  expect(last.findings).toHaveLength(2);

  // The role in SIPHON is gone: nothing is left to see here. The campaign's page would ask in vain.
  await page.goto('about:blank');
  await api(admin, 'PUT', `/api/v1/companies/${company.id}/members/${operator.id}`, { roles: [] });
  await browser.goto(axiom.alone(last));
  await expect(browser.getByText('SIPHON has no campaign with results for you.')).toBeVisible();
  await axiom.stop();
});

// ---- setting it up in SIPHON ----

test('an administrator sets AXIOM up', async ({ page, newPage }) => {
  await login(page);
  await enableAdmin(page);
  await page.getByRole('link', { name: 'AXIOM' }).click();
  await expect(page.getByRole('heading', { name: 'AXIOM', level: 1 })).toBeVisible();
  // The key of the other tests is the one in the file, too.
  const axiom = await Axiom.start(page);
  const [file] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: 'Download the plugin' }).click()]);
  expect(file.suggestedFilename()).toBe('siphon-for-axiom.zip');
  await expect(page.getByText(`${process.env.SIPHON_E2E_URL}/api/axiom`)).toBeVisible();
  // What to write there and to run, for an AXIOM in Docker.
  for (const line of ['unzip siphon-for-axiom.zip -d plugins', 'ENABLED_PLUGINS=scanimport,mdexport,siphon', 'docker compose up -d']) {
    await expect(page.getByText(line, { exact: true })).toBeVisible();
  }
  // The design for the report has nothing secret in it and can be had again and again.
  const [design] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: 'Download the design' }).click()]);
  expect(design.suggestedFilename()).toBe('security-buffor-social-engineering-report.tar.gz');
  await expect(page.getByRole('link', { name: 'See an example' })).toHaveAttribute('href', 'https://axiom.securitybuffor.com/designs/');
  await expect(page.getByRole('link', { name: 'Other installations' })).toHaveAttribute('href', 'https://siphon.securitybuffor.com/docs/axiom/import/');

  // It calls.
  await axiom.open(await newPage(), axiom.project());
  await expect(page.getByRole('status').filter({ hasText: /^AXIOM called .+ ago\.$/ })).toBeVisible();
  await checkPhone(page);

  // What goes wrong there is seen here.
  await page.route('**/api/v1/utils/axiom', async (route) => {
    const response = await route.fetch();
    await route.fulfill({ json: { ...(await response.json()), problem: 'The clock of AXIOM is 9 minutes behind the one of SIPHON.', problem_at: new Date().toISOString() } });
  });
  await expect(page.getByRole('alert').filter({ hasText: 'A request was refused' })).toContainText('The clock of AXIOM is 9 minutes behind');
  // Perhaps that was somebody else, and AXIOM itself still gets through.
  await expect(page.getByRole('status').filter({ hasText: /^AXIOM called .+ ago\.$/ })).toBeVisible();
  await axiom.stop();

  // The file got into the wrong hands. The other tests need the key, so nothing arrives at the server.
  let sent: unknown;
  await page.route('**/api/v1/utils/configuration', async (route) => {
    sent = route.request().postDataJSON();
    await route.fulfill({ json: {} });
  });
  await page.getByRole('button', { name: 'Remove key' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
  await expect(page.getByText('Key removed')).toBeVisible();
  expect(sent).toEqual({ AXIOM_PLUGIN_SECRET: null });
});

test('somebody connects their account and ends it again', async ({ page, newPage }) => {
  const { admin, operator } = await newAccounts(newPage);
  const axiom = await Axiom.start(admin);
  await login(page, operator.username, operator.password);
  await page.goto('/users/self/security');
  await page.getByRole('button', { name: 'Connect with AXIOM' }).click();
  // Whoever has the code sees what this account sees.
  await expect(page).toHaveURL(/\/login\/reauth/);
  await page.getByLabel('Password').fill(operator.password);
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page).toHaveURL(/\/security$/);
  await page.getByRole('button', { name: 'Connect with AXIOM' }).click();
  await expect(page.getByRole('dialog')).toContainText('It is valid for 10 minutes and works once.');
  const code = (await page.getByTestId('axiom-code').textContent())!.trim();
  expect(code).toMatch(/^[a-z0-9]{4}-[a-z0-9]{4}-[a-z0-9]{4}$/);

  const browser = await newPage();
  const project = axiom.project();
  let tab = await axiom.open(browser, project);
  await tab.getByLabel('Code').fill(code.toUpperCase());
  await tab.getByRole('button', { name: 'Connect' }).click();
  await expect(tab.getByText(`Connected as ${operator.username}`)).toBeVisible();
  await expect(tab.getByText('SIPHON has no campaign with results for you.')).toBeVisible();

  // The page here sees it by itself.
  await expect(page.getByRole('dialog')).toHaveCount(0);
  const connection = page.getByRole('row').filter({ hasText: 'k.nowak' });
  await expect(connection).toBeVisible();
  await checkPhone(page);
  await connection.getByRole('button', { name: 'End the connection of k.nowak' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'End it' }).click();
  await expect(connection).toHaveCount(0);
  tab = await axiom.open(browser, project);
  await expect(tab.getByRole('heading', { name: 'Connect your SIPHON account' })).toBeVisible();

  // Without the key of an AXIOM there is nothing about it.
  await page.route('**/api/v1/users/self/axiom', (route) => route.fulfill({ json: { available: false, connections: [] } }));
  await page.goto('/users/self/security');
  await expect(page.getByText('API tokens')).toBeVisible();
  await expect(page.getByText('AXIOM')).toHaveCount(0);
  await axiom.stop();
});
