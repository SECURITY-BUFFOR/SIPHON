<template>
  <div>
    <v-card class="pa-4 mb-4">
      <v-row dense>
        <template v-if="!hideSignIn">
          <v-col cols="12" md="6"><v-text-field v-model="form.username" label="Username" :readonly="!canEdit" /></v-col>
          <v-col cols="12" md="6"><v-text-field v-model="form.email" label="Email" :readonly="!canEdit" /></v-col>
        </template>
        <v-col cols="6" md="2"><v-text-field v-model="form.title_before" label="Title" :readonly="!canEdit" /></v-col>
        <v-col cols="6" md="3"><v-text-field v-model="form.first_name" label="First name" :readonly="!canEdit" /></v-col>
        <v-col cols="6" md="2"><v-text-field v-model="form.middle_name" label="Middle name" :readonly="!canEdit" /></v-col>
        <v-col cols="6" md="3"><v-text-field v-model="form.last_name" label="Last name" :readonly="!canEdit" /></v-col>
        <v-col cols="12" md="2"><v-text-field v-model="form.title_after" label="Suffix" :readonly="!canEdit" /></v-col>
        <v-col cols="12" md="6"><v-text-field v-model="form.phone" label="Phone" :readonly="!canEdit" /></v-col>
        <v-col cols="12" md="6"><v-text-field v-model="form.mobile" label="Mobile" :readonly="!canEdit" /></v-col>
      </v-row>
    </v-card>
    <v-card v-if="showRoles" class="pa-4 mb-4">
      <div class="text-subtitle-1 mb-2">Permissions</div>
      <v-row dense>
        <v-col v-for="r in ROLES" :key="r.key" cols="12" sm="6">
          <v-checkbox v-model="form[r.key]" :label="r.label" :hint="r.hint" persistent-hint density="compact" :readonly="!canEditRoles" />
        </v-col>
      </v-row>
      <v-checkbox v-model="form.is_active" label="Active" density="compact" :readonly="!canEditRoles" class="mt-2" />
    </v-card>
  </div>
</template>

<script setup lang="ts">
import type { User } from '@/api/types';

defineProps<{ form: Partial<User> & Record<string, unknown>; canEdit: boolean; canEditRoles: boolean; showRoles: boolean; hideSignIn?: boolean }>();
const ROLES: { key: keyof User; label: string; hint: string }[] = [
  { key: 'is_superuser', label: 'Administrator', hint: 'Accounts, companies, settings and backups, after switching on administrator mode' },
  { key: 'is_manager', label: 'Manager', hint: 'Creates companies and becomes the manager of each. Sees no others without a role in them' },
  { key: 'is_library_editor', label: 'Library editor', hint: 'Changes the scenario library that all companies use' },
];
</script>
