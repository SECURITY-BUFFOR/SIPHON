<template>
  <form-dialog v-model="open" title="Who can open the pages" :busy="busy" @submit="save">
    <p class="ax-meta">Everybody else gets what people without a link see. Test links work from everywhere.</p>
    <v-textarea v-model="networks" label="Networks" rows="3" auto-grow placeholder="192.0.2.0/24" hint="One per line, networks or single addresses. For an agent on the internet, enter the public addresses of the company." persistent-hint :error-messages="errors.networks" />
    <v-autocomplete v-model="countries" class="mt-3" :items="choices" label="Countries" multiple chips closable-chips clear-on-select hint="Not exact: some addresses are listed in the wrong country, and phones and VPNs often appear elsewhere." persistent-hint :error-messages="errors.countries ?? (data?.problem ? [data.problem] : [])" />
    <data-credit :type="data?.type" />
    <p class="ax-meta">People get in when one of these fits. Leave both empty to let in everybody with a link.</p>
  </form-dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { api } from '@/api/client';
import type { CountryData, Engagement } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { countryName, loadCountries } from '@/util/countries';
import DataCredit from '@/components/DataCredit.vue';
import FormDialog from '@/components/FormDialog.vue';

const props = defineProps<{ engagement: Engagement }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [engagement: Engagement] }>();
const { busy, errors, submit } = useSubmit('networks', 'countries');
const toast = useToastStore();
const networks = ref('');
const countries = ref<string[]>([]);
const data = ref<CountryData | null>(null);
/** Also those that were chosen before and are not in the data any more. */
const choices = computed(() =>
  [...new Set([...(data.value?.codes ?? []), ...props.engagement.visitors.countries])].map((code) => ({ value: code, title: countryName(code) })).sort((a, b) => a.title.localeCompare(b.title)),
);
watch(open, async (now) => {
  if (!now) return;
  networks.value = props.engagement.visitors.networks.join('\n');
  countries.value = [...props.engagement.visitors.countries];
  errors.value = {};
  try {
    data.value = await loadCountries();
  } catch (e) {
    toast.error(e);
  }
});

async function save() {
  const rule = { networks: networks.value.split(/[\s,;]+/).filter(Boolean), countries: countries.value };
  const now = await submit(() => api<Engagement>('PUT', `/api/v1/engagements/${props.engagement.id}/visitors`, rule));
  if (!now) return;
  open.value = false;
  emit('saved', now);
}
</script>
