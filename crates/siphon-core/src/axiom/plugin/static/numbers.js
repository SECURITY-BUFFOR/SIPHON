// The numbers of campaigns in the fields of a report, as far as its design has fields for them.
import { escaped } from './findings.js';

const isObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);

/** The value as this field takes it; `undefined` when it does not fit in there. */
function suited(value, field) {
  if (Array.isArray(value)) {
    const all = field.type === 'list' && field.items ? value.map((one) => suited(one, field.items)) : [undefined];
    return all.includes(undefined) ? undefined : all;
  }
  if (isObject(value)) {
    if (field.type !== 'object') return undefined;
    const parts = (field.properties ?? []).filter((f) => Object.hasOwn(value, f.id)).map((f) => [f.id, suited(value[f.id], f)]);
    return Object.fromEntries(parts.filter(([, part]) => part !== undefined));
  }
  if (!['number', 'string', 'markdown', 'date'].includes(field.type)) return undefined;
  if (value === null) return null;
  if (field.type === 'number') return typeof value === 'number' ? value : undefined;
  if (field.type === 'date') return /^\d{4}-\d\d-\d\d$/.test(value) ? value : undefined;
  return field.type === 'markdown' ? escaped(String(value)) : String(value);
}

/** The sections of a design that get numbers, each with the new values of its fields. */
export function numbersFor(numbers, sections) {
  const all = sections.map(({ id, fields }) => {
    const known = fields.filter((f) => Object.hasOwn(numbers, f.id)).map((f) => [f.id, suited(numbers[f.id], f)]);
    return { id, data: Object.fromEntries(known.filter(([, value]) => value !== undefined)) };
  });
  return all.filter(({ data }) => Object.keys(data).length);
}

/** Whether nobody has put anything in there. Zero is something. */
export const isBlank = (value) => value === null || value === undefined || value === '' || (typeof value === 'object' && Object.values(value).every(isBlank));

export function isSame(a, b) {
  if (a === null || b === null || typeof a !== 'object' || typeof b !== 'object') return a === b;
  const [mine, other] = [Object.keys(a), Object.keys(b)];
  return Array.isArray(a) === Array.isArray(b) && mine.length === other.length && mine.every((key) => Object.hasOwn(b, key) && isSame(a[key], b[key]));
}
