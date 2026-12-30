<template>
  <div class="page page-narrow">
    <div class="page-header"><h1 class="ax-h1">Settings</h1></div>
    <v-card class="pa-4 mb-4">
      <v-form class="fields" @submit.prevent="save">
        <v-text-field v-model="form.name" label="Name" :error-messages="errors.name" />
        <v-text-field v-model="form.support_address" label="Support address" type="email" hint="Where employees report suspicious emails. Pages and emails can show it. Can stay empty." persistent-hint :error-messages="errors.support_address" />
        <time-zone-field v-model="form.time_zone" :error-messages="errors.time_zone" />
        <v-text-field v-model="form.colour" label="Colour" hint="Used with the logo on pages and in emails." persistent-hint :error-messages="errors.colour">
          <template #prepend-inner><input v-model="form.colour" type="color" class="swatch" aria-label="Pick a colour" /></template>
        </v-text-field>
        <div class="text-right"><v-btn type="submit" color="primary" :loading="busy" :disabled="!changed">Save</v-btn></div>
      </v-form>
    </v-card>
    <v-card class="pa-4 mb-4">
      <h2 class="ax-h3 mb-3">Logo</h2>
      <div class="d-flex align-center flex-wrap" style="gap: 16px">
        <company-logo :company="company" :px="64" :alt="`Logo of ${company.name}`" />
        <file-button label="Logo file" :button-text="company.logo ? 'Replace logo' : 'Upload logo'" accept="image/png,image/jpeg,image/webp" :loading="sending" @file="setLogo" />
        <span class="ax-meta">PNG, JPEG or WebP, at most 1 MB.</span>
      </div>
    </v-card>
    <v-card v-if="auth.can.admin" class="pa-4">
      <h2 class="ax-h3 mb-1">Delete company</h2>
      <p class="ax-meta mb-3">Possible only while the company has no engagements.</p>
      <confirm-dialog title="Delete company?" text="The company, its services and its members' roles are removed." button-text="Delete" :confirm-input="company.name" :action="remove">
        <template #activator="{ props: p }"><v-btn v-bind="p" variant="outlined" color="error" prepend-icon="mdi-delete">Delete company</v-btn></template>
      </confirm-dialog>
    </v-card>
  </div>
</template>

<script setup lang="ts">
import { computed, ref } from 'vue';
import { useRouter } from 'vue-router';
import { isEqual } from 'lodash-es';
import { api, apiFile } from '@/api/client';
import type { Company } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useAuthStore } from '@/stores/auth';
import { useToastStore } from '@/stores/toast';
import CompanyLogo from '@/components/CompanyLogo.vue';
import ConfirmDialog from '@/components/ConfirmDialog.vue';
import FileButton from '@/components/FileButton.vue';
import TimeZoneField from '@/components/TimeZoneField.vue';

const props = defineProps<{ company: Company }>();
const emit = defineEmits<{ changed: [company: Company] }>();
const router = useRouter();
const auth = useAuthStore();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('name', 'support_address', 'time_zone', 'colour');
const { busy: sending, submit: send } = useSubmit();
const fields = ({ name, support_address, time_zone, colour }: Company) => ({ name, support_address, time_zone, colour });
const form = ref(fields(props.company));
const changed = computed(() => !isEqual(form.value, fields(props.company)));
const url = `/api/v1/companies/${props.company.id}`;

async function save() {
  const now = await submit(() => api<Company>('PATCH', url, form.value));
  if (!now) return;
  emit('changed', now);
  form.value = fields(now);
  toast.success('Company saved');
}
async function setLogo(file: File) {
  const now = await send(() => apiFile<Company>('PUT', `${url}/logo`, file));
  if (now) emit('changed', now);
}
async function remove() {
  try {
    await api('DELETE', url);
    await router.push({ name: 'companies' });
  } catch (e) {
    toast.error(e);
  }
}
</script>

<style scoped>
.fields { display: flex; flex-direction: column; gap: 14px; }
.swatch { width: 24px; height: 24px; padding: 0; border: 1px solid rgba(var(--v-theme-on-surface), 0.5); background: none; cursor: pointer; }
.swatch::-webkit-color-swatch-wrapper { padding: 0; }
.swatch::-webkit-color-swatch { border: 0; }
</style>
