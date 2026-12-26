<template>
  <form-dialog v-model="open" :title="stage ? 'Page' : 'New page'" :button-text="stage ? 'Save' : 'Create'" :busy="busy" @submit="save">
    <v-text-field v-model="form.name" label="Name" autofocus :hint="stage ? '' : 'Only for you. Its address is made of it.'" persistent-hint :error-messages="errors.name" />
    <template v-if="stage">
      <v-text-field v-model="form.slug" label="Address" prefix="/" hint="The last part of the address that people see." persistent-hint :error-messages="errors.slug" />
      <v-select v-if="!scenario.company" v-model="form.service_kind" label="Asks for the password of" :items="kinds" hint="Whoever uses the scenario chooses the service of the company." persistent-hint :error-messages="errors.service_kind" />
      <v-select v-else v-model="form.service" label="Service" :items="choices" hint="What the page asks a password for. Its patterns help to tell real passwords from made-up ones." persistent-hint :error-messages="errors.service" />
      <p v-if="scenario.company && services && !services.length" class="ax-meta">This company has no service yet. Add one under <router-link :to="{ name: 'company-services', params: { companyId: scenario.company.id } }">Services</router-link>.</p>
    </template>
  </form-dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { api, ApiError } from '@/api/client';
import type { Scenario, Service, Stage, StageShort } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { KINDS } from '@/util/services';
import FormDialog from '@/components/FormDialog.vue';

/** Without a page it makes an empty one. */
const props = defineProps<{ scenario: Scenario; stage: StageShort | null }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [stage: Stage] }>();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('name', 'slug', 'service', 'service_kind');
const form = ref({ name: '', slug: '', service: null as string | null, service_kind: null as string | null });
const services = ref<Service[] | null>(null);
const choices = computed(() => [{ value: null, title: 'None' }, ...(services.value ?? []).map((s) => ({ value: s.id, title: s.name }))]);

const kinds = [{ value: null, title: 'Nothing' }, ...KINDS.map((k) => ({ value: k.value, title: k.one }))];

watch(open, async (now) => {
  if (!now) return;
  const s = props.stage;
  form.value = { name: s?.name ?? '', slug: s?.slug ?? '', service: s?.service ?? null, service_kind: s?.service_kind ?? null };
  errors.value = {};
  const company = props.scenario.company;
  if (!s || !company) return;
  try {
    services.value = await api<Service[]>('GET', `/api/v1/companies/${company.id}/services`);
  } catch (e) {
    toast.error(e);
  }
});
async function save() {
  const url = `/api/v1/scenarios/${props.scenario.id}/stages`;
  const s = props.stage;
  const saved = await submit(async () => {
    if (!s) return api<Stage>('POST', url, { name: form.value.name });
    const { name, slug, service, service_kind } = form.value;
    const body = { name, slug, ...(props.scenario.company ? { service } : { service_kind }) };
    const send = (version: number) => api<Stage>('PATCH', `${url}/${s.id}`, { ...body, version });
    try {
      return await send(s.version);
    } catch (e) {
      // Its text was saved meanwhile, perhaps by the same person. That is not what is changed here.
      if (!(e instanceof ApiError) || e.status !== 409) throw e;
      return send((await api<Stage>('GET', `${url}/${s.id}`)).version);
    }
  });
  if (!saved) return;
  open.value = false;
  emit('saved', saved);
}
</script>
