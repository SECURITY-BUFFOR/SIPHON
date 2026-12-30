import type { PersonPart } from '@/api/types';

export const PARTS: { value: PersonPart; title: string }[] = [
  { value: 'email', title: 'Email address' },
  { value: 'first_name', title: 'First name' },
  { value: 'last_name', title: 'Last name' },
  { value: 'department', title: 'Department' },
  { value: 'position', title: 'Position' },
  { value: 'extra', title: 'Other information' },
  { value: 'ignore', title: 'Leave out' },
];
export const count = (n: number) => (n === 1 ? '1 person' : `${n.toLocaleString('en')} people`);

/** Excel separates cells with a semicolon in countries that write 1,5. */
export const separator = () => (Intl.NumberFormat().format(1.5).includes(',') ? ';' : ',');

const EXAMPLE = [
  ['email', 'first name', 'last name', 'department', 'position', 'office'],
  ['anna.kowalska@example.com', 'Anna', 'Kowalska', 'Finance', 'Accountant', 'Warsaw'],
  ['john.smith@example.com', 'John', 'Smith', 'IT', 'Administrator', 'London'],
];
/** With the mark by which Excel knows that this is UTF-8. */
export const example = () => new Blob(['\ufeff', ...EXAMPLE.map((row) => `${row.join(separator())}\r\n`)], { type: 'text/csv' });
