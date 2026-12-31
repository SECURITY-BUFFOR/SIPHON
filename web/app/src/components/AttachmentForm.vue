<template>
  <form-dialog v-model="open" :title="before ? 'Change the attachment' : 'Add an attachment'" :button-text="before ? 'Apply' : 'Add'" :disabled="busy || !form.name.trim() || (own && !form.file)" wide @submit="done">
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
    <template v-if="!own">
      <v-text-field v-model="form.title" label="Heading" maxlength="200" hide-details />
      <v-textarea v-model="form.text" label="Text" rows="5" max-rows="14" auto-grow maxlength="20000" :hint="TEXT_HINT" persistent-hint />
      <div v-if="isMeeting" class="time">
        <v-text-field v-model="form.days" label="Working days after the email" type="number" min="0" max="60" hide-details />
        <v-text-field v-model="form.time" label="Begins at" type="time" hide-details />
        <v-text-field v-model="form.minutes" label="Minutes" type="number" min="1" max="1440" hide-details />
      </div>
      <v-text-field v-model="form.button" label="Name of the link" maxlength="200" :hint="isMeeting ? 'Without a name the invitation shows the address.' : 'Without a name the file has no link.'" persistent-hint />
      <div v-if="!isMeeting">
        <v-checkbox v-model="form.qrcode" label="QR code with the link" density="compact" hide-details />
        <v-checkbox v-model="form.logo" label="Logo of the company" density="compact" hide-details />
      </div>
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
import { endingIn, fresh, KINDS, named, newId, OWN } from '@/util/attachments';
import FileButton from '@/components/FileButton.vue';
import FormDialog from '@/components/FormDialog.vue';

const NAME_HINT = 'Everybody can have a name of their own: Invoice for {{ last_name }}';
const TEXT_HINT = 'With {{ first_name }}, {{ last_name }}, {{ company.name }} and the others, as in the email. {{ link }} is the address of the pages.';
const kinds = Object.entries(KINDS).map(([value, { title }]) => ({ value, title }));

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

/** Files that were uploaded here, and what they were called. */
let uploaded: StageFile[] = [];
const chosen = ref('');
watch(open, (now) => {
  if (!now) return void drop(uploaded);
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
  form.value.kind = kind;
  form.value.name = named(form.value);
  // The one before had no such things.
  const { title, text, days, time, minutes } = fresh();
  if (kind === 'ics' && !form.value.time) Object.assign(form.value, { days, time, minutes });
  if (kind !== 'own' && !form.value.title && !form.value.text) Object.assign(form.value, { title, text });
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

const numbers = ({ days, minutes, ...rest }: Attachment): Attachment => ({ ...rest, days: Number(days) || 0, minutes: Number(minutes) || 0 });
/** Only what its kind has. */
function clean(): Attachment {
  const a = numbers({ ...form.value, name: named(form.value) });
  if (a.kind === 'own') return { ...a, title: '', text: '', button: '', logo: false, days: 0, time: '', minutes: 0 };
  if (a.kind === 'ics') return { ...a, file: '', qrcode: false, logo: false };
  return { ...a, file: '', days: 0, time: '', minutes: 0 };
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
.time { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: 12px; }
</style>
