<template>
  <section class="part" aria-labelledby="about">
    <h2 id="about" class="ax-h3">File</h2>
    <div class="fields">
      <v-text-field :key="about.name" label="Name of the file" :model-value="about.name" :readonly="readonly" maxlength="200" density="compact" :hint="NAME_HINT" persistent-hint @input="emit('typing')" @change="rename" />
      <v-select label="Kind of file" :model-value="about.kind" :items="kinds" :readonly="readonly" density="compact" hide-details @update:model-value="turnInto" />
    </div>
    <p v-if="tells" class="says" role="status">{{ sees(tells) }}</p>
    <details><summary class="muted">What SIPHON can see of this kind of file</summary><p class="muted">{{ KINDS[about.kind].sees }}</p></details>
    <v-btn variant="outlined" size="small" prepend-icon="mdi-download" :loading="busy" @click="sample({ ...about, html })">Download a sample</v-btn>
  </section>
</template>

<script setup lang="ts">
// What an attachment is called, what kind of file it is, and what SIPHON sees of it.
import type { Attachment, AttachmentKind, Tells } from '@/api/types';
import { useSample } from '@/composables/sample';
import { isDesigned, KINDS, NAME_HINT, named, sees, turned } from '@/util/attachments';

const props = defineProps<{
  /** That of the email. */
  url: string;
  about: Omit<Attachment, 'html'>;
  html: string;
  tells?: Tells;
  readonly?: boolean;
}>();
const emit = defineEmits<{ change: [about: Omit<Attachment, 'html'>]; typing: [] }>();
const { busy, sample } = useSample(() => props.url);
const kinds = (Object.keys(KINDS) as AttachmentKind[]).filter(isDesigned).map((value) => ({ value, title: KINDS[value].title }));
function rename(e: Event) {
  const input = e.target as HTMLInputElement;
  const name = named({ ...props.about, name: input.value });
  input.value = name || props.about.name;
  emit('change', { ...props.about, name: input.value });
}
const turnInto = (kind: AttachmentKind) => emit('change', turned(props.about, kind));
</script>

<style scoped>
.fields { display: grid; gap: 12px; margin-bottom: 10px; }
.says { overflow-wrap: anywhere; }
details { margin-bottom: 12px; }
summary { cursor: pointer; font-size: 13px; }
details p { margin: 6px 0 0; font-size: 13px; }
</style>
