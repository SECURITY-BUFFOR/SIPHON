import type { Page } from '@playwright/test';
import { api, checkPhone, expect, login, newAccounts, newScenario, test } from './helpers';

const drawing = (page: Page) => page.getByRole('list', { name: 'Ways through the pages' });
const boxes = (page: Page) => drawing(page).locator('> li');
const show = (page: Page, name: string) => page.getByRole('group', { name: 'Show pages as' }).getByRole('button', { name }).click();
const ASK = '<form><label>Where <input name="home"></label><label>Code <input name="code"></label><button>Go</button></form>';

/** Lines that run through a box, and boxes or words that lie over each other. */
const collisions = (page: Page) =>
  drawing(page).evaluate((list) => {
    const from = list.getBoundingClientRect();
    const place = (e: Element) => {
      const r = e.getBoundingClientRect();
      return { left: r.left - from.left, right: r.right - from.left, top: r.top - from.top, bottom: r.bottom - from.top, text: e.textContent ?? '' };
    };
    const boxes = [...list.querySelectorAll('.box')].map(place);
    const words = [...list.querySelectorAll('.say')].map(place);
    const found: string[] = [];
    for (const path of list.parentElement!.querySelectorAll<SVGPathElement>('path.way')) {
      for (let at = 0; at < path.getTotalLength(); at += 3) {
        const { x, y } = path.getPointAtLength(at);
        const hit = boxes.find((b) => x > b.left + 2 && x < b.right - 2 && y > b.top + 2 && y < b.bottom - 2);
        if (hit) found.push(`a line in ${hit.text}`);
      }
    }
    const all = [...boxes, ...words];
    all.forEach((a, i) => {
      const over = all.slice(i + 1).find((b) => a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1);
      if (over) found.push(`${a.text} over ${over.text}`);
    });
    return [...new Set(found)];
  });

test('the ways through the pages are drawn', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const url = await newScenario(page, company, 'Survey', 'example');
  await page.goto(url);
  await show(page, 'Ways');
  await expect(boxes(page)).toHaveCount(5);
  await expect(boxes(page).nth(0)).toContainText('Email');
  await expect(boxes(page).nth(1)).toContainText('Questionnaire');
  await expect(boxes(page).nth(2)).toContainText('“Password” is empty: asks again');
  await expect(boxes(page).nth(4)).toContainText('The end');
  await expect(boxes(page).nth(4)).toContainText('People stay on the last page');
  expect(await collisions(page)).toEqual([]);
  await checkPhone(page);

  // It is still there after a look at a page. A rule opens with mouse and keyboard.
  await boxes(page).nth(1).getByRole('link', { name: 'Questionnaire' }).click();
  await expect(page.getByRole('heading', { name: 'Questionnaire' })).toBeVisible();
  await page.goBack();
  const rule = boxes(page).nth(2).getByRole('link', { name: /“Password” is empty/ });
  await rule.click();
  const opened = page.getByRole('region', { name: 'When the form is sent' }).getByRole('listitem').first();
  await expect(opened).toBeFocused();
  await page.goBack();
  await rule.focus();
  await page.keyboard.press('Enter');
  await expect(opened).toBeFocused();
  await page.goBack();
  await show(page, 'List');
  await expect(page.getByRole('list', { name: 'Pages' })).toBeVisible();
});

test('a page that nobody gets to is seen', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const url = await newScenario(page, company, 'Left out');
  const ids: string[] = [];
  for (const name of ['Ask', 'Old page', 'Thank you']) ids.push((await api(page, 'POST', `/api/v1${url}/import`, { name, html: ASK })).id);
  const to = (is: string) => ({ field: 'home', test: { is }, then: { do: 'go_to', stage: ids[2] } });
  await api(page, 'PATCH', `/api/v1${url}/stages/${ids[0]}`, { version: 1, rules: [to('empty'), to('not_empty')] });
  await api(page, 'PATCH', `/api/v1${url}`, { redirect_url: 'https://www.example.com/' });
  await page.goto(url);
  const line = page.getByRole('list', { name: 'Pages' }).getByRole('listitem');
  await expect(line.nth(1)).toContainText('Nobody gets here');
  await expect(line.nth(0)).not.toContainText('Nobody gets here');
  await show(page, 'Ways');
  await expect(boxes(page).nth(2)).toContainText('Nobody gets here');
  await expect(boxes(page).nth(4)).toContainText('www.example.com');
  await expect(boxes(page).nth(1).getByRole('link', { name: '“Where” is filled in: go to “Thank you”' })).toBeVisible();
  expect(await collisions(page)).toEqual([]);
  await page.reload();
  await expect(drawing(page)).toBeVisible();
});

test('a large scenario stays readable', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  const url = await newScenario(page, company, 'Large');
  const ids: string[] = [];
  for (let i = 0; i < 20; i++) ids.push((await api(page, 'POST', `/api/v1${url}/import`, { name: `Page ${i + 1} with quite a long name that says what it is about`, html: ASK })).id);
  await Promise.all(
    ids.map((id, i) => {
      const rules = Array.from({ length: 20 }, (_, n) => ({
        field: n % 2 ? 'home' : 'code',
        test: { is: 'equals', value: `an answer that needs a lot of room, number ${n}` },
        then: n === 7 ? { do: 'ask_again', message: 'Try again' } : n === 8 ? { do: 'finish' } : { do: 'go_to', stage: ids[(i + n * 3 + 1) % 20] },
      }));
      return api(page, 'PATCH', `/api/v1${url}/stages/${id}`, { version: 1, rules });
    }),
  );
  await page.goto(`${url}?view=ways`);
  await expect(boxes(page)).toHaveCount(22);
  expect(await collisions(page)).toEqual([]);
  await checkPhone(page);
});
