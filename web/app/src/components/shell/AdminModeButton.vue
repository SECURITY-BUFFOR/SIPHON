<template>
  <v-btn
    v-if="auth.can.superuser"
    :variant="on ? 'flat' : 'outlined'"
    :color="on ? 'warning' : undefined"
    size="small"
    class="admin-mode"
    :title="on ? 'Administrator mode is on' : 'Administrator mode is off'"
    :aria-label="on ? 'Switch off administrator mode' : 'Switch on administrator mode'"
    :loading="busy"
    @click="turn"
  >
    <v-icon :icon="on ? 'mdi-shield-account' : 'mdi-shield-account-outline'" size="18" />
    <span class="words">Administrator mode</span>
    <v-icon :icon="on ? 'mdi-toggle-switch' : 'mdi-toggle-switch-off-outline'" size="22" class="words" />
  </v-btn>
</template>

<script setup lang="ts">
import { computed, ref } from 'vue';
import { useAdminMode } from '@/composables/admin';
import { useAuthStore } from '@/stores/auth';

const auth = useAuthStore();
const { switchOn, switchOff } = useAdminMode();
const on = computed(() => auth.can.admin);
const busy = ref(false);

async function turn() {
  busy.value = true;
  await (on.value ? switchOff() : switchOn());
  busy.value = false;
}
</script>

<style scoped>
.admin-mode { flex-shrink: 0; min-width: 0; }
.words { margin-left: 8px; }
@media (max-width: 760px) {
  .words { display: none; }
}
</style>
