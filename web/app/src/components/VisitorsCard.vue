<template>
  <v-card class="pa-4" role="region" aria-labelledby="visitors">
    <h2 id="visitors" class="ax-h3 mb-2">Who can open the pages</h2>
    <p v-if="!limited">Everybody with a link.</p>
    <template v-else>
      <dl class="ax-facts">
        <template v-if="visitors.networks.length">
          <dt>Networks</dt>
          <dd><span v-for="n in visitors.networks" :key="n" class="entry">{{ n }}</span></dd>
        </template>
        <template v-if="visitors.countries.length">
          <dt>Countries</dt>
          <dd><span v-for="c in visitors.countries" :key="c" class="entry">{{ countryName(c) }}</span></dd>
        </template>
      </dl>
      <form class="try mt-4" @submit.prevent="check">
        <v-text-field v-model="address" label="Try an address" density="compact" hide-details="auto" :error-messages="errors.address" />
        <v-btn type="submit" variant="outlined" :loading="busy">Try</v-btn>
      </form>
      <p role="status" class="ax-meta mt-2">{{ answer }}</p>
      <data-credit v-if="visitors.countries.length || located" :type="type" />
    </template>
    <v-btn v-if="canChange" variant="outlined" class="mt-4" @click="changing = true">Change visitors</v-btn>
    <visitors-form v-model="changing" :engagement="engagement" @saved="(now) => emit('saved', now)" />
  </v-card>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { api } from '@/api/client';
import type { Engagement } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { countryName, loadCountries } from '@/util/countries';
import DataCredit from '@/components/DataCredit.vue';
import VisitorsForm from '@/components/VisitorsForm.vue';

const props = defineProps<{ engagement: Engagement; canChange: boolean }>();
const emit = defineEmits<{ saved: [engagement: Engagement] }>();
const { busy, errors, submit } = useSubmit('address');
const changing = ref(false);
const address = ref('');
const answer = ref('');
/** Whether the answer names a country. */
const located = ref(false);
/** Of the country data; only asked for where something from it is shown. */
const type = ref<string | null>(null);
const visitors = computed(() => props.engagement.visitors);
const limited = computed(() => visitors.value.networks.length > 0 || visitors.value.countries.length > 0);
// What was said holds for the address and the rule it was said about.
watch([address, () => JSON.stringify(visitors.value)], () => (answer.value = ''));

watch(
  () => visitors.value.countries.length > 0 || located.value,
  async (shown) => {
    if (shown && !type.value) type.value = await loadCountries().then((d) => d.type, () => null);
  },
  { immediate: true },
);

async function check() {
  const typed = address.value.trim();
  answer.value = '';
  const said = await submit(() => api<{ allowed: boolean; country: string | null }>('GET', `/api/v1/engagements/${props.engagement.id}/visitors/check?address=${encodeURIComponent(typed)}`));
  if (!said || address.value.trim() !== typed) return;
  located.value = !!said.country;
  answer.value = `People at ${typed} ${said.country ? `(${countryName(said.country)}) ` : ''}${said.allowed ? 'can' : 'cannot'} open the pages.`;
}
</script>

<style scoped>
.entry { display: inline-block; border: 1px solid var(--ax-line); padding: 1px 8px; margin: 0 4px 4px 0; overflow-wrap: anywhere; }
.try { display: flex; align-items: flex-start; gap: 8px; max-width: 420px; }
</style>
