import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { api, checkPhone, expect, login, newAccounts, pick, test } from './helpers';

const csv = (name: string, text: string) => ({ name, mimeType: 'text/csv', buffer: Buffer.from(text) });
const people = (page: Page) => page.getByRole('table', { name: 'People' }).locator('tbody').getByRole('row');
const dialog = (page: Page) => page.getByRole('dialog');

test('an operator imports people and keeps the list up to date', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await page.goto(`/companies/${company.id}`);
  await page.getByRole('navigation', { name: 'Company' }).getByRole('link', { name: 'People' }).click();
  await expect(page.getByText('No lists yet.')).toBeVisible();
  await expect(page.getByRole('navigation', { name: 'Breadcrumb' })).toContainText('People');
  await page.getByRole('button', { name: 'New list' }).click();
  await page.getByLabel('Name', { exact: true }).fill('Head office');
  await page.getByRole('button', { name: 'Create' }).click();
  await expect(page.getByRole('heading', { name: 'Head office' })).toBeVisible();
  await expect(page.getByText('Nobody is on this list yet.')).toBeVisible();
  await checkPhone(page);

  await page.getByRole('button', { name: 'Import' }).click();
  await dialog(page).getByLabel('CSV file').setInputFiles({ name: 'staff.xlsx', mimeType: 'application/zip', buffer: Buffer.from('PK\x03\x04') });
  await expect(dialog(page).getByText(/Save it as CSV/)).toBeVisible();
  const file = 'E-mail;Imię;Nazwisko;Zespół;Biuro\nanna@acme.com;Anna;Kowalska;Finanse;Warszawa\nnobody;X;Y;Z;W\njan@acme.com;Jan;Nowak;IT;Gdańsk\n';
  await dialog(page).getByLabel('CSV file').setInputFiles(csv('staff.csv', file));
  await expect(dialog(page).getByText('2 people come onto the list.')).toBeVisible();
  await expect(dialog(page).getByText('“nobody” is not an email address.')).toBeVisible();
  await expect(dialog(page).getByRole('combobox', { name: 'Imię' })).toHaveValue('First name');
  // SIPHON cannot know that a team is a department.
  await expect(dialog(page).getByRole('combobox', { name: 'Zespół' })).toHaveValue('Other information');
  await pick(dialog(page).getByRole('combobox', { name: 'Zespół' }), 'Department');
  await expect(dialog(page).getByText('2 people come onto the list.')).toBeVisible();
  await checkPhone(page);
  await dialog(page).getByRole('button', { name: 'Import' }).click();
  await expect(people(page)).toHaveCount(2);
  await expect(people(page).nth(0)).toContainText('Anna Kowalska');
  await expect(people(page).nth(0)).toContainText('Finanse');
  await checkPhone(page);

  await page.getByPlaceholder('Search').fill('gdańsk');
  await expect(people(page)).toHaveCount(1);
  await expect(people(page).nth(0)).toContainText('jan@acme.com');
  await page.getByPlaceholder('Search').fill('');
  await expect(people(page)).toHaveCount(2);

  // Jan left, Ewa is new.
  await page.getByRole('button', { name: 'Import' }).click();
  await dialog(page).getByLabel('CSV file').setInputFiles(csv('staff.csv', 'email,last name\nanna@acme.com,Lis\newa@acme.com,Wrona\n'));
  await expect(dialog(page).getByText('1 person comes onto the list. 1 person changes.')).toBeVisible();
  await dialog(page).getByLabel('Take 1 person off the list who is not in the file').check();
  await dialog(page).getByRole('button', { name: 'Import' }).click();
  await expect(people(page).nth(0)).toContainText('Anna Lis');
  await expect(people(page).nth(1)).toContainText('Wrona');
  await expect(people(page)).toHaveCount(2);

  await page.getByRole('button', { name: 'Add person' }).click();
  await dialog(page).getByLabel('Email address').fill('anna@acme.com');
  await dialog(page).getByRole('button', { name: 'Add' }).click();
  await expect(dialog(page).getByText('This person is on the list already.')).toBeVisible();
  await dialog(page).getByLabel('Email address').fill('ola@acme.com');
  await dialog(page).getByLabel('First name').fill('Ola');
  await checkPhone(page);
  await dialog(page).getByRole('button', { name: 'Add' }).click();
  await expect(people(page)).toHaveCount(3);
  await page.getByRole('button', { name: 'Change ola@acme.com' }).click();
  // The dialog puts the cursor into its first field.
  await expect(dialog(page).getByLabel('Email address')).toBeFocused();
  await dialog(page).getByLabel('Department').fill('HR');
  await dialog(page).getByRole('button', { name: 'Save' }).click();
  await expect(people(page).filter({ hasText: 'ola@acme.com' })).toContainText('HR');
  await page.getByRole('button', { name: 'Take ola@acme.com off the list' }).click();
  await dialog(page).getByRole('button', { name: 'Take off' }).click();
  await expect(people(page)).toHaveCount(2);

  await page.getByRole('button', { name: 'More about this list' }).click();
  await page.getByRole('menuitem', { name: 'Rename' }).click();
  await dialog(page).getByLabel('Name', { exact: true }).fill('Everybody');
  await dialog(page).getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('heading', { name: 'Everybody' })).toBeVisible();
  await page.getByRole('button', { name: 'More about this list' }).click();
  await page.getByRole('menuitem', { name: 'Delete' }).click();
  await dialog(page).getByRole('button', { name: 'Delete' }).click();
  await expect(page.getByText('No lists yet.')).toBeVisible();
});

