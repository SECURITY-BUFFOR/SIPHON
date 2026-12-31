<template>
  <section class="part" aria-labelledby="attachments">
    <h2 id="attachments" class="ax-h3">Attachments</h2>
    <p v-if="!list.length" class="muted">This email brings no files. A file can tell whether somebody opened it.</p>
    <ul v-else class="plain">
      <li v-for="a in list" :key="a.id" class="file">
        <v-icon :icon="KINDS[a.kind].icon" size="20" aria-hidden="true" />
        <span class="about">
          <button v-if="!readonly || isDesigned(a.kind)" type="button" class="link name" @click="show(a.id)">{{ named(a) || 'Without a name' }}</button>
          <span v-else class="name">{{ named(a) }}</span>
          <span v-if="tells[a.id]" class="muted d-block">{{ sees(tells[a.id]) }}</span>
        </span>
        <span class="d-flex">
          <v-btn icon="mdi-download" variant="text" size="x-small" :aria-label="`Download a sample of ${named(a)}`" title="Download a sample" :disabled="busy" @click="sample(a)" />
          <v-btn v-if="!readonly" icon="mdi-delete-outline" variant="text" size="x-small" :aria-label="`Remove ${named(a)}`" title="Remove" @click="emit('change', list.filter((x) => x.id !== a.id))" />
        </span>
      </li>
    </ul>
    <v-btn v-if="!readonly && list.length < ATTACHMENTS_MAX" variant="outlined" size="small" prepend-icon="mdi-paperclip" @click="show()">Add an attachment</v-btn>
    <attachment-form v-model="open" :url="url" :before="shown" @done="done" @files="emit('files')" />
  </section>
</template>

<script setup lang="ts">
// The files that come with an email.
import { computed, ref } from 'vue';
import type { Attachment, Tells } from '@/api/types';
import { useSample } from '@/composables/sample';
import { ATTACHMENTS_MAX, isDesigned, KINDS, named, sees } from '@/util/attachments';
import AttachmentForm from '@/components/AttachmentForm.vue';

const props = defineProps<{
  /** That of the email. */
  url: string;
  list: Attachment[];
  /** What SIPHON sees of each, by its id. */
  tells: Record<string, Tells>;
  readonly?: boolean;
}>();
/** `files`: those of the email are others now. */
const emit = defineEmits<{ change: [list: Attachment[]]; files: []; /** Somebody wants to design it. */ design: [id: string] }>();
const { busy, sample } = useSample(() => props.url);
const open = ref(false);
const which = ref<string>();
const shown = computed(() => props.list.find((a) => a.id === which.value));
/** Opens one of them, or a new one. */
function show(id?: string) {
  const a = props.list.find((x) => x.id === id);
  if (a && isDesigned(a.kind)) return emit('design', a.id);
  which.value = id;
  open.value = true;
}
function done(now: Attachment) {
  const isThere = props.list.some((a) => a.id === now.id);
  emit('change', isThere ? props.list.map((a) => (a.id === now.id ? now : a)) : [...props.list, now]);
  if (isDesigned(now.kind)) emit('design', now.id);
}
defineExpose({ show });
</script>

<style scoped>
.file { display: flex; align-items: flex-start; gap: 8px; }
.about { flex: 1; min-width: 0; }
.name { overflow-wrap: anywhere; text-align: left; }
</style>
