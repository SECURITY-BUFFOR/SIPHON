<template>
  <div class="walk">
    <b>As Anna Kowalska gets it.</b>
    <v-btn-toggle v-model="kind" mandatory density="compact" variant="outlined" divided role="group" aria-label="What people see">
      <v-btn value="html" size="small">Pictures</v-btn>
      <v-btn value="without_pictures" size="small">No pictures</v-btn>
      <v-btn value="text" size="small">Text only</v-btn>
    </v-btn-toggle>
    <span class="muted">Many programs load pictures only when somebody asks for them.</span>
  </div>
  <div class="canvas">
    <template v-if="email">
      <p class="subject"><span class="muted">Subject</span> <b data-testid="subject">{{ email.subject }}</b></p>
      <p v-if="email.attachments.length" class="subject"><span class="muted">Attachments</span> <b data-testid="attached">{{ email.attachments.join(', ') }}</b></p>
      <pre v-if="kind === 'text'" class="plain-text" :style="{ maxWidth: width && `${width}px` }" data-testid="plain">{{ email.text }}</pre>
      <page-frame v-else :html="email[kind]" title="The email as people see it" :width="width" />
    </template>
    <v-progress-linear v-else-if="busy" indeterminate />
  </div>
</template>

<script setup lang="ts">
// The saved email with the values of a made-up person.
import { ref, shallowRef } from 'vue';
import { api } from '@/api/client';
import { useSubmit } from '@/composables/submit';
import PageFrame from '@/components/PageFrame.vue';

type Shown = { subject: string; html: string; without_pictures: string; text: string; attachments: string[] };
const props = defineProps<{ url: string; width?: number }>();
const { busy, submit } = useSubmit();
const kind = ref<'html' | 'without_pictures' | 'text'>('html');
const email = shallowRef<Shown | null>(null);
void submit(() => api<Shown>('GET', `${props.url}/preview`)).then((now) => (email.value = now ?? null));
</script>

<style scoped>
.walk { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 14px; padding: 8px 16px; border-bottom: 1px solid var(--ax-line); }
.canvas { flex: 1; }
.subject { align-self: stretch; overflow-wrap: anywhere; }
.plain-text { flex: 1; width: 100%; margin: 0; padding: 16px; background: #fff; color: #1f2933; font: 14px/1.5 var(--ax-machine); white-space: pre-wrap; overflow: auto; overflow-wrap: anywhere; }
@media (max-width: 860px) { .canvas { flex: none; } }
</style>
