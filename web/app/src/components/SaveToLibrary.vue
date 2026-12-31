<template>
  <v-dialog v-model="open" max-width="620" scrollable>
    <v-form @submit.prevent="save">
      <v-card>
        <v-card-title>{{ asFile ? 'Save as a file' : 'Save to the library' }}</v-card-title>
        <v-card-text class="fields">
          <template v-if="list && s">
            <p v-if="changed" class="ax-problem" role="alert">{{ changed }}</p>
            <p>{{ asFile ? 'Whoever gets the file can read all of it.' : 'Operators of all companies can see what is in the library.' }} {{ lines.length ? `Look at what still names ${client}:` : `SIPHON found nothing that names ${client}.` }}</p>
            <ul v-if="lines.length" class="found" aria-label="What names the client">
              <li v-for="(l, i) in lines" :key="i">
                <b><router-link v-if="l.to" :to="l.to" target="_blank" class="link">{{ l.where }}</router-link><template v-else>{{ l.where }}</template></b>: {{ l.text }}
              </li>
            </ul>
            <template v-if="staying.length">
              <p>Only a company has departments and positions, so {{ staying.length === 1 ? 'this rule stays' : 'these rules stay' }} here and {{ staying.length === 1 ? 'is' : 'are' }} not in the {{ asFile ? 'file' : 'copy' }}:</p>
              <ul class="found" aria-label="Rules that stay here">
                <li v-for="(r, i) in staying" :key="i"><b><router-link :to="r.to!" target="_blank" class="link">{{ r.where }}</router-link></b>: {{ r.text }}</li>
              </ul>
            </template>
            <v-checkbox v-if="names" v-model="replace" :label="`Put {{ company.name }} in place of “${client}” in the copy (${times(names)})`" density="compact" />
            <template v-if="!asFile">
              <v-text-field v-model="form.name" label="Name" :error-messages="errors.name" />
              <v-textarea v-model="form.description" label="Description" rows="2" auto-grow :error-messages="errors.description" />
              <tag-field v-model="form.tags" url="/api/v1/library/tags" :errors="errors.tags" />
              <v-select v-model="form.language" label="Language" :items="languages(s.language)" :error-messages="errors.language" />
              <v-checkbox v-model="looked" label="I have looked at all pages and files" density="compact" />
            </template>
          </template>
          <v-progress-linear v-else indeterminate />
        </v-card-text>
        <v-card-actions>
          <v-spacer />
          <v-btn variant="text" @click="open = false">Cancel</v-btn>
          <v-btn type="submit" variant="flat" color="primary" :loading="busy" :disabled="!list || (!asFile && !looked)">Save</v-btn>
        </v-card-actions>
      </v-card>
    </v-form>
  </v-dialog>
</template>

<script setup lang="ts">
// What still names a client is shown before a scenario leaves the company.
import { computed, ref, watch } from 'vue';
import { useRouter, type RouteLocationRaw } from 'vue-router';
import { api, apiBlob, ApiError, download, qs } from '@/api/client';
import type { Mention, Mentions, Scenario } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { count } from '@/util/format';
import { languages } from '@/util/languages';
import { ruleText } from '@/util/scenario';
import { useToastStore } from '@/stores/toast';
import TagField from '@/components/TagField.vue';

const props = defineProps<{ scenarioId: string; client: string; asFile?: boolean }>();
const open = defineModel<boolean>({ required: true });
const router = useRouter();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('name', 'description', 'language', 'tags');
const s = ref<Scenario | null>(null);
const list = ref<Mentions | null>(null);
const [replace, looked, changed] = [ref(false), ref(false), ref('')];
const form = ref({ name: '', description: '', language: '', tags: [] as string[] });
const url = computed(() => `/api/v1/scenarios/${props.scenarioId}`);