for (const [locale, separator] of [['en-US', ','], ['pl-PL', ';']] as const)
  test.describe(`where numbers are written as in ${locale}`, () => {
    test.use({ locale });
    test('the example can be filled in, and a list can be saved and imported again', async ({ page, newPage }) => {
      const { company, operator } = await newAccounts(newPage);
      await login(page, operator.username, operator.password);
      const lists = await Promise.all(['Staff', 'Copy'].map((name) => api(page, 'POST', `/api/v1/companies/${company.id}/lists`, { name })));
      const saved = async (button: string) => {
        const wait = page.waitForEvent('download');
        await page.getByRole('button', { name: button }).click();
        const file = await wait;
        return { name: file.suggestedFilename(), text: await readFile(await file.path(), 'utf8') };
      };
      await page.goto(`/lists/${lists[0].id}`);
      await page.getByRole('button', { name: 'Import' }).click();
      const example = await saved('Download an example');
      expect(example.name).toBe('people-example.csv');
      expect(example.text.split('\r\n')[0]).toBe('\ufeff' + ['email', 'first name', 'last name', 'department', 'position', 'office'].join(separator));
      await dialog(page).getByLabel('CSV file').setInputFiles(csv('people.csv', example.text));
      await expect(dialog(page).getByText('2 people come onto the list.')).toBeVisible();
      for (const [column, part] of [['department', 'Department'], ['position', 'Position'], ['office', 'Other information']])
        await expect(dialog(page).getByRole('combobox', { name: column })).toHaveValue(part);
      await dialog(page).getByRole('button', { name: 'Import' }).click();
      await expect(people(page)).toHaveCount(2);

      const list = await saved('Export');
      expect(list.name).toMatch(/^Staff \d{4}-\d\d-\d\d\.csv$/);
      expect(list.text.trim().split('\r\n').sort()).toEqual(example.text.trim().split('\r\n').sort());
      await page.goto(`/lists/${lists[1].id}`);
      await page.getByRole('button', { name: 'Import' }).click();
      await dialog(page).getByLabel('CSV file').setInputFiles(csv('list.csv', list.text));
      await expect(dialog(page).getByText('2 people come onto the list.')).toBeVisible();
    });
  });

test('a viewer sees lists and cannot change them', async ({ page, newPage }) => {
  const { company, operator, viewer } = await newAccounts(newPage);
  const other = await newPage();
  await login(other, operator.username, operator.password);
  const { id } = await api(other, 'POST', `/api/v1/companies/${company.id}/lists`, { name: 'Staff' });
  await api(other, 'POST', `/api/v1/lists/${id}/people`, { email: 'anna@acme.com' });
  await login(page, viewer.username, viewer.password);
  await page.goto(`/companies/${company.id}/lists`);
  await expect(page.getByRole('row').filter({ hasText: 'Staff' })).toContainText('1');
  await expect(page.getByRole('button', { name: 'New list' })).toHaveCount(0);
  await page.getByRole('link', { name: 'Staff' }).click();
  await expect(people(page)).toHaveCount(1);
  await expect(page.getByRole('button', { name: /Import|Add person|Change|Take|More about/ })).toHaveCount(0);
  // Whoever sees results may save files.
  await expect(page.getByRole('button', { name: 'Export' })).toBeVisible();
  await checkPhone(page);
});

test('a list is made once, however often somebody presses Enter', async ({ page, newPage }) => {
  const { company, operator } = await newAccounts(newPage);
  await login(page, operator.username, operator.password);
  await page.route(`**/companies/${company.id}/lists`, async (route) => {
    if (route.request().method() === 'POST') await page.waitForTimeout(500);
    await route.continue();
  });
  await page.goto(`/companies/${company.id}/lists`);
  await page.getByRole('button', { name: 'New list' }).click();
  const name = dialog(page).getByLabel('Name');
  await name.fill('All staff');
  await name.press('Enter');
  await name.press('Enter');
  await expect(page).toHaveURL(/\/lists\/[^/]+$/);
  await page.waitForTimeout(700);
  expect(await api(page, 'GET', `/api/v1/companies/${company.id}/lists`)).toHaveLength(1);
  // The path at the top begins with the companies, and so does the navigation.
  await expect(page.locator('.v-navigation-drawer').getByRole('link', { name: 'Companies' })).toHaveClass(/v-list-item--active/);
});
