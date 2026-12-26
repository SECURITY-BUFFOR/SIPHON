<template>
  <form-dialog v-model="open" title="Engagement header" :busy="busy" @submit="save">
    <v-switch v-model="on" label="Every email carries this header" density="compact" hide-details="auto" :error-messages="errors.mark" />
    <template v-if="on">
      <v-text-field v-model="name" label="Name" placeholder="X-Engagement" autocomplete="off" :error-messages="errors['mark.name']" />
      <v-text-field v-model="value" label="Value" autocomplete="off" hint="Empty: SIPHON makes up a new one." persistent-hint :error-messages="errors['mark.value']" />
    </template>
    <v-alert v-else type="warning" variant="tonal" density="compact">
      The client can no longer recognise these emails by a header. SIPHON recognises a reported email only while its link is still in it.
    </v-alert>
    <p class="ax-meta">If the client's mail filter lets the emails through by this header, tell them before you change it. Emails that have left keep the one they had.</p>
  </form-dialog>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue';
import { api } from '@/api/client';
import type { Engagement } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import FormDialog from '@/components/FormDialog.vue';

const props = defineProps<{ engagement: Engagement }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [engagement: Engagement] }>();
const { busy, errors, submit } = useSubmit('mark', 'mark.name', 'mark.value');
const on = ref(true);
const name = ref('');
const value = ref('');
watch(open, (now) => {
  if (!now) return;
  const { mark } = props.engagement;
  on.value = !!mark;
  name.value = mark?.name ?? 'X-Engagement';
  value.value = mark?.value ?? '';
  errors.value = {};
});

async function save() {
  const mark = on.value ? { name: name.value, value: value.value } : null;
  const now = await submit(() => api<Engagement>('PUT', `/api/v1/engagements/${props.engagement.id}/mark`, { mark }));
  if (!now) return;
  open.value = false;
  emit('saved', now);
}
</script>
