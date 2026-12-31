import { readFile, writeFile } from 'node:fs/promises';
import type { Locator, Page } from '@playwright/test';
import { answer, button, emailTo, fileIn, linkIn, part, PATIENT, ready, signIn, start } from './campaigns';
import { api, checkPhone, expect, login, mailServer, newUser, pick } from './helpers';
import { test, world } from './machine';

// This browser does not know who signed the certificates here.
test.use({ ignoreHTTPSErrors: true });

/** One step of "How far people went". */
const step = (page: Page, name: string) => part(page, 'How far people went').getByRole('listitem').filter({ hasText: name });

/** How many chose an answer, and which part of all this is. */
const chosen = (page: Page, question: string, choice: string) => part(page, question).getByRole('listitem').filter({ hasText: choice });

test('how far people went, in numbers and one by one', async ({ page, newPage, machine }) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const people = ['anna', 'ewa', 'jan', 'olga'];
  const { url, list } = await ready(page, admin, company, agent.id, mail, people.map((p) => `${p}@acme.com`));
  const { results: onList } = await api(page, 'GET', `/api/v1/lists/${list}/people`);
  for (const p of onList) await api(page, 'PUT', `/api/v1/lists/${list}/people/${p.id}`, { ...p, department: p.first_name === 'jan' ? 'Sales' : 'Finance' });
  await start(page, url, mail, 4);
  await expect(part(page, 'How fast')).toContainText('Nobody has clicked or reported the email yet.');
  await expect(step(page, 'Sent')).toContainText('4', PATIENT);
  await expect(step(page, 'Sent')).toContainText('100%');
  await expect(step(page, 'Clicked')).toContainText('0');
  await checkPhone(page);

  // One goes to the end, one looks only.
  const visitor = await newPage();
  await answer(visitor, linkIn(emailTo(mail, 'anna@acme.com')));
  await signIn(visitor, 'anna', 'example-text-1');
  await expect(visitor.getByRole('heading', { name: 'Sign in' })).toHaveCount(0);
  const other = await newPage();
  await other.goto(linkIn(emailTo(mail, 'jan@acme.com')));
  await other.mouse.move(100, 100);
  await other.mouse.move(200, 200);
  // The numbers follow without a click.
  await expect(step(page, 'Clicked')).toContainText('2', PATIENT);
  await expect(step(page, 'Clicked')).toContainText('50%');
  await expect(step(page, 'Answered “Questionnaire”')).toContainText('1');
  await expect(step(page, 'Gave a password')).toContainText('25%');
  await expect(step(page, 'Password was real')).toContainText('1 not decided yet');
  await expect(part(page, 'How far people went')).toContainText('Unreliable');
  const finance = part(page, 'Departments').getByRole('row').filter({ hasText: 'Finance' });
  await expect(finance).toContainText('33%');
  await expect(part(page, 'Services').getByRole('row').filter({ hasText: 'Company VPN' })).toContainText('1');
  await expect(part(page, 'Pages').getByRole('row').filter({ hasText: 'Questionnaire' })).toContainText('2');
  // How fast they were, and what they chose.
  await expect(part(page, 'How fast')).toContainText(/second|minute/, PATIENT);
  await expect(part(page, 'How fast')).toContainText('Nobodyhas reported the email');
  await page.getByRole('slider', { name: 'After the email' }).press('End');
  await expect(part(page, 'How fast').getByRole('tooltip')).toContainText('2 clicked');
  await expect(chosen(page, 'How many days a week do you work from home?', '3 or 4 days')).toContainText('1100%', PATIENT);
  await checkPhone(page);

  // A number leads to the people behind it.
  await step(page, 'Clicked').getByRole('link').click();
  const found = page.getByRole('table', { name: 'People' }).getByRole('row').filter({ has: page.getByRole('link') });
  await expect(found).toHaveCount(2);
  await checkPhone(page);
  await page.getByRole('textbox', { name: 'Search' }).fill('sales');
  await expect(found).toHaveCount(1);
  await expect(found).toContainText('Clicked');
  await page.getByRole('textbox', { name: 'Search' }).fill('');
  await found.filter({ hasText: 'anna' }).getByRole('link').click();

  await expect(page.getByRole('heading', { name: 'anna Nowak' })).toBeVisible();
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' })).toContainText('Remote work');
  const line = part(page, 'What happened').getByRole('listitem');
  await expect(line.first()).toContainText('Email sent');
  await expect(line.filter({ hasText: '“Questionnaire” sent' })).toHaveCount(1);
  await expect(line.filter({ hasText: 'Reached the end' })).toHaveCount(1);
  const given = part(page, 'What they gave');
  await expect(given).toContainText('3 or 4 days');
  await expect(given).toContainText('anna');
  await expect(given).toContainText('1 attempt');
  await expect(given).toContainText('Not decided yet');
  await expect(page.getByText('example-text-1')).toHaveCount(0);
  await checkPhone(page);

  // Who reported the email is entered by hand, here or on the overview.
  await button(page, 'Enter a report').click();
  await page.getByRole('dialog').getByLabel('When').fill('2020-01-01T10:00');
  await page.getByRole('dialog').getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('dialog')).toContainText('before the campaign was started');
  await checkPhone(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
  await page.goto(url);
  await part(page, 'Sending').getByRole('button', { name: 'Enter a report' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('combobox', { name: 'Person' }).fill('olga');
  await page.getByRole('option', { name: /olga/ }).click();
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  await part(page, 'Sending').locator('a[href$="step=reported"]').click();
  await found.getByRole('link').click();
  await expect(line.last()).toContainText('Reported the email');
  await button(page, 'They did not report it').click();
  await dialog.getByRole('button', { name: 'Take back' }).click();
  await expect(line.filter({ hasText: 'Reported the email' })).toHaveCount(0);

  // Viewers see the same and enter nothing.
  const viewer = await newUser(admin);
  await api(admin, 'PUT', `/api/v1/companies/${company.id}/members/${viewer.id}`, { roles: ['viewer'] });
  const watching = await newPage();
  await login(watching, viewer.username, viewer.password);
  await watching.goto(url);
  await expect(step(watching, 'Gave a password')).toContainText('1');
  await expect(button(watching, 'Enter a report')).toHaveCount(0);
  await watching.getByRole('navigation', { name: 'Campaign' }).getByRole('link', { name: 'People' }).click();
  await watching.getByRole('link', { name: /anna Nowak/ }).click();
  await expect(part(watching, 'What they gave')).toContainText('3 or 4 days');
  await expect(watching.getByRole('main').getByRole('button')).toHaveCount(0);
  mail.close();
});

test('who opened an attachment and who scanned the QR code', async ({ page, newPage, machine }, info) => {
  test.slow();
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const { url } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com', 'jan@acme.com']);
  const copy = `/api/v1/scenarios/${(await api(page, 'GET', `/api/v1${url}`)).scenario.id}/email`;
  const { version, html } = await api(page, 'GET', copy);
  const file = { id: '6f1c2b1e-5f0a-4f4e-9d6b-3f2a1c0b9e8d', kind: 'html', name: 'Invoice for {{ first_name }}', title: 'Invoice', text: 'Dear {{ first_name }}', button: 'See the details' };
  await api(page, 'PUT', copy, { version, html: `${html}<img src="{{ qrcode }}" alt="QR code">`, attachments: [file] });

  /** Opens the file that came with an email, as from a folder. */
  const open = async (visitor: Page, email: string, name: string) => {
    const path = info.outputPath(name);
    await writeFile(path, fileIn(email, name));
    const picture = visitor.waitForResponse((r) => r.url().endsWith('.png'));
    await visitor.goto(`file://${path}`);
    expect((await picture).status()).toBe(200);
  };
  const code = (email: string) => linkIn(email).replace(/[^/]*$/, 'code.html');

  // The test email says already what will be seen.
  await page.goto(url);
  await expect(button(page, 'Send me a test')).toBeEnabled(PATIENT);
  await button(page, 'Send me a test').click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Send me the email' }).click();
  await expect(dialog.getByText(/^Sent to jan@tester.example/)).toBeVisible();
  const tester = await newPage();
  await open(tester, mail.emails[0], 'Invoice for Jan.html');
  await expect(tester.getByText('Dear Jan')).toBeVisible();
  await tester.getByRole('link', { name: 'See the details' }).click();
  await expect(tester.getByLabel('Both')).toBeVisible();
  await tester.goto(code(mail.emails[0]));
  for (const said of ['Attachment “Invoice for {{ first_name }}.html” opened', 'Link in the attachment “Invoice for {{ first_name }}.html” used', 'QR code scanned']) await expect(dialog.getByText(said)).toBeVisible();
  await checkPhone(page);
  await dialog.getByRole('button', { name: 'Close' }).click();

  await start(page, url, mail, 3);
  await expect(part(page, 'Attachments')).toContainText('Nobody opened one');
  const visitor = await newPage();
  await open(visitor, emailTo(mail, 'anna@acme.com'), 'Invoice for anna.html');
  await answer(visitor, (await visitor.getByRole('link', { name: 'See the details' }).getAttribute('href'))!);
  const other = await newPage();
  await answer(other, code(emailTo(mail, 'jan@acme.com')));
  await expect(part(page, 'Attachments').getByRole('row').nth(1)).toHaveText('Invoice for {{ first_name }}.html11', PATIENT);
  await expect(part(page, 'Sending')).toContainText('1 person scanned it');
  await checkPhone(page);

  const found = page.getByRole('table', { name: 'People' }).getByRole('row').filter({ has: page.getByRole('link') });
  await part(page, 'Attachments').getByRole('link', { name: '1 person' }).click();
  await expect(found).toHaveCount(1);
  await expect(found).toContainText('anna');
  await pick(page.getByRole('combobox', { name: 'Who' }), 'Scanned a QR code');
  await expect(found).toContainText('jan');
  await expect(found).toHaveCount(1);
  await found.getByRole('link').click();
  await expect(part(page, 'What happened')).toContainText('QR code scanned');
  mail.close();
});

test('what the numbers leave out is said beside them', async ({ page, newPage, machine }) => {
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const { url } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com']);
  await start(page, url, mail, 1);
  const real = await api(page, 'GET', `/api/v1${url}/results`);
  const department = (n: number) => ({ name: `Department ${n}`, people: 10, clicked: 5, password: n % 10, real: 0, reported: 0 });
  await page.route(`**/api/v1${url}/results`, (route) =>
    route.fulfill({
      json: {
        ...real,
        automatic: { visits: 37, pictures: 1, files: 2 }, passed_on: 3, not_let_in: 2, not_given: 4,
        problems: [{ problem: 'locked', count: 5, text: 'The key of its engagement cannot be read.' }],
        departments: Array.from({ length: 30 }, (_, n) => department(n)),
      },
    }),
  );
  const campaign = await api(page, 'GET', `/api/v1${url}`);
  await page.route(`**/api/v1${url}`, (route) =>
    route.fulfill({ json: { ...campaign, sending: { ...campaign.sending, mailbox_fails_since: '2026-11-03T09:40:00Z', mailbox_left_out: 2 } } }),
  );
  await page.goto(url);
  const sending = part(page, 'Sending');
  await expect(sending).toContainText('no reports from there are counted');
  await expect(sending).toContainText('2 emails in the mailbox could not be read');
  await expect(sending.getByRole('link', { name: 'mailbox' }).first()).toHaveAttribute('href', `/companies/${company.id}/senders`);
  await expect(sending).toContainText('37 visits, 1 picture and 2 attachments');
  await expect(sending).toContainText('3 people');
  await expect(part(page, 'Not everything can be counted')).toContainText('5 results cannot be used. The key of its engagement cannot be read.');
  await expect(part(page, 'Not everything can be counted')).toContainText('4 results');
  // The worst ones first, and all of them on demand.
  const rows = part(page, 'Departments').getByRole('row');
  await expect(rows.nth(1)).toContainText('90%');
  await expect(rows).toHaveCount(13);
  await checkPhone(page);
  await button(page, 'Show all 30').click();
  await expect(rows).toHaveCount(31);
  mail.close();
});

/** A campaign with one person, and made-up answers for what they did. */
async function madeUp(page: Page, newPage: () => Promise<Page>, machine: Parameters<typeof world>[1], numbers: { pace: unknown; choices?: unknown }) {
  const mail = await mailServer('Right-pass-1');
  const { admin, agent, company } = await world(newPage, machine);
  const { url } = await ready(page, admin, company, agent.id, mail, ['anna@acme.com']);
  await start(page, url, mail, 1);
  mail.close();
  await page.route(`**/api/v1${url}/pace`, (route) => route.fulfill({ json: numbers.pace }));
  await page.route(`**/api/v1${url}/choices`, (route) => route.fulfill({ json: numbers.choices ?? [] }));
  await page.goto(url);
}

const SECONDS = [60, 90, 120, 180, 300, 600, 900, 1320, 1800, 3600, 7200, 14_400, 43_200, 86_400, 172_800, 345_600];
/** So many people by the end, most of them early. */
const rising = (n: number, last: number) => Array.from({ length: n }, (_, i) => Math.round(last * Math.sqrt(i / (n - 1))));
const pace = (clicked = 131, password = 41, reported = 63) => ({
  first_click: 60, half_of_clicks: 2280, first_password: 180, first_report: 1320, before_first_report: { clicked: 53, password: 10 }, without_time: 2,
  after_email: { seconds: SECONDS, clicked: rising(16, clicked), password: rising(16, password), reported: rising(16, reported) },
  days: { from: '2026-11-03T08:00:00Z', step: 3600, clicked: rising(96, clicked), password: rising(96, password), reported: rising(96, reported) },
});

/** No two of these texts may touch each other. */
async function apart(texts: Locator) {
  const boxes = (await Promise.all((await texts.all()).map(async (t) => ({ name: await t.textContent(), box: (await t.boundingBox())! }))));
  for (const [i, a] of boxes.entries())
    for (const b of boxes.slice(i + 1)) {
      const beside = a.box.x + a.box.width <= b.box.x || b.box.x + b.box.width <= a.box.x;
      const above = a.box.y + a.box.height <= b.box.y + 2 || b.box.y + b.box.height <= a.box.y + 2;
      expect(beside || above, `“${a.name}” and “${b.name}”`).toBe(true);
    }
}

test('how fast people were, in numbers and as charts', async ({ page, newPage, machine }) => {
  await madeUp(page, newPage, machine, { pace: pace() });
  const fast = part(page, 'How fast');
  await expect(fast).toContainText('1 minuteuntil the first click');
  await expect(fast).toContainText('38 minutesuntil half of the clicks');
  await expect(fast).toContainText('3 minutesuntil the first password');
  await expect(fast).toContainText('22 minutesuntil the first report');
  await expect(fast).toContainText('By then 53 people had clicked and 10 had given a password.');
  await expect(fast).toContainText('2 people are missing in “After the email”');

  // With the keyboard and with the mouse there is the same to read.
  const chart = page.getByRole('slider', { name: 'After the email' });
  const tip = fast.getByRole('tooltip');
  await expect(tip).toHaveCount(0);
  await chart.press('Home');
  await expect(tip).toHaveText('1 minute after the email0 clicked0 gave a password0 reported');
  for (let i = 0; i < 7; i++) await chart.press('ArrowRight');
  const read = `22 minutes after the email${rising(16, 131)[7]} clicked${rising(16, 41)[7]} gave a password${rising(16, 63)[7]} reported`;
  await expect(tip).toHaveText(read);
  await expect(chart).toHaveAttribute('aria-valuetext', /^22 minutes after the email: 89 clicked, /);
  const cross = Number(await chart.locator('.cross').getAttribute('x1'));
  await chart.press('Escape');
  await expect(tip).toHaveCount(0);
  const box = (await chart.boundingBox())!;
  await page.mouse.move(box.x + cross + 2, box.y + 60);
  await expect(tip).toHaveText(read);
  await page.mouse.move(box.x + box.width / 2, box.y - 200);
  await expect(tip).toHaveCount(0);
  // Days begin where the client is.
  const days = page.getByRole('slider', { name: 'Day by day' });
  await days.press('Home');
  await expect(tip).toHaveText(/^3 Nov, 09:00/);
  await expect(days.locator('.tick')).toHaveText(['3 Nov', '4 Nov', '5 Nov', '6 Nov', '7 Nov']);
  await days.press('Escape');

  await fast.getByRole('button', { name: 'Show the numbers as a table' }).click();
  const after = page.getByRole('table', { name: 'After the email' }).getByRole('row');
  await expect(after).toHaveCount(17);
  await expect(after.nth(8)).toHaveText(`22 minutes${rising(16, 131)[7]}${rising(16, 41)[7]}${rising(16, 63)[7]}`);
  await expect(page.getByRole('table', { name: 'Day by day' }).getByRole('row')).toHaveCount(97);
  await checkPhone(page);
});

test('charts can be saved as pictures, and what people chose, too', async ({ page, newPage, machine }) => {
  const people = [39, 31, 12];
  const choices = [
    {
      stage: { id: 'a', name: 'Questionnaire' }, label: 'How often do you work from home?', answers: 88, other: 0, empty: 6,
      choices: ['Three days or more', 'One or two days', 'Never'].map((text, i) => ({ text, people: people[i] })),
    },
    { stage: { id: 'a', name: 'Questionnaire' }, label: 'Country', answers: 40, other: 1, empty: 0, choices: Array.from({ length: 40 }, (_, n) => ({ text: `Country ${n}`, people: n === 30 ? 39 : 0 })) },
    { stage: { id: 'a', name: 'Questionnaire' }, label: 'Nobody was asked', answers: 0, other: 0, empty: 0, choices: [{ text: 'Yes', people: 0 }] },
  ];
  await madeUp(page, newPage, machine, { pace: pace(), choices });
  await expect(chosen(page, 'How often do you work from home?', 'Three days')).toHaveText('Three days or more3944%');
  await expect(chosen(page, 'How often do you work from home?', 'Left empty')).toHaveText('Left empty67%');
  await expect(part(page, 'How often do you work from home?')).toContainText('88 answers · Questionnaire');
  // A long list begins with what was chosen.
  const country = part(page, 'Country').getByRole('listitem');
  await expect(country.first()).toHaveText('Country 303998%');
  await expect(country).toHaveCount(13);
  await expect(country.last()).toHaveText('Something else13%');
  await part(page, 'Country').getByRole('button', { name: 'Show all 40' }).click();
  await expect(country).toHaveCount(41);
  await expect(page.getByText('Nobody was asked')).toHaveCount(0);
  await checkPhone(page);

  const picture = async (name: string) => {
    const [file] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: `Save “${name}” as a picture` }).click()]);
    expect(file.suggestedFilename()).toBe(`Remote work - ${name.replace('?', '')}.png`);
    const png = await readFile(await file.path());
    expect(png.subarray(1, 4).toString()).toBe('PNG');
    return png;
  };
  const light = await picture('After the email');
  expect(light.readUInt32BE(16)).toBeGreaterThanOrEqual(1600);
  const others = [await picture('Day by day'), await picture('How often do you work from home?'), await picture('How far people went')];
  for (const other of others) expect(other.readUInt32BE(16)).toBeGreaterThanOrEqual(1600);
  // In dark mode and on a phone it is the same picture: black on white.
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.locator('.v-theme--dark').first()).toBeVisible();
  expect((await picture('After the email')).equals(light)).toBe(true);
  const pixels = await page.evaluate(async (data) => {
    const bitmap = await createImageBitmap(new Blob([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))]));
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height).getContext('2d')!;
    canvas.drawImage(bitmap, 0, 0);
    const { data: all } = canvas.getImageData(0, 0, bitmap.width, bitmap.height);
    const found = new Set<string>();
    for (let i = 0; i < all.length; i += 4) found.add(`${all[i]},${all[i + 1]},${all[i + 2]}`);
    return { corner: [...all.slice(0, 4)], colours: ['118,118,118', '106,63,196', '0,128,92'].filter((c) => found.has(c)).length };
  }, light.toString('base64'));
  expect(pixels).toEqual({ corner: [255, 255, 255, 255], colours: 3 });
});

