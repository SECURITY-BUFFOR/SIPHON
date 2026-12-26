<template>
  <div class="page">
    <div class="page-header">
      <h1 class="ax-h1">Senders</h1>
      <v-spacer />
      <v-btn v-if="canChange" color="primary" prepend-icon="mdi-plus" @click="start(null)">New sender</v-btn>
    </div>
    <p class="ax-meta mb-4" style="max-width: 72ch">Mail servers from which campaigns for this client are sent, and the address people see.</p>
    <v-table v-if="items?.length" class="ax-table">
      <thead><tr><th>Name</th><th>Sends as</th><th class="d-none d-md-table-cell">Mail server</th><th v-if="canChange"><span class="sr-only">Actions</span></th></tr></thead>
      <tbody>
        <tr v-for="s in items" :key="s.id">
          <td class="wrap">
            {{ s.name }}
            <div v-if="checks[s.id]" role="status" class="check" :class="checks[s.id].ok ? 'check--ok' : 'check--bad'">
              <v-icon size="small" :icon="checks[s.id].ok ? 'mdi-check' : 'mdi-alert-circle-outline'" />{{ checks[s.id].message }}
            </div>
          </td>
          <td class="wrap">{{ s.from_name }}<div :class="{ muted: s.from_name }">{{ s.from_address }}</div><div v-if="s.headers.length" class="muted">With {{ s.headers.map((h) => h.name).join(', ') }}</div></td>
          <td class="wrap d-none d-md-table-cell">{{ s.host }}:{{ s.port }}<div class="muted">{{ ENCRYPTIONS[s.encryption] }}, {{ s.per_minute }} per minute</div></td>
          <td v-if="canChange" class="text-right"><action-menu :label="`More about ${s.name}`" :actions="actions(s)" /></td>
        </tr>
      </tbody>
    </v-table>
    <div v-else-if="items" class="ax-empty">
      <div>No senders yet.</div>
      <div v-if="!canChange">Only an operator of this company can add some.</div>
    </div>
    <v-progress-linear v-else indeterminate />
    <mailbox-card :company="company" />
    <form-dialog v-model="editing" :title="current ? 'Change sender' : 'New sender'" :button-text="current ? 'Save' : 'Create'" :busy="busy" @submit="save">
      <v-text-field v-model="form.name" label="Name" autofocus hint="Only for you." persistent-hint :error-messages="errors.name" />
      <v-text-field v-model="form.from_name" label="Name in emails" :error-messages="errors.from_name" />
      <v-text-field v-model="form.from_address" label="Address in emails" :error-messages="errors.from_address" />
      <v-text-field v-model="form.host" label="Mail server" placeholder="mail.example.com" :error-messages="errors.host" />
      <v-select :model-value="form.encryption" label="Encryption" :items="ENCRYPTION_ITEMS" :hint="form.encryption === 'none' ? 'The password and all emails can be read on the way.' : ''" persistent-hint :error-messages="errors.encryption" @update:model-value="encrypt" />
      <v-text-field v-model="form.port" label="Port" type="number" min="1" max="65535" :error-messages="errors.port" />
      <v-text-field v-model="form.username" label="Username" autocomplete="off" hint="Empty if the server asks for none." persistent-hint :error-messages="errors.username" />
      <v-text-field v-if="form.username" v-model="form.password" label="Password" type="password" autocomplete="new-password" :hint="current?.has_password ? 'Empty keeps the stored one.' : ''" persistent-hint :error-messages="errors.password" />
      <v-text-field v-model="form.per_minute" label="Emails per minute" type="number" min="1" max="1000" :error-messages="errors.per_minute" />
      <template v-if="form.encryption !== 'none'">
        <p v-if="current?.authority && !form.forget">Trusts “{{ current.authority.name }}” until {{ day(current.authority.until) }}. <v-btn variant="text" size="small" @click="form.forget = true">Remove</v-btn></p>
        <v-file-input v-model="form.authority" label="Certificate of an authority" accept=".pem,.crt,.cer,.der" prepend-icon="" prepend-inner-icon="mdi-certificate-outline" hint="Only if the certificate of the mail server comes from the client's own authority." persistent-hint :error-messages="errors.authority_file" />
      </template>
      <header-rows v-model="form.headers" :errors="errors.headers" />
    </form-dialog>
    <form-dialog v-model="deleting" title="Delete sender?" button-text="Delete" color="error" :busy="busy" @submit="remove">
      <p>“{{ current?.name }}” and its password are removed.</p>
    </form-dialog>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { api } from '@/api/client';
