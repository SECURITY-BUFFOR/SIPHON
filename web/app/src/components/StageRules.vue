<template>
  <section aria-labelledby="rules" class="part">
    <h2 id="rules" class="ax-h3">When the form is sent</h2>
    <ol v-if="rules.length" class="plain">
      <li v-for="(r, i) in rules" :key="i" :ref="(e) => i === open && keep(e as HTMLElement | null)" :tabindex="i === open ? -1 : undefined">
        <template v-if="readonly">{{ ruleText(r, { fields }, stages) }}</template>
        <template v-else>
          <div class="rule">
            <span>If</span>
            <v-select :model-value="r.field" aria-label="Field" :items="known(r.field)" density="compact" hide-details @update:model-value="(name: string) => about(i, name)" />
            <v-select :model-value="r.test.is" aria-label="Test" :items="tests(r)" density="compact" hide-details @update:model-value="(is: Is) => set(i, { test: test(is, valueOf(r)) })" />
            <v-text-field v-if="'value' in r.test" :model-value="r.test.value" aria-label="Value" density="compact" hide-details class="wide" @change="(e: Event) => set(i, { test: test(r.test.is, typed(e)) })" />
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
        <div v-for="p in problems.filter((x) => x.rule === i)" :key="p.text" class="ax-problem">{{ p.text }}</div>
      </li>
    </ol>
    <p class="muted">{{ follows }}</p>
    <v-btn v-if="!readonly && fields.length" variant="outlined" size="small" prepend-icon="mdi-plus" @click="add">Add rule</v-btn>
  </section>
</template>

<script setup lang="ts">
import { computed, onMounted } from 'vue';
import type { PageProblem, Rule, RuleTest, RuleThen, StageField, StageShort } from '@/api/types';
import { isSecret, ruleText } from '@/util/scenario';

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
const compares = (is: Is) => is !== 'empty' && is !== 'not_empty';
const secret = (name: string) => props.fields.some((f) => f.name === name && isSecret(f.handling));
const typed = (e: Event) => (e.target as HTMLInputElement).value;
const valueOf = (r: Rule) => ('value' in r.test ? r.test.value : '');
const messageOf = (r: Rule) => (r.then.do === 'ask_again' ? r.then.message : '');
const test = (is: Is, value: string) => (compares(is) ? { is, value } : { is }) as RuleTest;
const leads = (r: Rule) => (r.then.do === 'go_to' ? r.then.stage : r.then.do);
const then = (to: string, message: string): RuleThen => (to === 'finish' ? { do: to } : to === 'ask_again' ? { do: to, message } : { do: 'go_to', stage: to });

function known(name: string) {
  const list = props.fields.map((f) => ({ value: f.name, title: f.label }));
  return list.some((f) => f.value === name) ? list : [...list, { value: name, title: name }];
}
// What a secret says is not known, so it cannot be compared. A test that is there already stays visible.
const tests = (r: Rule) => TESTS.filter((t) => !compares(t.value) || !secret(r.field) || t.value === r.test.is);
function places(r: Rule) {
  const pages = props.stages.filter((s) => s.id !== props.here || leads(r) === s.id).map((s) => ({ value: s.id, title: `go to “${s.name}”` }));
  const list = [{ value: 'finish', title: 'finish' }, { value: 'ask_again', title: 'ask again with a message' }, ...pages];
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

function set(number: number, change: Partial<Rule>) {
  emit('change', props.rules.map((r, i) => (i === number ? { ...r, ...change } : r)));
}
function about(number: number, field: string) {
  const { test: old } = props.rules[number];
  set(number, { field, test: secret(field) && compares(old.is) ? { is: 'not_empty' } : old });
}
function add() {
  emit('change', [...props.rules, { field: props.fields[0].name, test: { is: 'empty' }, then: { do: 'finish' } }]);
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
