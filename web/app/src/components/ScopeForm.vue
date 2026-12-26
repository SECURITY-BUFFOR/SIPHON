<template>
  <form-dialog v-model="open" title="Scope" :busy="busy" @submit="save">
    <v-textarea v-model="domains" label="Domains" rows="3" auto-grow hint="One per line, as in acme.com. List every subdomain by itself." persistent-hint :error-messages="errors.domains" />
    <div class="days">
      <v-text-field v-model="from" label="First day" type="date" :error-messages="errors.starts_on" />
      <v-text-field v-model="to" label="Last day" type="date" :error-messages="errors.ends_on" />
    </div>
    <time-zone-field v-model="zone" hint="Both days count, from midnight to midnight there." :error-messages="errors.time_zone" />
    <template v-if="needsFile">
      <v-alert type="warning" variant="tonal" density="compact">The client must approve a wider scope. Add the new signed file.</v-alert>
      <v-select v-if="unused.length" v-model="picked" label="Signed file" :items="[...unused.map((a) => ({ title: a.name, value: a.id })), { title: 'Another file', value: '' }]" />
      <v-file-input v-if="!picked" v-model="file" label="New signed file" prepend-icon="" prepend-inner-icon="mdi-paperclip" :error-messages="errors.file ?? errors.authorization" />
    </template>
  </form-dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { api, ApiError, apiFile } from '@/api/client';
import type { Authorization, Engagement } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import FormDialog from '@/components/FormDialog.vue';
import TimeZoneField from '@/components/TimeZoneField.vue';

const props = defineProps<{ engagement: Engagement; authorizations: Authorization[] }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [engagement: Engagement] }>();
const { busy, errors, submit } = useSubmit('domains', 'starts_on', 'ends_on', 'time_zone', 'authorization', 'file');
const domains = ref('');
const from = ref('');
const to = ref('');
const zone = ref('');
const needsFile = ref(false);
const picked = ref('');
const file = ref<File | File[] | null>(null);
/** Uploaded with an earlier attempt to save, which then failed. */
let sent: { file: File; id: string } | null = null;

/** Signed files that arrived after the last change of the scope. */
const unused = computed(() => props.authorizations.filter((a) => !a.covers_scope && a.created > props.engagement.scope_changed));

watch(open, (now) => {
  if (!now) return;
  domains.value = props.engagement.domains.join('\n');
  from.value = props.engagement.starts_on ?? '';
  to.value = props.engagement.ends_on ?? '';
  zone.value = props.engagement.time_zone;
  needsFile.value = false;
  picked.value = unused.value[0]?.id ?? '';
  file.value = null;
  sent = null;
  errors.value = {};
});

async function signedFile(): Promise<string | undefined> {
  if (!needsFile.value) return undefined;
  if (picked.value) return picked.value;
  const chosen = [file.value].flat()[0];
  if (!chosen) return undefined;
  if (sent?.file !== chosen) sent = { file: chosen, id: (await apiFile<Authorization>('POST', `/api/v1/engagements/${props.engagement.id}/authorizations`, chosen)).id };
  return sent.id;
}

async function save() {
  const now = await submit(async () => {
    const authorization = await signedFile();
    const scope = { domains: domains.value.split(/[\s,;]+/).filter(Boolean), starts_on: from.value || null, ends_on: to.value || null, time_zone: zone.value, authorization };
    try {
      return await api<Engagement>('PUT', `/api/v1/engagements/${props.engagement.id}/scope`, scope);
    } catch (e) {
      if (!(e instanceof ApiError) || e.code !== 'authorization-required') throw e;
      if (needsFile.value) throw new ApiError(400, { file: ['Choose the file the client signed for this scope.'] });
      needsFile.value = true;
      return undefined;
    }
  });
  if (!now) return;
  open.value = false;
  emit('saved', now);
}
</script>

<style scoped>
.days { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
@media (max-width: 480px) { .days { grid-template-columns: 1fr; } }
</style>