import type { Company, Encryption, Sender } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { day } from '@/util/format';
import { base64, ENCRYPTION_ITEMS, ENCRYPTIONS } from '@/util/mailServer';
import ActionMenu, { type Action } from '@/components/ActionMenu.vue';
import FormDialog from '@/components/FormDialog.vue';
import HeaderRows, { filledIn, headerRow } from '@/components/HeaderRows.vue';
import MailboxCard from '@/components/MailboxCard.vue';

const PORTS: Record<Encryption, string> = { starttls: '587', tls: '465', none: '25' };
const props = defineProps<{ company: Company }>();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('name', 'from_name', 'from_address', 'host', 'encryption', 'port', 'username', 'password', 'per_minute', 'authority_file', 'headers');
const items = ref<Sender[] | null>(null);
const editing = ref(false);
const deleting = ref(false);
/** The sender in the form; `null` for a new one. */
const current = ref<Sender | null>(null);
/** What the last check said, by sender. */
const checks = ref<Record<string, { ok: boolean; message: string }>>({});
const url = `/api/v1/companies/${props.company.id}/senders`;
const canChange = computed(() => props.company.roles.includes('operator'));

function filled(s: Sender | null) {
  return {
    name: s?.name ?? '',
    from_name: s?.from_name ?? '',
    from_address: s?.from_address ?? '',
    host: s?.host ?? '',
    encryption: s?.encryption ?? ('starttls' as Encryption),
    port: String(s?.port ?? 587),
    username: s?.username ?? '',
    password: '',
    per_minute: String(s?.per_minute ?? 30),
    authority: null as File | File[] | null,
    forget: false,
    headers: (s?.headers ?? []).map(headerRow),
  };
}
const form = ref(filled(null));

async function load() {
  try {
    items.value = await api<Sender[]>('GET', url);
  } catch (e) {
    toast.error(e);
  }
}
onMounted(load);
function start(s: Sender | null) {
  current.value = s;
  form.value = filled(s);
  errors.value = {};
  editing.value = true;
}
function encrypt(to: Encryption) {
  // Whoever typed another port wants it.
  if (form.value.port === PORTS[form.value.encryption]) form.value.port = PORTS[to];
  form.value.encryption = to;
}
async function save() {
  const { authority, forget, password, port, per_minute, headers, ...body } = form.value;
  const file = [authority].flat()[0];
  const saved = await submit(async () => {
    const all = {
      ...body,
      headers: filledIn(headers),
      port: port ? Number(port) : null,
      per_minute: per_minute ? Number(per_minute) : null,
      ...(password ? { password } : {}),
      ...(file ? { authority_file: await base64(file) } : forget ? { authority_file: null } : {}),
    };
    return current.value ? api<Sender>('PATCH', `/api/v1/senders/${current.value.id}`, all) : api<Sender>('POST', url, all);
  });
  if (!saved) return;
  delete checks.value[saved.id];
  editing.value = false;
  await load();
}
async function check(s: Sender) {
  delete checks.value[s.id];
  const said = await submit(() => api<{ ok: boolean; message: string }>('POST', `/api/v1/senders/${s.id}/check`, {}));
  if (said) checks.value[s.id] = said;
}
async function remove() {
  const gone = await submit(() => api('DELETE', `/api/v1/senders/${current.value?.id}`).then(() => true));
  if (!gone) return;
  deleting.value = false;
  await load();
}
const actions = (s: Sender): Action[] => [
  { title: 'Check the sign-in', icon: 'mdi-connection', disabled: busy.value, run: () => check(s) },
  { title: 'Change', icon: 'mdi-pencil-outline', run: () => start(s) },
  {
    title: 'Delete',
    icon: 'mdi-delete-outline',
    run: () => {
      current.value = s;
      deleting.value = true;
    },
  },
];
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; }
.check { display: flex; gap: 6px; align-items: flex-start; font-size: 0.8125rem; margin: 2px 0 6px; }
.check--ok { color: rgb(var(--v-theme-success)); }
.check--bad { color: rgb(var(--v-theme-error)); }
</style>
