<template>
  <form-dialog v-model="open" :title="`Use “${entry?.name ?? ''}”`" button-text="Use" :busy="busy || !pages" @submit="use">
    <v-select v-model="company" label="Company" :items="auth.operatorOf" item-title="name" item-value="id" :error-messages="errors.company" />
    <v-text-field v-model="name" label="Name" :error-messages="errors.name" />
    <template v-if="company">
      <service-slots v-if="pages && services" v-model="choices" :pages="pages" :services="services" :company="companyName" :error="errors.services?.[0]" />
      <v-progress-linear v-else indeterminate />
      <p class="ax-meta">{{ companyName }} gets its own copy. What you change in it does not touch the library.</p>
    </template>
  </form-dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import { api } from '@/api/client';
import type { Scenario, Service, StageShort } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useAuthStore } from '@/stores/auth';
import { useToastStore } from '@/stores/toast';
import { suggested, type Choices } from '@/util/services';
import FormDialog from '@/components/FormDialog.vue';
import ServiceSlots from '@/components/ServiceSlots.vue';

/** `forCompany` is the one that somebody came from. */
const props = defineProps<{ entry: { id: string; name: string } | null; forCompany?: string }>();
const open = defineModel<boolean>({ required: true });
const router = useRouter();
const auth = useAuthStore();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('company', 'name', 'services');
const company = ref<string | null>(null);
const name = ref('');
const pages = ref<StageShort[] | null>(null);
const services = ref<Service[] | null>(null);
const choices = ref<Choices>({});
const companyName = computed(() => auth.operatorOf.find((c) => c.id === company.value)?.name ?? '');

watch(open, async (now) => {
  const entry = props.entry;
  if (!now || !entry) return;
  const all = auth.operatorOf;
  const only = all.length === 1 ? all[0].id : null;
  company.value = all.find((c) => c.id === props.forCompany)?.id ?? only;
  [name.value, pages.value, errors.value] = [entry.name, null, {}];
  try {
    const { stages } = await api<Scenario>('GET', `/api/v1/scenarios/${entry.id}`);
    if (props.entry?.id === entry.id) pages.value = stages.filter((p) => p.service_kind);
  } catch (e) {
    open.value = false;
    toast.error(e);
  }
});
watch([open, company], async ([now, id]) => {
  services.value = null;
  if (!now || !id) return;
  try {
    const list = await api<Service[]>('GET', `/api/v1/companies/${id}/services`);
    if (company.value === id) services.value = list;
  } catch (e) {
    toast.error(e);
  }
});
watch([pages, services], ([p, s]) => (choices.value = suggested(p ?? [], s ?? [])));

async function use() {
  if (!company.value) return void (errors.value = { company: ['Choose a company.'] });
  if (!services.value) return;
  const body = { company: company.value, name: name.value, services: choices.value };
  const made = await submit(() => api<Scenario>('POST', `/api/v1/scenarios/${props.entry?.id}/copy`, body));
  if (made) await router.push({ name: 'scenario', params: { scenarioId: made.id } });
}
</script>
