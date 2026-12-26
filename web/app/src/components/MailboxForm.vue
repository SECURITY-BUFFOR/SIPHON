<template>
  <form-dialog v-model="open" title="Mailbox for reported emails" :busy="busy" @submit="save">
    <v-btn-toggle v-model="form.kind" mandatory density="compact" variant="outlined" divided role="group" aria-label="Where the mailbox is">
      <v-btn value="imap">IMAP</v-btn>
      <v-btn value="microsoft">Microsoft 365</v-btn>
    </v-btn-toggle>
    <p v-if="form.kind === 'microsoft'" class="ax-meta">Microsoft 365 takes no passwords for mailboxes. The client's administrator registers SIPHON as an app and gives it access to this one mailbox. The guide “Emails” has every step.</p>
    <v-text-field v-model="form.address" label="Address of the mailbox" placeholder="phishing@example.com" autofocus :error-messages="errors.address" />
    <template v-if="form.kind === 'imap'">
      <v-text-field v-model="form.host" label="Mail server" placeholder="imap.example.com" :error-messages="errors.host" />
      <v-select :model-value="form.encryption" label="Encryption" :items="ENCRYPTION_ITEMS" :hint="form.encryption === 'none' ? 'The password and all emails can be read on the way.' : ''" persistent-hint :error-messages="errors.encryption" @update:model-value="encrypt" />
      <v-text-field v-model="form.port" label="Port" type="number" min="1" max="65535" :error-messages="errors.port" />
      <v-text-field v-model="form.username" label="Username" autocomplete="off" hint="Empty if it is the address." persistent-hint :error-messages="errors.username" />
      <v-text-field v-model="form.password" label="Password" type="password" autocomplete="new-password" :hint="mailbox?.kind === 'imap' ? 'Empty keeps the stored one.' : ''" persistent-hint :error-messages="errors.password" />
    </template>
    <template v-else>
      <v-text-field v-model="form.tenant" label="Directory (tenant) ID" autocomplete="off" :error-messages="errors.tenant" />
      <v-text-field v-model="form.app" label="Application (client) ID" autocomplete="off" :error-messages="errors.app" />
      <v-text-field v-model="form.secret" label="Client secret (its value)" type="password" autocomplete="new-password" :hint="mailbox?.kind === 'microsoft' ? 'Empty keeps the stored one.' : ''" persistent-hint :error-messages="errors.secret" />
    </template>
    <v-text-field v-model="form.folder" label="Folder" hint="INBOX is the one where emails arrive." persistent-hint :error-messages="errors.folder" />
    <template v-if="form.kind === 'microsoft' || form.encryption !== 'none'">
      <p v-if="mailbox?.authority && mailbox.kind === form.kind && !form.forget">Trusts “{{ mailbox.authority.name }}” until {{ day(mailbox.authority.until) }}. <v-btn variant="text" size="small" @click="form.forget = true">Remove</v-btn></p>
      <v-file-input v-model="form.authority" label="Certificate of an authority" accept=".pem,.crt,.cer,.der" prepend-icon="" prepend-inner-icon="mdi-certificate-outline" :hint="form.kind === 'imap' ? 'Only if the certificate of the mail server comes from the client\'s own authority.' : 'Only if your own network opens encrypted connections.'" persistent-hint :error-messages="errors.authority_file" />
    </template>
  </form-dialog>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue';
import { api } from '@/api/client';
import type { Encryption, Mailbox } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { day } from '@/util/format';
import { base64, ENCRYPTION_ITEMS } from '@/util/mailServer';
import FormDialog from '@/components/FormDialog.vue';

const PORTS: Record<Encryption, string> = { starttls: '143', tls: '993', none: '143' };
const props = defineProps<{ url: string; mailbox: Mailbox | null }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [now: Mailbox] }>();
const { busy, errors, submit } = useSubmit('address', 'host', 'encryption', 'port', 'username', 'password', 'tenant', 'app', 'secret', 'folder', 'authority_file');

function filled(m: Mailbox | null) {
  const imap = m?.kind === 'imap' ? m : null;
  const microsoft = m?.kind === 'microsoft' ? m : null;
  return {
    kind: m?.kind ?? ('imap' as Mailbox['kind']),
    address: m?.address ?? '',
    folder: m?.folder ?? 'INBOX',
    host: imap?.host ?? '',
    encryption: imap?.encryption ?? ('tls' as Encryption),
    port: String(imap?.port ?? 993),
    username: imap && imap.username !== imap.address ? imap.username : '',
    password: '',
    tenant: microsoft?.tenant ?? '',
    app: microsoft?.app ?? '',
    secret: '',
    authority: null as File | File[] | null,
    forget: false,
  };
}
const form = ref(filled(null));
watch(open, (now) => {
  if (!now) return;
  form.value = filled(props.mailbox);
  errors.value = {};
});
function encrypt(to: Encryption) {
  // Whoever typed another port wants it.
  if (form.value.port === PORTS[form.value.encryption]) form.value.port = PORTS[to];
  form.value.encryption = to;
}
async function save() {
  const f = form.value;
  const file = [f.authority].flat()[0];
  const saved = await submit(async () => {
    const all = {
      kind: f.kind,
      address: f.address,
      folder: f.folder,
      ...(f.kind === 'imap'
        ? { host: f.host, encryption: f.encryption, port: f.port ? Number(f.port) : null, username: f.username, ...(f.password ? { password: f.password } : {}) }
        : { tenant: f.tenant, app: f.app, ...(f.secret ? { secret: f.secret } : {}) }),
      ...(file ? { authority_file: await base64(file) } : f.forget ? { authority_file: null } : {}),
    };
    return api<Mailbox>('PUT', props.url, all);
  });
  if (!saved) return;
  open.value = false;
  emit('saved', saved);
}
</script>
