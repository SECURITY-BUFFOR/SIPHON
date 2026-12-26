<template>
  <form-dialog v-model="open" :title="agent ? 'Agent' : 'New agent'" :button-text="agent ? 'Save' : 'Create'" :busy="busy" @submit="save">
    <v-text-field v-model="form.name" label="Name" autofocus :error-messages="errors.name" />
    <v-text-field v-if="agent" v-model="form.public_address" label="Public address" :placeholder="agent.seen_address ?? ''" hint="Where people reach the agent, if it is not the address it connects from." persistent-hint :error-messages="errors.public_address" />
    <v-checkbox v-model="form.limited" label="Only for some companies" density="compact" />
    <v-autocomplete
      v-if="form.limited"
      v-model="form.companies"
      :items="found"
      :loading="searching"
      item-title="name"
      item-value="id"
      return-object
      multiple
      chips
      closable-chips
      clear-on-select
      label="Companies"
      no-filter
      :error-messages="errors.companies"
      @update:search="search"
    />
  </form-dialog>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue';
import { debounce } from 'lodash-es';
import { api, qs, type Page } from '@/api/client';
import type { Agent, AgentSetup, Company } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { setups } from '@/stores/setups';
import FormDialog from '@/components/FormDialog.vue';

type Named = { id: string; name: string };
const props = defineProps<{ agent?: Agent }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [agent: Agent] }>();
const { busy, errors, submit } = useSubmit('name', 'public_address', 'companies');
const form = ref({ name: '', public_address: '', limited: false, companies: [] as Named[] });
const found = ref<Named[]>([]);
const searching = ref(false);

watch(open, (now) => {
  if (!now) return;
  const a = props.agent;
  form.value = { name: a?.name ?? '', public_address: a?.public_address ?? '', limited: a?.limited ?? false, companies: [...(a?.companies ?? [])] };
  errors.value = {};
  void look('');
});

async function look(text: string) {
  searching.value = true;
  try {
    const page = await api<Page<Company>>('GET', `/api/v1/companies${qs({ search: text })}`);
    found.value = page.results.map(({ id, name }) => ({ id, name }));
  } catch {
    found.value = [];
  } finally {
    searching.value = false;
  }
}
const search = debounce(look, 250);

async function save() {
  const { name, public_address, limited } = form.value;
  const body = { name, public_address, limited, companies: limited ? form.value.companies.map((c) => c.id) : [] };
  const now = await submit(async () => {
    if (props.agent) return api<Agent>('PATCH', `/api/v1/agents/${props.agent.id}`, body);
    const made = await api<{ agent: Agent; setup: AgentSetup }>('POST', '/api/v1/agents', body);
    setups.set(made.agent.id, made.setup);
    return made.agent;
  });
  if (!now) return;
  open.value = false;
  emit('saved', now);
}
</script>
