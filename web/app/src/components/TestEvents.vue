<template>
  <ul v-if="events.length" class="events">
    <li v-for="(e, i) in events" :key="i"><span>{{ said(e) }}</span><time :datetime="e.at">{{ time(e.at) }}</time></li>
  </ul>
  <p v-else class="muted">Nothing arrived yet.</p>
</template>

<script setup lang="ts">
import { format } from 'date-fns';
import type { TestEvent } from '@/api/types';

/** What happened with a test link, the newest first. */
defineProps<{ events: TestEvent[] }>();

function said(e: TestEvent): string {
  const page = e.page ?? (e.deleted ? 'A deleted page' : 'The address at the end');
  const file = e.attachment ? `the attachment “${e.attachment}”` : 'a deleted attachment';
  switch (e.kind) {
    case 'opened': return 'Email opened';
    case 'visited': return `${page} opened`;
    case 'submitted': return `${page} sent`;
    case 'active': return `Somebody moved or typed on ${e.page ?? 'a deleted page'}`;
    case 'asked_again': return `${page} asked again`;
    case 'finished': return 'The end was reached';
    case 'refused': return `${page} refused`;
    case 'scanned': return e.attachment || e.deleted ? `QR code in ${file} scanned` : 'QR code scanned';
    case 'attachment_opened': return e.attachment ? `Attachment “${e.attachment}” opened` : 'A deleted attachment opened';
    case 'attachment_followed': return `Link in ${file} used`;
  }
}
const time = (iso: string) => {
  const at = new Date(iso);
  return format(at, at.toDateString() === new Date().toDateString() ? 'HH:mm:ss' : 'yyyy-MM-dd HH:mm:ss');
};
</script>

<style scoped>
p { margin: 0; }
.events { list-style: none; margin: 0; padding: 0; }
.events li { display: flex; justify-content: space-between; gap: 16px; padding: 6px 0; border-bottom: 1px solid var(--ax-line); }
</style>
