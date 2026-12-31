<template>
  <form-dialog v-model="open" :title="before ? 'Change the attachment' : 'Add an attachment'" :button-text="before ? 'Apply' : designed ? 'Add and design' : 'Add'" :disabled="busy || !form.name.trim() || (own && !form.file)" wide @submit="done">
    <v-select label="Kind of file" :model-value="form.kind" :items="kinds" hide-details @update:model-value="turnInto" />
    <p class="muted">{{ KINDS[form.kind].sees }}</p>
    <template v-if="own">
      <div class="d-flex flex-wrap align-center ga-3">
        <file-button label="File" :button-text="form.file ? 'Choose another file' : 'Choose the file'" :accept="OWN" :loading="busy" @file="upload" />
        <span v-if="form.file" class="wrap" role="status">{{ chosen || 'The file is here.' }}</span>
      </div>
      <p v-if="errors.file" class="ax-problem" role="alert">{{ errors.file.join(' ') }}</p>
    </template>
    <v-text-field v-model="form.name" label="Name of the file" maxlength="200" :hint="NAME_HINT" persistent-hint @change="form.name = named(form)" />
    <fieldset v-if="designed" class="starts">
      <legend class="ax-label">Begin with</legend>
      <div class="tiles">
        <label v-for="x in STARTS" :key="x.value" class="tile" :class="{ chosen: start === x.value }">
          <input v-model="start" type="radio" name="start" :value="x.value" />
          <svg viewBox="0 0 30 40" width="45" height="60" aria-hidden="true">
            <path d="M.5.5h29v39H.5z" fill="none" stroke="currentColor" stroke-width=".7" />
            <path :d="x.fill" fill="currentColor" />
            <path :d="x.line" fill="none" stroke="currentColor" stroke-width=".7" />
          </svg>
          {{ x.title }}
        </label>
      </div>
      <p class="muted">Next you design it on its page: every text, where the link and the QR code stand, and how it looks.</p>
    </fieldset>
    <template v-if="isMeeting">
      <v-text-field v-model="form.title" label="Heading" maxlength="200" hide-details />
      <v-textarea v-model="form.text" label="Text" rows="5" max-rows="14" auto-grow maxlength="20000" :hint="TEXT_HINT" persistent-hint />
      <div class="time">
        <v-text-field v-model="form.days" label="Working days after the email" type="number" min="0" max="60" hide-details @change="form = numbers(form)" />
        <v-text-field v-model="form.time" label="Begins at" type="time" hide-details />
        <v-text-field v-model="form.minutes" label="Minutes" type="number" min="1" max="1440" hide-details @change="form = numbers(form)" />
      </div>
      <v-text-field v-model="form.button" label="Name of the link" maxlength="200" hint="Without a name the invitation shows the address." persistent-hint />
    </template>
    <div><v-btn variant="outlined" prepend-icon="mdi-download" :disabled="own && !form.file" :loading="sampling" @click="sample">Download a sample</v-btn></div>
  </form-dialog>
</template>

<script setup lang="ts">
// One file that comes with an email: what kind it is, and what stands in it.
import { computed, ref, watch } from 'vue';
import { api, apiFile, qs } from '@/api/client';
import type { Attachment, AttachmentKind, StageFile } from '@/api/types';
import { useSample } from '@/composables/sample';
import { useSubmit } from '@/composables/submit';
import { endingIn, fresh, isDesigned, KINDS, NAME_HINT, named, newId, OWN, turned } from '@/util/attachments';
import { STARTS } from '@/util/starts';
import FileButton from '@/components/FileButton.vue';
import FormDialog from '@/components/FormDialog.vue';

const TEXT_HINT = 'With {{ first_name }}, {{ last_name }}, {{ company.name }} and the others, as in the email. {{ link }} is the address of the pages.';

