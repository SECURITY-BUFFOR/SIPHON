<template>
  <form-dialog v-model="open" title="People at the client" :busy="busy" @submit="save">
    <p class="ax-meta">Who signed the authorization.</p>
    <v-text-field v-model="approver.name" label="Approved by" :error-messages="errors['approver.name']" />
    <v-text-field v-model="approver.role" label="Role" :error-messages="errors['approver.role']" />
    <v-text-field v-model="approver.contact" label="Email or phone" :error-messages="errors['approver.contact']" />
    <p class="ax-meta">Whom to call if something goes wrong.</p>
    <v-text-field v-model="emergency.name" label="Emergency contact" :error-messages="errors['emergency_contact.name']" />
    <v-text-field v-model="emergency.contact" label="Emergency phone" :error-messages="errors['emergency_contact.contact']" />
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
const { busy, errors, submit } = useSubmit('approver.name', 'approver.role', 'approver.contact', 'emergency_contact.name', 'emergency_contact.contact');
const approver = ref({ name: '', role: '', contact: '' });
const emergency = ref({ name: '', contact: '' });
watch(open, (now) => {
  if (!now) return;
  approver.value = { ...props.engagement.approver };
  emergency.value = { ...props.engagement.emergency_contact };
  errors.value = {};
});

async function save() {
  const now = await submit(() => api<Engagement>('PATCH', `/api/v1/engagements/${props.engagement.id}`, { approver: approver.value, emergency_contact: emergency.value }));
  if (!now) return;
  open.value = false;
  emit('saved', now);
}
</script>
