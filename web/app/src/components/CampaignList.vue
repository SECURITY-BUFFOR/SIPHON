<template>
  <section class="mb-8" aria-labelledby="campaigns">
    <div class="page-header mb-3">
      <h2 id="campaigns" class="ax-h3">Campaigns</h2>
      <v-spacer />
      <v-btn v-if="canChange" color="primary" prepend-icon="mdi-plus" @click="start">New campaign</v-btn>
    </div>
    <v-table v-if="campaigns.length" class="ax-table">
      <thead><tr><th>Name</th><th>State</th><th class="d-none d-sm-table-cell">Sent</th><th class="d-none d-md-table-cell">Web address</th></tr></thead>
      <tbody>
        <tr v-for="c in campaigns" :key="c.id" class="list-row" @click="open(c.id)">
          <td class="wrap py-2">
            <router-link :to="to(c.id)" @click.stop>{{ c.name }}</router-link>
            <div class="ax-meta d-sm-none">{{ sent(c) }}</div>
          </td>
          <td class="py-2">
            <campaign-state :campaign="c" />
            <span v-if="canChange && c.state === 'paused'" class="finish" @click.stop>
              <confirm-dialog title="Finish campaign?" button-text="Finish campaign" :action="() => finish(c)">
                <template #activator="{ props: p }"><v-btn v-bind="p" variant="outlined" color="error" size="small">Finish campaign</v-btn></template>
                <p>“{{ c.name }}” ends. {{ FINISH }}</p>
              </confirm-dialog>
            </span>
          </td>
          <td class="d-none d-sm-table-cell">{{ sent(c) || '—' }}</td>
          <td class="muted wrap d-none d-md-table-cell">{{ c.link_origin ?? c.address?.url ?? '—' }}</td>
        </tr>
      </tbody>
    </v-table>
    <p v-else class="muted">No campaign yet. It sends the email of a scenario to people of this client and serves its pages.</p>
    <form-dialog v-model="creating" title="New campaign" :button-text="none ? 'Go to the scenarios' : 'Create'" :busy="busy" :disabled="waits" @submit="create">
      <p v-if="none">A campaign needs a scenario: an email and the pages it leads to. This company has none yet, and the library is empty.</p>
      <template v-else-if="scenarios">
        <p class="ax-meta">It gets its own copy of a scenario. Nothing is sent before you start it.</p>
        <v-select v-model="scenario" label="Scenario" :items="scenarios" item-title="name" item-value="id" :item-props="(s) => ({ subtitle: s.shared ? 'From the library' : undefined })" :error-messages="errors.scenario" />
        <service-slots v-if="slots" v-model="choices" :pages="slots" :services="services" :company="engagement.company.name" :error="errors.services?.[0]" />
        <v-text-field v-model="name" label="Name" hint="Without one it is called like the scenario." persistent-hint :error-messages="errors.name" />
      </template>
      <v-progress-linear v-else indeterminate />
    </form-dialog>
  </section>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import { api } from '@/api/client';
import type { Campaign, Engagement, Scenario, ScenarioShort, Service, StageShort } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { FINISH } from '@/util/campaign';
import { suggested, type Choices } from '@/util/services';
import CampaignState from '@/components/CampaignState.vue';
import ConfirmDialog from '@/components/ConfirmDialog.vue';
import FormDialog from '@/components/FormDialog.vue';
import ServiceSlots from '@/components/ServiceSlots.vue';

const props = defineProps<{ engagement: Engagement; campaigns: Campaign[]; canChange: boolean }>();
const emit = defineEmits<{ changed: [] }>();
const router = useRouter();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('scenario', 'name', 'services');
const creating = ref(false);
const scenarios = ref<(ScenarioShort & { shared: boolean })[] | null>(null);
const services = ref<Service[]>([]);
/** The pages of an entry of the library that ask for the password of a service. */
const slots = ref<StageShort[] | null>(null);
const choices = ref<Choices>({});
/** Its pages are not known yet, so nobody was asked for their services. */
const waits = computed(() => !slots.value && !!scenarios.value?.find((s) => s.id === scenario.value)?.shared);
const none = computed(() => scenarios.value?.length === 0);
const scenario = ref<string | null>(null);
const name = ref('');

const to = (campaignId: string) => ({ name: 'campaign', params: { campaignId } });
const open = (id: string) => router.push(to(id));
const sent = (c: Campaign) => (c.sending ? `${c.sending.sent} of ${c.people}` : '');

async function finish(c: Campaign) {
  await submit(() => api('POST', `/api/v1/campaigns/${c.id}/end`, {}));
  emit('changed');
}

async function start() {
  [scenario.value, name.value, errors.value, creating.value] = [null, '', {}, true];
  const company = `/api/v1/companies/${props.engagement.company.id}`;
  try {
    const [own, shared, there] = await Promise.all([api<ScenarioShort[]>('GET', `${company}/scenarios`), api<ScenarioShort[]>('GET', '/api/v1/library'), api<Service[]>('GET', `${company}/services`)]);
    services.value = there;
    scenarios.value = [...own.map((s) => ({ ...s, shared: false })), ...shared.map((s) => ({ ...s, shared: true }))];
  } catch (e) {
    toast.error(e);
  }
}
watch(scenario, async (id) => {
  slots.value = null;
  if (!scenarios.value?.find((s) => s.id === id)?.shared) return;
  try {
    const { stages } = await api<Scenario>('GET', `/api/v1/scenarios/${id}`);
    if (scenario.value !== id) return;
    const pages = stages.filter((p) => p.service_kind);
    [choices.value, slots.value] = [suggested(pages, services.value), pages];
  } catch (e) {
    toast.error(e);
  }
});
async function create() {
  if (none.value) return router.push({ name: 'company-scenarios', params: { companyId: props.engagement.company.id } });
  // Without a name the field stays away, so that it gets the one of the scenario.
  const body = { scenario: scenario.value, ...(name.value.trim() ? { name: name.value } : {}), ...(slots.value ? { services: choices.value } : {}) };
  const made = await submit(() => api<Campaign>('POST', `/api/v1/engagements/${props.engagement.id}/campaigns`, body));
  if (made) await open(made.id);
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
.finish { margin-left: 12px; }
@media (max-width: 599px) { .finish { display: block; margin: 6px 0 0; } }
</style>
