import { ref, watch } from 'vue';
import { api } from '@/api/client';
import type { Group, Known, RuleTest } from '@/api/types';

export type Groups = Record<Known, Group[]> & { people: number };

/** The departments and positions of the people in a company, from the moment somebody needs them. */
export function useGroups(company: () => string | undefined, needed: () => boolean) {
  const groups = ref<Groups | null>(null);
  const failed = ref(false);
  watch(
    [company, needed],
    async ([id, now]) => {
      if (!id || !now || groups.value) return;
      type Answer = { people: number; departments: Group[]; positions: Group[] };
      // Without them the names can still be typed.
      const all = await api<Answer>('GET', `/api/v1/companies/${id}/groups`).catch(() => null);
      failed.value = !all;
      if (all) groups.value = { people: all.people, department: all.departments, position: all.positions };
    },
    { immediate: true },
  );
  return { groups, failed };
}

/** A name as it is compared. */
export const plain = (name: string) => name.trim().replace(/\s+/g, ' ').toLowerCase();
export const people = (n: number) => (n === 1 ? '1 person' : `${n.toLocaleString('en')} people`);

/** How many people such a rule fits, and which of its names nobody has. */
export function fitting(test: RuleTest, person: Known, groups: Groups): { people: number; unknown: string[] } {
  const all = groups[person];
  const count = (some: Group[]) => some.reduce((sum, g) => sum + g.people, 0);
  if (test.is === 'one_of') {
    const names = new Map(test.value.map((v) => [plain(v), v]));
    const fits = all.filter((g) => names.has(plain(g.name)));
    for (const g of fits) names.delete(plain(g.name));
    return { people: count(fits), unknown: [...names.values()] };
  }
  const fits = test.is === 'contains' ? all.filter((g) => plain(g.name).includes(plain(test.value))) : all;
  return { people: test.is === 'empty' ? groups.people - count(all) : count(fits), unknown: [] };
}
