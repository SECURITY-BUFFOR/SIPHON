import type { Page } from '@playwright/test';
import { checkPhone, enableAdmin, expect, login, test } from './helpers';
import { LOGIN, part, world } from './editing';

const command = (version: string) => `deploy/update.sh --image ghcr.io/security-buffor/siphon:${version}`;

/** From now on the server says that this version is out; without one it says that there is none. */
async function newest(page: Page, version: () => string | null) {
  await page.route('**/api/public/utils/settings', async (route) => {
    const response = await route.fetch();
    const update = version() && { version: version(), running: '0.9.1', command: command(version()!) };
    await route.fulfill({ response, json: { ...(await response.json()), update } });
  });
}
const alert = (page: Page) => part(page, 'New version');
/** All of the text is inside the bar, also on the narrowest phone. */
async function allOfItShows(page: Page) {
  const size = page.viewportSize()!;
  for (const width of [320, 390, 700, 960, 1280]) {
    await page.setViewportSize({ width, height: 844 });
    const hidden = () => alert(page).evaluate((bar) => {
      const [text, box] = [bar.querySelector('p')!, bar].map((e) => e.getBoundingClientRect());
      return Math.ceil(Math.max(box.top - text.top, text.bottom - box.bottom, text.right - box.right, 0));
    });
    await expect.poll(hidden, { message: `at a width of ${width}` }).toBe(0);
  }
  await page.setViewportSize(size);
}
/** How far the page can be scrolled down. */
const below = (page: Page) => page.evaluate(() => document.documentElement.scrollHeight - window.innerHeight);

test('an administrator is told what to run when a new version is out', async ({ page }) => {
  await login(page);
  // This server does not ask GitHub, so there is nothing to say.
  await expect(page.getByRole('heading', { name: 'Companies' })).toBeVisible();
  await expect(alert(page)).toHaveCount(0);

  let version = '99.0.0';
  await newest(page, () => version);
  await page.reload();
  await expect(alert(page)).toContainText('Version 99.0.0 is available. This server runs 0.9.1. To update, run deploy/update.sh --image ghcr.io/security-buffor/siphon:99.0.0 on the server.');
  const how = alert(page).getByRole('link', { name: 'How to update' });
  await allOfItShows(page);
  await expect(how).toHaveAttribute('href', 'https://siphon.securitybuffor.com/docs/setup/updates/');
  await checkPhone(page);

  await alert(page).getByRole('button', { name: 'Hide until the next version' }).click();
  await expect(alert(page)).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Companies' })).toBeVisible();
  await expect(alert(page)).toHaveCount(0);
  version = '99.0.1';
  await page.reload();
  await expect(alert(page)).toContainText('Version 99.0.1 is available.');
});

test('after Run now the alert appears by itself', async ({ page }) => {
  let version: string | null = null;
  await newest(page, () => version);
  await login(page);
  await enableAdmin(page);
  await page.goto('/admin/tasks');
  const task = page.getByRole('row').filter({ hasText: 'Check updates' });
  await expect(task).toContainText('1 day');
  await expect(alert(page)).toHaveCount(0);
  version = '99.0.0';
  await task.getByRole('button', { name: 'Run now' }).click();
  await expect(alert(page)).toBeVisible();
});

test('the editor keeps its place under the alert', async ({ page, newPage }) => {
  await newest(page, () => '99.0.0');
  const { url } = await world(page, newPage, LOGIN);
  await page.goto(url);
  await expect(page.getByRole('textbox', { name: 'The page', exact: true })).toBeVisible();
  await expect(alert(page)).toBeVisible();
  expect(await below(page)).toBeLessThanOrEqual(0);
  await alert(page).getByRole('button', { name: 'Hide until the next version' }).click();
  await expect(alert(page)).toHaveCount(0);
  await expect.poll(() => page.locator('.v-main').evaluate((m) => m.lastElementChild!.getBoundingClientRect().bottom - window.innerHeight)).toBe(0);
});
