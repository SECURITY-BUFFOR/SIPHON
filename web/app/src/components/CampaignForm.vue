<template>
  <form-dialog v-model="open" :title="TITLES[part]" :busy="busy" @submit="save">
    <v-text-field v-if="part === 'name'" v-model="form.name" label="Name" autofocus :error-messages="errors.name" />

    <template v-else-if="part === 'people'">
      <p v-if="lists && !lists.length">This company has no list yet. <router-link :to="{ name: 'company-lists', params }" class="link">Make one first</router-link></p>
      <div v-else>
        <v-checkbox v-for="l in lists" :key="l.id" v-model="form.lists" :value="l.id" :label="`${l.name} (${l.people.toLocaleString('en')})`" density="compact" hide-details />
        <p v-if="errors.lists" class="ax-problem">{{ errors.lists.join(' ') }}</p>
      </div>
      <p class="ax-meta">Whoever is on several lists gets one email.</p>
      <v-checkbox v-model="form.leave_out" label="Leave out whose address the engagement does not cover" density="compact" />
    </template>

    <template v-else-if="part === 'sender'">
      <p v-if="senders && !senders.length">Emails go out through a mail server. <router-link :to="{ name: 'company-senders', params }" class="link">Add a sender first</router-link></p>
      <v-select v-else v-model="form.sender" label="Sender" :items="senders ?? []" item-title="name" item-value="id" :error-messages="errors.sender" :hint="senderAddress" persistent-hint />
    </template>

    <template v-else-if="part === 'address'">
      <p v-if="addresses && !addresses.length">This engagement has no web address yet. <router-link :to="{ name: 'engagement', params: { engagementId: campaign.engagement.id } }" class="link">Add one first</router-link></p>
      <v-select v-else v-model="form.address" label="Web address" :items="addresses ?? []" item-title="url" item-value="id" :error-messages="errors.address" :hint="agent" persistent-hint />
    </template>

    <template v-else-if="part === 'schedule'">
      <div class="pair">
        <v-text-field v-model="form.date" label="Day of the first email" type="date" clearable :error-messages="errors['schedule.date']" />
        <v-text-field v-if="form.date" v-model="form.time" label="Time" type="time" :error-messages="errors['schedule.time']" />
      </div>
      <p class="ax-meta">{{ form.date ? `Times are those of ${campaign.schedule.time_zone}.` : 'Without a day the first email goes out right after the start.' }}</p>
      <v-text-field v-model="form.days" label="Days for all emails" type="number" min="0" max="60" hint="Spread evenly, in random order. With 0 they go out as fast as the sender may." persistent-hint :error-messages="errors['schedule.days']" />
      <v-checkbox v-model="form.limited" label="Only in working hours, from Monday to Friday" density="compact" />
      <div v-if="form.limited" class="pair">
        <v-text-field v-model="form.from" label="From" type="time" :error-messages="errors['schedule.hours']" />
        <v-text-field v-model="form.until" label="Until" type="time" />
      </div>
    </template>

    <template v-else>
      <v-checkbox v-model="form.close_links" label="After the last page a link shows only that page" hint="So nobody can change an answer, or look at what others did with a link they passed on." persistent-hint density="compact" />
      <v-checkbox v-model="form.picture" :disabled="!!campaign.started_at" label="Count who opens the email" :hint="campaign.started_at ? 'This cannot change any more: the campaign has started.' : 'With an invisible picture. It is unreliable: many mail programs block it, others load it by themselves.'" persistent-hint density="compact" />
    </template>
  </form-dialog>
</template>

<script setup lang="ts">
// One part of what is chosen for a campaign.
import { computed, ref, watch } from 'vue';
import { api } from '@/api/client';
import type { Campaign, PeopleListShort, Sender, WebAddress } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import FormDialog from '@/components/FormDialog.vue';

export type Part = 'name' | 'people' | 'sender' | 'address' | 'schedule' | 'links';
const TITLES: Record<Part, string> = { name: 'Rename campaign', people: 'People', sender: 'Sent from', address: 'Web address', schedule: 'Schedule', links: 'Links' };
const props = defineProps<{ campaign: Campaign; part: Part }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [campaign: Campaign] }>();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('name', 'lists', 'sender', 'address', 'schedule.date', 'schedule.time', 'schedule.days', 'schedule.hours');
const lists = ref<PeopleListShort[] | null>(null);
const senders = ref<Sender[] | null>(null);
const addresses = ref<WebAddress[] | null>(null);
const params = computed(() => ({ companyId: props.campaign.company.id }));

function filled(c: Campaign) {
  const { schedule: s } = c;
  return {
    name: c.name,
    lists: c.lists.map((l) => l.id),
    leave_out: c.leave_out,
    sender: c.sender?.id ?? null,
    address: c.address?.id ?? null,
    date: s.date as string | null,
    time: s.time,
    days: String(s.days),
    limited: !!s.hours,
    from: s.hours?.from ?? '08:00',
    until: s.hours?.to ?? '16:00',
    close_links: c.close_links,
    picture: c.picture,
  };
}
const form = ref(filled(props.campaign));
const senderAddress = computed(() => senders.value?.find((s) => s.id === form.value.sender)?.from_address ?? '');
const agent = computed(() => {
  const a = addresses.value?.find((x) => x.id === form.value.address)?.agent;
  return a ? `${a.name}, ${a.removed ? 'removed' : a.online ? 'connected' : 'offline'}` : '';
});

watch(open, async (now) => {
  if (!now) return;
  form.value = filled(props.campaign);
  errors.value = {};
  const company = `/api/v1/companies/${props.campaign.company.id}`;
  try {
    if (props.part === 'people') lists.value = await api<PeopleListShort[]>('GET', `${company}/lists`);
    if (props.part === 'sender') senders.value = await api<Sender[]>('GET', `${company}/senders`);
    if (props.part === 'address') addresses.value = await api<WebAddress[]>('GET', `/api/v1/engagements/${props.campaign.engagement.id}/addresses`);
  } catch (e) {
    toast.error(e);
  }
});

function change(): Record<string, unknown> {
  const f = form.value;
  switch (props.part) {
    case 'name': return { name: f.name };
    case 'people': return { lists: f.lists, leave_out: f.leave_out };
    case 'sender': return { sender: f.sender };
    case 'address': return { address: f.address };
    case 'schedule': return { schedule: { date: f.date || null, time: f.time, days: f.days === '' ? null : Number(f.days), hours: f.limited ? { from: f.from, to: f.until } : null } };
    case 'links': return { close_links: f.close_links, ...(props.campaign.started_at ? {} : { picture: f.picture }) };
  }
}
async function save() {
  const now = await submit(() => api<Campaign>('PATCH', `/api/v1/campaigns/${props.campaign.id}`, change()));
  if (!now) return;
  open.value = false;
  emit('saved', now);
}
</script>

<style scoped>
.pair { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
@media (max-width: 480px) { .pair { grid-template-columns: 1fr; } }
</style>
