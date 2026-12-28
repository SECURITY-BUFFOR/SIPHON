import { ref, watch } from 'vue';
import { api } from '@/api/client';
import type { Group, Known, RuleTest } from '@/api/types';

export type Groups = Record<Known, Group[]> & { people: number };

/** The departments and positions of the people in a company, from the moment somebody needs them. */
export function useGroups(company: () => string | undefined, needed: () => boolean) {
  const groups = ref<Groups | null>(null);
  watch(
    [company, needed],
    async ([id, now]) => {
      if (!id || !now || groups.value) return;
      type Answer = { people: number; departments: Group[]; positions: Group[] };
      // Without them the names can still be typed.
      const all = await api<Answer>('GET', `/api/v1/companies/${id}/groups`).catch(() => null);
      if (all) groups.value = { people: all.people, department: all.departments, position: all.positions };
    },
    { immediate: true },
  );
  return groups;
}

const plain = (name: string) => name.trim().replace(/\s+/g, ' ').toLowerCase();
export const isSameName = (a: string, b: string) => plain(a) === plain(b);

/** How many people such a rule fits. */
export function fitting(test: RuleTest, person: Known, groups: Groups): number {
  const count = (fits: (name: string) => boolean) => groups[person].filter((g) => fits(g.name)).reduce((all, g) => all + g.people, 0);
  if (test.is === 'one_of') return count((name) => test.value.some((v) => isSameName(v, name)));
  if (test.is === 'contains') return count((name) => plain(name).includes(plain(test.value)));
  return test.is === 'empty' ? groups.people - count(() => true) : count(() => true);
}