async function look() {
  list.value = null;
  looked.value = false;
  try {
    [s.value, list.value] = await Promise.all([api<Scenario>('GET', url.value), api<Mentions>('GET', `${url.value}/mentions`)]);
  } catch (e) {
    open.value = false;
    toast.error(e);
  }
}
watch(open, async (now) => {
  if (!now) return;
  [replace.value, changed.value, errors.value] = [false, '', {}];
  await look();
  if (s.value) form.value = { name: s.value.name, description: s.value.description, language: s.value.language, tags: s.value.tags };
});

const times = (n: number) => (n === 1 ? 'once' : count(n, 'time'));
const names = computed(() => list.value?.mentions.reduce((sum, m) => sum + (m.replaceable ? m.count : 0), 0) ?? 0);
const PART: Record<Mention['part'], string> = {
  name: 'in the name or description',
  tag: 'in a tag',
  end: 'in the address after the last page, which stays out',
  subject: 'in the subject',
  page: 'in the page',
  text: 'in the plain text',
  style: 'in the styles',
  address: 'in the address of the page',
  field: 'in the name of a field',
  rule: 'in a rule',
  file: 'in the file',
  attachment: 'in the attachment',
};
/** The page or the email that something is about. */
function place(stage: string | null, part?: Mention['part']): { where: string; to?: RouteLocationRaw } {
  const params = { scenarioId: props.scenarioId };
  if (stage) return { where: s.value?.stages.find((p) => p.id === stage)?.name ?? 'Page', to: { name: 'page', params: { ...params, stageId: stage } } };
  if (part === 'name' || part === 'tag' || part === 'end') return { where: 'Scenario' };
  return { where: 'Email', to: { name: 'email', params } };
}
function said(m: Mention): string {
  const part = m.part === 'page' && !m.stage ? 'in the text' : PART[m.part];
  const instead = replace.value && m.replaceable ? ' (a placeholder takes its place)' : '';
  return `“${m.what}” ${times(m.count)} ${part}${m.path ? ` ${m.path}` : ''}${instead}`;
}
const lines = computed(() => [
  ...(list.value?.mentions ?? []).map((m) => ({ ...place(m.stage, m.part), text: said(m) })),
  ...(list.value?.unread ?? []).map((u) => ({ ...place(u.stage), text: `SIPHON cannot read ${u.path ? `the file ${u.path}` : `${count(u.count, 'file')} in the page itself`}` })),
]);

/** The rules about people, which the copy does not get. */
const staying = computed(() => {
  const stages = s.value?.stages ?? [];
  return stages.flatMap((p) => p.rules.filter((r) => 'person' in r).map((r) => ({ ...place(p.id), text: ruleText(r, p, stages, true) })));
});

async function send() {
  const seen = { seen: list.value?.seen, replace_name: replace.value };
  if (props.asFile) {
    const { blob, filename } = await apiBlob('GET', `${url.value}/export${qs(seen)}`);
    download(blob, filename ?? 'scenario.zip');
    return null;
  }
  return api<Scenario>('POST', `${url.value}/copy`, { company: null, ...form.value, ...seen });
}
async function save() {
  // Enter in a field works, too, also while the button waits for an answer.
  if (busy.value) return;
  changed.value = '';
  const made = await submit(async () => {
    try {
      return { scenario: await send() };
    } catch (e) {
      if (!(e instanceof ApiError) || e.status !== 409) throw e;
      changed.value = e.messages.join(' ');
      return undefined;
    }
  });
  if (changed.value) return look();
  if (!made) return;
  open.value = false;
  if (made.scenario) await router.push({ name: 'scenario', params: { scenarioId: made.scenario.id } });
}
</script>

<style scoped>
.fields { display: flex; flex-direction: column; gap: 12px; }
.fields p { margin: 0; }
.found { margin: 0; padding: 0; list-style: none; border: 1px solid var(--ax-line); }
.found li { padding: 8px 12px; overflow-wrap: anywhere; }
.found li + li { border-top: 1px solid var(--ax-line); }
</style>
