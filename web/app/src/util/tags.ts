import { plain } from '@/composables/groups';

/** What SIPHON offers before anybody made up a tag. */
const COMMON = ['Awareness', 'Delivery', 'Finance', 'HR', 'IT support', 'Phishing', 'Spear phishing', 'Survey'];

type Tagged = { tags: string[] };
const byName = (a: string, b: string) => a.localeCompare(b);

/** The ones in use and the common ones, each in one spelling. */
export function offered(used: string[]): string[] {
  const each = new Map([...COMMON, ...used].map((tag) => [plain(tag), tag]));
  return [...each.values()].sort(byName);
}
/** Each once, in the spelling that is known already. */
export function known(tags: string[], offers: string[]): string[] {
  const names = new Map(offers.map((tag) => [plain(tag), tag]));
  const each = new Map(tags.filter((tag) => plain(tag)).map((tag) => [plain(tag), names.get(plain(tag)) ?? tag.trim().replace(/\s+/g, ' ')]));
  return [...each.values()];
}
/** The tags of these scenarios, with how many have each. */
export function counted(all: Tagged[]): { tag: string; count: number }[] {
  const each = new Map<string, { tag: string; count: number }>();
  for (const tag of all.flatMap((s) => s.tags)) {
    const one = each.get(plain(tag)) ?? { tag, count: 0 };
    one.count += 1;
    each.set(plain(tag), one);
  }
  return [...each.values()].sort((a, b) => byName(a.tag, b.tag));
}
const has = (tags: string[], tag: string) => tags.some((t) => plain(t) === plain(tag));
/** Whether a scenario has all of the chosen ones. */
export const fits = (s: Tagged, chosen: string[]) => chosen.every((tag) => has(s.tags, tag));
export const isChosen = (chosen: string[], tag: string) => has(chosen, tag);
export const toggled = (chosen: string[], tag: string) => (has(chosen, tag) ? chosen.filter((t) => plain(t) !== plain(tag)) : [...chosen, tag]);
