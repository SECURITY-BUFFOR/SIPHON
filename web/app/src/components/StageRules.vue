<template>
  <section aria-labelledby="rules" class="part">
    <h2 id="rules" class="ax-h3">When the form is sent</h2>
    <ol v-if="rules.length" class="plain">
      <li v-for="(r, i) in rules" :key="i" :ref="(e) => i === open && keep(e as HTMLElement | null)" :tabindex="i === open ? -1 : undefined">
        <template v-if="readonly">{{ ruleText(r, { fields }, stages) }}</template>
        <template v-else>
          <div class="rule">
            <span>If</span>
            <v-select :model-value="subject(r)" aria-label="Field" :items="subjects(r)" density="compact" hide-details @update:model-value="(of: string) => about(i, of)" />
            <v-select :model-value="r.test.is" aria-label="Test" :items="tests(r)" density="compact" hide-details @update:model-value="(is: Is) => set(i, { test: test(is, valueOf(r)) })" />
            <v-combobox
              v-if="r.test.is === 'one_of' && 'person' in r"
              :model-value="r.test.value"
              :aria-label="`${KNOWN[r.person]}s`"
              :placeholder="r.test.value.length ? undefined : 'Choose, or type a name'"
              :items="groups?.[r.person] ?? []"
              item-title="name"
              item-value="name"
              :item-props="(g: Group) => ({ subtitle: people(g.people) })"
              :return-object="false"
              multiple
              chips
              closable-chips
              density="compact"
              hide-details
              class="wide"
              @update:model-value="(names: string[]) => set(i, { test: { is: 'one_of', value: apart(names) } })"
            />
            <v-text-field v-else-if="'value' in r.test" :model-value="r.test.value" aria-label="Value" density="compact" hide-details class="wide" @change="(e: Event) => set(i, { test: test(r.test.is, typed(e)) })" />
            <span class="wide">then</span>
            <v-select :model-value="leads(r)" aria-label="Then" :items="places(r)" density="compact" hide-details class="wide" @update:model-value="(to: string) => set(i, { then: then(to, messageOf(r)) })" />
            <v-text-field v-if="r.then.do === 'ask_again'" :model-value="r.then.message" aria-label="Message" placeholder="What people read then" density="compact" hide-details class="wide" @change="(e: Event) => set(i, { then: then('ask_again', typed(e)) })" />
          </div>
          <div class="d-flex justify-end">
            <v-btn icon="mdi-arrow-up" size="x-small" variant="text" :aria-label="`Move rule ${i + 1} up`" :disabled="i === 0" @click="move(i, -1)" />
            <v-btn icon="mdi-arrow-down" size="x-small" variant="text" :aria-label="`Move rule ${i + 1} down`" :disabled="i === rules.length - 1" @click="move(i, 1)" />
            <v-btn icon="mdi-delete-outline" size="x-small" variant="text" :aria-label="`Remove rule ${i + 1}`" @click="emit('change', rules.filter((_, n) => n !== i))" />
          </div>
        </template>
        <p v-if="whom(r)" class="muted">{{ whom(r) }}</p>
        <div v-for="p in problems.filter((x) => x.rule === i)" :key="p.text" class="ax-problem">{{ p.text }}</div>
      </li>
    </ol>
    <p class="muted">{{ follows }}</p>
    <v-btn v-if="!readonly && (fields.length || hasForm)" variant="outlined" size="small" prepend-icon="mdi-plus" @click="add">Add rule</v-btn>
  </section>
</template>

<script setup lang="ts">
import { computed, onMounted } from 'vue';
import type { Group, Known, PageProblem, Rule, RuleTest, RuleThen, StageField, StageShort } from '@/api/types';
import { fitting, isSameName, useGroups } from '@/composables/groups';
import { isSecret, KNOWN, ruleText } from '@/util/scenario';

const props = defineProps<{
  rules: Rule[];
  fields: StageField[];
  /** All pages of the scenario, and which of them this is. */
  stages: StageShort[];
  here: string;
  redirect: string | null;
  hasForm: boolean;
  problems: PageProblem[];
  readonly?: boolean;
  /** The number of the rule that somebody came for. */
  open?: number;
  /** Whose people the rules are about. Scenarios in the library have none. */
  company?: string;
}>();
const emit = defineEmits<{ change: [rules: Rule[]] }>();
type Is = RuleTest['is'];

let opened: HTMLElement | null = null;
const keep = (rule: HTMLElement | null) => (opened = rule);
const show = (rule: HTMLElement | null) => {
  rule?.scrollIntoView({ block: 'center' });
  rule?.focus();
};
onMounted(() => show(opened));

const TESTS: { value: Is; title: string }[] = [
  { value: 'empty', title: 'is empty' },
  { value: 'not_empty', title: 'is filled in' },
  { value: 'equals', title: 'is' },
  { value: 'contains', title: 'contains' },
  { value: 'matches', title: 'matches the pattern' },
];
const PEOPLE_TESTS: { value: Is; title: string }[] = [{ value: 'one_of', title: 'is' }, TESTS[3], TESTS[0], TESTS[1]];
const compares = (is: Is) => is !== 'empty' && is !== 'not_empty';
const secret = (r: Rule) => 'field' in r && props.fields.some((f) => f.name === r.field && isSecret(f.handling));
const typed = (e: Event) => (e.target as HTMLInputElement).value;
const valueOf = (r: Rule) => ('value' in r.test ? [r.test.value].flat().join(' ') : '');
const messageOf = (r: Rule) => (r.then.do === 'ask_again' ? r.then.message : '');
const test = (is: Is, value: string) => (is === 'one_of' ? { is, value: value ? [value] : [] } : compares(is) ? { is, value } : { is }) as RuleTest;
const leads = (r: Rule) => (r.then.do === 'go_to' ? r.then.stage : r.then.do);
const then = (to: string, message: string): RuleThen => (to === 'finish' ? { do: to } : to === 'ask_again' ? { do: to, message } : { do: 'go_to', stage: to });

