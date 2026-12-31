<template>
  <section class="part" aria-labelledby="links">
    <h2 id="links" class="ax-h3">Links</h2>
    <p v-if="!links.length && !code" class="muted">This email has no links.</p>
    <ul v-else class="plain">
      <li v-for="(x, i) in links" :key="i">
        <span class="d-block">{{ x.text || 'Without a text' }}</span>
        <span v-if="isCampaign(x.address)" class="muted">The first page of the campaign</span>
        <span v-else class="muted">{{ x.address }}</span>
      </li>
      <li v-if="code">
        <span class="d-block">A QR code</span>
        <span class="muted">The first page of the campaign, on the phone of whoever scans it</span>
      </li>
    </ul>
    <v-btn v-if="!readonly && others" variant="outlined" size="small" :loading="busy" @click="point">Point all links at the campaign</v-btn>
  </section>
  <section class="part" aria-labelledby="plain">
    <h2 id="plain" class="ax-h3">Without HTML</h2>
    <template v-if="text">
      <v-textarea :model-value="text" aria-label="Text without HTML" :readonly="readonly" rows="5" max-rows="16" auto-grow density="compact" hide-details class="mb-3" @input="emit('typing')" @change="(e: Event) => emit('change', (e.target as HTMLTextAreaElement).value)" />
      <v-btn v-if="!readonly" variant="outlined" size="small" @click="emit('change', '')">Make it from the HTML again</v-btn>
    </template>
    <template v-else>
      <p class="muted">Some programs show only this text. It is made from the HTML.</p>
      <pre class="made">{{ plain }}</pre>
      <v-btn v-if="!readonly" variant="outlined" size="small" :disabled="!plain" @click="emit('change', plain)">Write your own</v-btn>
    </template>
  </section>
</template>

<script setup lang="ts">
// What an email has besides its HTML, and where its links lead.
import { computed } from 'vue';
import { api } from '@/api/client';
import type { EmailLink } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { hasQrCode, isCampaign } from '@/util/scenario';

type Parts = { html: string; text: string };
const props = defineProps<{
  /** That of the email. */
  url: string;
  html: string;
  /** Empty when it is made from the HTML, as `plain` is. */
  text: string;
  plain: string;
  links: EmailLink[];
  readonly?: boolean;
}>();
const emit = defineEmits<{ typing: []; change: [text: string]; /** `sent`: what it was made of. */ point: [to: Parts, sent: Parts] }>();
const { busy, submit } = useSubmit();
const code = computed(() => hasQrCode(props.html));
const others = computed(() => props.links.some((x) => !isCampaign(x.address) && !/^(mailto|tel|sms):/i.test(x.address)));
async function point() {
  const sent = { html: props.html, text: props.text };
  const now = await submit(() => api<Parts>('POST', `${props.url}/links`, sent));
  if (now) emit('point', now, sent);
}
</script>

<style scoped>
.made { margin: 0 0 12px; font: 13px/1.5 var(--ax-machine); white-space: pre-wrap; overflow-wrap: anywhere; max-height: 240px; overflow-y: auto; }
</style>
