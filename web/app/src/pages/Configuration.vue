<template>
  <div class="page page-narrow">
    <div class="d-flex align-center mb-4">
      <h1 class="ax-h1">Settings</h1>
      <v-spacer />
      <v-btn v-if="dirty" variant="text" class="mr-2" :disabled="busy" @click="values = { ...original }">Discard</v-btn>
      <v-btn color="primary" :loading="busy" :disabled="!dirty" @click="save">Save</v-btn>
    </div>
    <p class="ax-meta mb-6">Settings that are also in the server's <code>app.env</code> can only be changed there.</p>
    <div v-for="d in defs" :key="d.id" class="mb-6">
      <v-switch v-if="d.type === 'boolean'" v-model="values[d.id]" :label="d.label" density="compact" :disabled="d.read_only" />
      <v-textarea v-else-if="d.type === 'json'" v-model="values[d.id]" class="code-editor" :label="d.label" rows="3" :disabled="d.read_only" :error-messages="errors[d.id]" />
      <v-text-field v-else v-model="values[d.id]" :label="d.label" :disabled="d.read_only" :type="d.secret ? 'password' : 'text'" :error-messages="errors[d.id]" />
      <div class="setting-help ax-meta">{{ d.help }} <span class="mono setting-id">{{ d.id }}</span><template v-if="d.read_only"> (set in app.env)</template></div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { isEqual } from 'lodash-es';
import { api, ApiError } from '@/api/client';
import { useToastStore } from '@/stores/toast';

type Def = { id: string; type: 'boolean' | 'text' | 'json'; label: string; help: string; secret: boolean; read_only: boolean };
type Values = Record<string, any>;
const toast = useToastStore();
const defs = ref<Def[]>([]);
const values = ref<Values>({});
const original = ref<Values>({});
const errors = ref<Record<string, string[]>>({});
const busy = ref(false);
const dirty = computed(() => !isEqual(values.value, original.value));

function show(current: Values) {
  values.value = { ...current };
  original.value = { ...current };
  errors.value = {};
}
onMounted(async () => {
  try {
    const [d, v] = await Promise.all([api<Def[]>('GET', '/api/v1/utils/configuration/definition'), api<Values>('GET', '/api/v1/utils/configuration')]);
    defs.value = d;
    show(v);
  } catch (e) {
    toast.error(e);
  }
});
async function save() {
  busy.value = true;
  try {
    const changed = Object.fromEntries(Object.entries(values.value).filter(([k, v]) => !isEqual(v, original.value[k])));
    show(await api<Values>('PATCH', '/api/v1/utils/configuration', changed));
    toast.success('Settings saved');
  } catch (e) {
    if (e instanceof ApiError && e.status === 400) errors.value = e.data as Record<string, string[]>;
    toast.error(e);
  } finally {
    busy.value = false;
  }
}
</script>

<style scoped>
.setting-help { margin-top: 4px; padding-left: 2px; line-height: 1.45; overflow-wrap: anywhere; }
.setting-id { font-size: 12px; }
</style>