// Fields are named by the page, and the page can name them anything.
const [FIELD, PERSON] = ['field ', 'person '];
const subject = (r: Rule) => ('person' in r ? PERSON + r.person : FIELD + r.field);
function subjects(r: Rule) {
  const fields = props.fields.map((f) => ({ value: FIELD + f.name, title: f.label }));
  const people = (Object.keys(KNOWN) as Known[]).map((k) => ({ value: PERSON + k, title: KNOWN[k], props: { subtitle: 'from the list of people' } }));
  const list = [...fields, ...people];
  return 'person' in r || list.some((f) => f.value === subject(r)) ? list : [...list, { value: subject(r), title: r.field }];
}
// What a secret says is not known, so it cannot be compared. A test that is there already stays visible.
const tests = (r: Rule) => ('person' in r ? PEOPLE_TESTS : TESTS.filter((t) => !compares(t.value) || !secret(r) || t.value === r.test.is));

const groups = useGroups(() => props.company, () => props.rules.some((r) => 'person' in r));
const people = (n: number) => (n === 1 ? '1 person' : `${n} people`);
/** Each name once, without spaces around it. */
const apart = (names: string[]) => names.map((n) => n.trim()).filter((n, i, all) => n && all.findIndex((other) => isSameName(other, n)) === i);
/** Whom a rule about people is for. */
function whom(r: Rule): string {
  const all = groups.value;
  if (!all || !('person' in r)) return '';
  if (!all[r.person].length) return `The lists of this company say no ${r.person} of anybody.`;
  if ('value' in r.test && !r.test.value.length) return '';
  const { test } = r;
  const unknown = test.is === 'one_of' ? test.value.filter((v) => !all[r.person].some((g) => isSameName(g.name, v))) : [];
  if (unknown.length) return `Nobody in this company has ${unknown.map((v) => `“${v}”`).join(', ')}.`;
  return `Fits ${fitting(test, r.person, all)} of ${people(all.people)} in this company.`;
}
function places(r: Rule) {
  const pages = props.stages.filter((s) => s.id !== props.here || leads(r) === s.id).map((s) => ({ value: s.id, title: `go to “${s.name}”` }));
  // Asked again, people would still be in the same department.
  const again = 'person' in r ? [] : [{ value: 'ask_again', title: 'ask again with a message' }];
  const list = [{ value: 'finish', title: 'finish' }, ...again, ...pages];
  return list.some((p) => p.value === leads(r)) ? list : [...list, { value: leads(r), title: 'go to a deleted page' }];
}
const follows = computed(() => {
  const number = props.stages.findIndex((s) => s.id === props.here);
  const next = props.stages[number + 1];
  if (!props.hasForm) return next ? 'This page has no form, so people cannot get on from here.' : 'The scenario ends here: this page has no form.';
  const what = next ? `the next page follows: ${next.name}.` : props.redirect ? `people go to ${props.redirect}` : 'people stay on this page.';
  if (!props.rules.length) return what[0].toUpperCase() + what.slice(1);
  return `${props.rules.length > 1 ? 'The first rule that fits counts. ' : ''}Otherwise ${what}`;
});

function set(number: number, change: Pick<Partial<Rule>, 'test' | 'then'>) {
  emit('change', props.rules.map((r, i) => (i === number ? { ...r, ...change } : r)));
}
function about(number: number, of: string) {
  const { test: old, then: to } = props.rules[number];
  const fresh: Rule = of.startsWith(PERSON)
    ? { person: of.slice(PERSON.length) as Known, test: { is: 'one_of', value: [] }, then: to.do === 'ask_again' ? { do: 'finish' } : to }
    : { field: of.slice(FIELD.length), test: old, then: to };
  if ('field' in fresh && (old.is === 'one_of' || (secret(fresh) && compares(old.is)))) fresh.test = { is: 'not_empty' };
  if ('person' in fresh && 'person' in props.rules[number]) fresh.test = old.is === 'one_of' ? { is: 'one_of', value: [] } : old;
  emit('change', props.rules.map((r, i) => (i === number ? fresh : r)));
}
function add() {
  const [first] = props.fields;
  const what: Rule = first ? { field: first.name, test: { is: 'empty' }, then: { do: 'finish' } } : { person: 'department', test: { is: 'one_of', value: [] }, then: { do: 'finish' } };
  emit('change', [...props.rules, what]);
}
function move(from: number, by: -1 | 1) {
  const rules = [...props.rules];
  rules.splice(from + by, 0, ...rules.splice(from, 1));
  emit('change', rules);
}
</script>

<style scoped>
.rule { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 6px; }
.rule > span:first-child, .wide { grid-column: 1 / -1; }
</style>
