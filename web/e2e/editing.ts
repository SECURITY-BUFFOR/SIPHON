// What the tests of the page editor share.
import type { Locator, Page } from '@playwright/test';
import { api, expect, largeWindow, login, newAccounts, newScenario, type Client } from './helpers';

export const code = (page: Page, name = 'The page') => page.getByRole('textbox', { name, exact: true });
export const line = (page: Page, text: string) => page.locator('.cm-line:visible').filter({ hasText: text }).first();
export const part = (page: Page, name: string | RegExp) => page.getByRole('region', { name });
export const fields = (page: Page) => part(page, 'Fields on this page');
export const rules = (page: Page) => part(page, 'When the form is sent');
export const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });

export const frame = (page: Page) => page.frameLocator('iframe[title$=" as people see it"]');
export const panel = (page: Page) => part(page, /^Selected/);
export const view = (page: Page, name: 'Design' | 'Code' | 'Preview') => page.getByRole('group', { name: 'View' }).getByRole('button', { name }).click();

/** The files of a page beside its text. */
export const files = (page: Page) => page.getByRole('navigation', { name: 'Files', exact: true });
export const openFile = (page: Page, path: string) => files(page).getByRole('button', { name: path, exact: true }).click();

/** Types at the end of the line with this text. */
export async function type(page: Page, after: string, text: string) {
  await line(page, after).click();
  await page.keyboard.press('End');
  await page.keyboard.insertText(text);
}
export async function save(page: Page) {
  await button(page, 'Save').click();
  await expect(button(page, 'Save')).toBeDisabled();
}

export type Made = { company: Client; operator: Client['people'][number]; viewer: Client['people'][number]; admin: Page; scenario: string; stage: string; api: string; url: string };
/** An operator with a scenario of one page with this text. */
export async function world(page: Page, newPage: () => Promise<Page>, html: string): Promise<Made> {
  await largeWindow(page);
  const accounts = await newAccounts(newPage);
  await login(page, accounts.operator.username, accounts.operator.password);
  const scenario = await newScenario(page, accounts.company, 'Own pages');
  const { id } = await api(page, 'POST', `/api/v1${scenario}/import`, { name: 'Sign in', html });
  return { ...accounts, scenario, stage: id, api: `/api/v1${scenario}/stages/${id}`, url: `${scenario}/pages/${id}?view=code` };
}
export const LOGIN = '<h1>Sign in</h1>\n<form>\n<input name="user" aria-label="User">\n<input name="pass" type="password" aria-label="Pass">\n<button>Go on</button>\n</form>\n';

// ---- Design ----

export const DESIGN = `<!DOCTYPE html>
<html><head><title>Sign in</title><style>h1 { color: rgb(1, 2, 3) }</style></head>
<body>
<h1>Sign in</h1>
<p>Please <b>hurry</b>, {{first_name}}.</p>
<img src="img/logo.png" alt="Logo">
<form>
  <label for="user">User</label> <input id="user" name="user">
  <label for="pass">Pass</label> <input id="pass" name="pass" type="password">
  <button>Go on</button>
</form>
<a href="https://example.com/help">Help</a>
</body></html>
`;
/** A ready part, beside the page. */
export const block = (page: Page, name: string) => part(page, 'Blocks and layers').getByRole('button', { name, exact: true });
export const htmlOf = async (page: Page, made: Made) => (await api(page, 'GET', made.api)).html as string;
/** Selects the first element: a click in the first moment of a frame can miss everything in it. */
export async function select(page: Page, element: Locator, position?: { x: number; y: number }) {
  await expect(async () => {
    await element.click({ timeout: 2000, position });
    await expect(panel(page)).toBeVisible({ timeout: 2000 });
  }).toPass();
}
/** What is beside the selected element: what stands in it, how it looks, and what is on the whole page. */
export const tab = (page: Page, name: 'Element' | 'Style' | 'Page' | 'Email') => page.getByRole('tab', { name, exact: true }).click();
const LOOKS = /^(Text size|Line height|Letters apart|Width|Height|At most|Space|Border|Corners|Columns|Order|Colour of the code)/;
/** Leaves a field, which tells what was typed. */
export async function enter(page: Page, name: string, value: string) {
  await tab(page, LOOKS.test(name) ? 'Style' : 'Element');
  const field = panel(page).getByLabel(name, { exact: true });
  await field.fill(value);
  await field.press('Tab');
}
/** Begins to type in a text on the page, at its end. `position`: where nothing else stands in it. */
export async function write(page: Page, element: Locator, position?: { x: number; y: number }) {
  await expect(async () => {
    await element.dblclick({ timeout: 2000, position });
    await expect(frame(page).locator('[contenteditable=true]')).toBeVisible({ timeout: 2000 });
  }).toPass();
  await page.keyboard.press('Control+End');
}
/** Where it is, once it no longer moves. */
export async function still(element: Locator) {
  // A page that changes is written anew.
  await expect(() => element.scrollIntoViewIfNeeded({ timeout: 1000 })).toPass();
  let before = '';
  for (;;) {
    const box = await element.boundingBox();
    if (box && JSON.stringify(box) === before) return box;
    before = JSON.stringify(box);
    await element.page().waitForTimeout(60);
  }
}
/** Drags with the mouse from the middle of one place to a point of another: `[0.5, 0]` is the middle of its upper edge. */
export async function drag(page: Page, from: Locator, to: Locator | [number, number], [right, down]: [number, number] = [0.5, 0.5], release = true) {
  const start = await still(from);
  await page.mouse.move(start.x + start.width / 2, start.y + start.height / 2);
  await page.mouse.down();
  const end = Array.isArray(to) ? null : (await to.boundingBox())!;
  const [x, y] = end ? [end.x + end.width * right, end.y + end.height * down] : (to as [number, number]);
  await page.mouse.move(x, y, { steps: 8 });
  // The page answers before the button is let go of.
  await page.waitForTimeout(50);
  if (release) await page.mouse.up();
}
