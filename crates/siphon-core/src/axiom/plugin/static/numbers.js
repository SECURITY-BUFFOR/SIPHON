// The numbers and the scenarios of campaigns in the fields of a report, as far as its design has fields for them.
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
  if (!['number', 'string', 'markdown', 'date', 'boolean'].includes(field.type)) return undefined;
  if (value === null) return null;
  if (field.type === 'number') return typeof value === 'number' ? value : undefined;
  if (field.type === 'boolean') return typeof value === 'boolean' ? value : undefined;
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

/** What SIPHON knows of a scenario and of its pages. Everything else in there is from somebody else. */
const SENT = ['name', 'sender', 'subject', 'attachments', 'address', 'pages', 'end'];
const SENT_OF_PAGE = ['name', 'asks', 'fields', 'ways', 'goes_on'];

const ownOf = (item, sent) => Object.fromEntries(Object.entries(item).filter(([key]) => !sent.includes(key)));
/** Campaigns that went the same way are one scenario, with all of their names. */
const names = (scenario) => String(scenario.name ?? '').split(', ').filter(Boolean);

/** For each of `items` the one that it was in `before`: the first of `ways` to recognise it counts. */
function partners(items, before, ways) {
  const found = items.map(() => undefined);
  for (const isIt of ways) {
    items.forEach((item, n) => {
      found[n] ??= before.find((other, at) => !found.includes(other) && isIt(item, other, n === at));
    });
  }
  return found;
}

/**
 * The scenarios with what somebody put in there before, such as screenshots, and the names of what would be
 * lost: scenarios that are not among these, and pages with something in them that are gone.
 */
export function keepOwn(scenarios, before) {
  const old = (before ?? []).filter((one) => !isBlank(one));
  const sameName = (a, b) => a.name === b.name;
  const known = partners(scenarios, old, [sameName, (a, b) => names(a).some((name) => names(b).includes(name))]);
  const lost = old.filter((one) => !known.includes(one)).map((one) => one.name || 'one without a name');
  const list = scenarios.map((scenario, n) => {
    if (!known[n]) return scenario;
    const pages = known[n].pages ?? [];
    // One with another name at the same place, which asks for the same, was renamed.
    const kept = partners(scenario.pages ?? [], pages, [sameName, (a, b, isAtSamePlace) => isAtSamePlace && a.asks === b.asks]);
    const gone = pages.filter((page) => !kept.includes(page) && !isBlank(ownOf(page, SENT_OF_PAGE)));
    lost.push(...gone.map((page) => `${page.name} (${scenario.name})`));
    const own = { ...scenario, ...ownOf(known[n], SENT) };
    return scenario.pages ? { ...own, pages: scenario.pages.map((page, at) => ({ ...page, ...ownOf(kept[at] ?? {}, SENT_OF_PAGE) })) } : own;
  });
  return { list, lost };
}
