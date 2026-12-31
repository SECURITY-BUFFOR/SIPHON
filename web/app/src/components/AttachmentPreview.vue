<template>
  <div class="walk">
    <b>As Anna Kowalska gets it.</b>
    <span class="muted">{{ KINDS[attachment.kind].title }}. The program on their computer may break lines at other places: “Download a sample” shows that.</span>
  </div>
  <div class="canvas">
    <page-frame v-if="html !== null" :html="html" title="The attachment as people see it" :least="least" paper />
    <p v-else-if="wrong" class="ax-problem" role="alert">{{ wrong }}</p>
    <v-progress-linear v-else indeterminate />
  </div>
</template>

<script setup lang="ts">
// The pages of an attachment with the values of a made-up person.
import { ref } from 'vue';
import { api, ApiError } from '@/api/client';
import type { Attachment } from '@/api/types';
import { KINDS } from '@/util/attachments';
import PageFrame from '@/components/PageFrame.vue';

const props = defineProps<{ url: string; attachment: Attachment; least: number }>();
const html = ref<string | null>(null);
const wrong = ref('');
api<{ html: string }>('POST', `${props.url}/attachment/preview`, { attachment: props.attachment })
  .then((seen) => (html.value = seen.html))
  .catch((e) => (wrong.value = (e instanceof ApiError ? e.messages : [String(e)]).join(' ')));
</script>

<style scoped>
.walk { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 14px; padding: 8px 16px; border-bottom: 1px solid var(--ax-line); }
.canvas { flex: 1; }
@media (max-width: 860px) { .canvas { flex: none; } }
</style>
