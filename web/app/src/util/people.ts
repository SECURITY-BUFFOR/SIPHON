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