/** Where something is once it stays there: in a small window the menu at the side goes a moment later. */
async function settled(what: Locator) {
  let before = '';
  const stays = async () => {
    const now = JSON.stringify(await what.boundingBox());
    const same = now === before;
    before = now;
    return same;
  };
  await expect.poll(stays, { intervals: [150] }).toBe(true);
  return (await what.boundingBox())!;
}

test('nothing in a chart covers something else', async ({ page, newPage, machine }) => {
  // Lines that end at nearly the same height, or have one person.
  for (const numbers of [pace(41, 41, 40), pace(131, 2, 1), pace(1, 1, 1), pace(9500, 9400, 9450)]) {
    if (page.url() === 'about:blank') await madeUp(page, newPage, machine, { pace: numbers });
    else {
      await page.route('**/pace', (route) => route.fulfill({ json: numbers }));
      await page.reload();
    }
    for (const width of [1400, 700, 390]) {
      await page.setViewportSize({ width, height: 900 });
      for (const name of ['After the email', 'Day by day']) {
        const chart = page.getByRole('slider', { name });
        await expect(chart.locator('.end')).toHaveCount(3);
        const { x, width: wide } = await settled(chart);
        await expect.poll(async () => (await chart.locator('svg').boundingBox())!.width).toBeLessThanOrEqual(wide);
        for (const texts of [chart.locator('.end'), chart.locator('.tick'), chart.locator('.level')]) {
          await apart(texts);
          for (const text of await texts.all()) {
            const box = (await text.boundingBox())!;
            expect(box.x, `${width}: ${await text.textContent()}`).toBeGreaterThanOrEqual(x - 1);
            expect(box.x + box.width, `${width}: ${await text.textContent()}`).toBeLessThanOrEqual(x + wide + 1);
          }
        }
        expect(await chart.locator('.tick').count()).toBeGreaterThanOrEqual(2);
      }
      expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
    }
  }
});