/** `url` is that of the email. Without `before` it is a new one. */
const props = defineProps<{ url: string; before?: Attachment }>();
const open = defineModel<boolean>({ required: true });
/** `files`: those of the email are others now. */
const emit = defineEmits<{ done: [now: Attachment]; files: [] }>();
const { busy, errors, submit } = useSubmit('file');
const { busy: sampling, sample: get } = useSample(() => props.url);
const form = ref<Attachment>(fresh());
const own = computed(() => form.value.kind === 'own');
const isMeeting = computed(() => form.value.kind === 'ics');
const designed = computed(() => isDesigned(form.value.kind));
/** What it begins with. */
const start = ref(STARTS[0].value);
// What is designed already changes its kind there.
const kinds = computed(() => (Object.keys(KINDS) as AttachmentKind[]).filter((kind) => !props.before || !isDesigned(kind)).map((value) => ({ value, title: KINDS[value].title })));

/** Files that were uploaded here, and what they were called. */
let uploaded: StageFile[] = [];
const chosen = ref('');
watch(open, (now) => {
  if (!now) return void drop(uploaded);
  start.value = STARTS[0].value;
  [form.value, uploaded, chosen.value, errors.value] = [props.before ? { ...props.before } : fresh(), [], '', {}];
});
/** Nobody needs these. What stays behind goes with the next Save. */
async function drop(files: StageFile[]) {
  uploaded = uploaded.filter((f) => !files.includes(f));
  if (!files.length) return;
  await Promise.allSettled(files.map((f) => api('DELETE', `${props.url}/files/${f.id}`)));
  emit('files');
}

function turnInto(kind: AttachmentKind) {
  form.value = turned(form.value, kind);
  // The one before had no such things.
  const { title, text, days, time, minutes } = fresh();
  if (kind === 'ics' && !form.value.time) Object.assign(form.value, { days, time, minutes });
  if (kind === 'ics' && !form.value.title && !form.value.text) Object.assign(form.value, { title, text });
}
async function upload(file: File) {
  const path = `attachments/${newId()}.${endingIn(file.name)}`;
  const now = await submit(() => apiFile<StageFile>('POST', `${props.url}/files${qs({ path })}`, file));
  if (!now) return;
  // Somebody closed this meanwhile.
  if (!open.value) return void drop([now]);
  const had = [...uploaded];
  uploaded = [...had, now];
  [form.value.file, form.value.name, chosen.value] = [path, file.name, file.name];
  await drop(had);
}

/** Fields hand over texts, and the server takes only whole numbers that make a meeting. */
const whole = (typed: unknown, least: number, most: number, usual: number) => (typed === '' ? usual : Math.min(most, Math.max(least, Math.round(Number(typed)) || 0)));
const numbers = ({ days, minutes, ...rest }: Attachment): Attachment => ({ ...rest, days: whole(days, 0, 60, 1), minutes: whole(minutes, 1, 1440, 30) });
/** Only what its kind has. */
function clean(): Attachment {
  const a = numbers({ ...form.value, name: named(form.value) });
  if (a.kind === 'ics') return { ...a, html: '', file: '', qrcode: false };
  const bare = { ...a, title: '', text: '', button: '', days: 0, time: '', minutes: 0 };
  if (a.kind === 'own') return { ...bare, html: '' };
  return { ...bare, file: '', qrcode: false, html: STARTS.find((x) => x.value === start.value)!.html };
}
const sample = () => get(clean());
function done() {
  const now = clean();
  uploaded = uploaded.filter((f) => f.path !== now.file);
  emit('done', now);
  open.value = false;
  emit('files');
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; min-width: 0; }
.starts { border: 0; padding: 0; margin: 0; min-width: 0; }
.starts legend { margin-bottom: 6px; }
.tiles { display: grid; grid-template-columns: repeat(auto-fill, minmax(104px, 1fr)); gap: 8px; }
.tile { position: relative; display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 10px 6px; border: 1px solid var(--ax-line); font-size: 12px; line-height: 1.25; text-align: center; cursor: pointer; }
.tile:hover, .chosen { border-color: rgb(var(--v-theme-primary)); }
.chosen { outline: 1px solid rgb(var(--v-theme-primary)); }
.tile:focus-within { outline: 2px solid rgb(var(--v-theme-primary)); }
.tile input { position: absolute; opacity: 0; }
.starts .muted { margin: 10px 0 0; font-size: 13px; }
.time { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: 12px; }
</style>
