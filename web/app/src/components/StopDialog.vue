<template>
  <form-dialog v-model="open" :title="resuming ? 'Resume' : 'Stop everything'" :button-text="resuming ? 'Resume' : 'Stop'" :color="resuming ? 'primary' : 'error'" :busy="busy" @submit="send">
    <p v-if="resuming">Sending and serving are allowed again. Campaigns that were running stay paused until someone continues them.</p>
    <template v-else>
      <p>Nothing is sent or served for this engagement until an operator resumes it.</p>
      <template v-if="offline.length">
        <p>{{ offline.join(', ') }} {{ offline.length === 1 ? 'is' : 'are' }} offline and may go on serving until the next contact. To stop that now, run on the machine:</p>
        <command-line command="sudo siphon-agent stop" />
      </template>
    </template>
    <v-text-field v-model="reason" label="Reason" maxlength="500" autofocus :hint="resuming ? '' : 'Can stay empty.'" persistent-hint :error-messages="errors.reason" />
  </form-dialog>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue';
import { api } from '@/api/client';
import type { Engagement } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import CommandLine from '@/components/CommandLine.vue';
import FormDialog from '@/components/FormDialog.vue';

const props = defineProps<{ engagementId: string; resume: boolean; /** Agents that a stop does not reach now. */ offline: string[] }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [engagement: Engagement] }>();
const { busy, errors, submit } = useSubmit('reason');
const reason = ref('');
/** As it was on opening: the answer changes `resume` while the dialog still closes. */
const resuming = ref(props.resume);
watch(open, (now) => {
  if (!now) return;
  resuming.value = props.resume;
  reason.value = '';
  errors.value = {};
});

async function send() {
  const now = await submit(() => api<Engagement>('POST', `/api/v1/engagements/${props.engagementId}/${resuming.value ? 'resume' : 'stop'}`, { reason: reason.value }));
  if (!now) return;
  open.value = false;
  emit('saved', now);
}
</script>
