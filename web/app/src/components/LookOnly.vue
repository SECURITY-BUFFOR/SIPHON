<template>
  <div class="look-only" role="note">
    <span><b>You can only look at this {{ noun }}.</b> {{ why }}</span>
    <v-btn v-if="administrator" variant="outlined" size="small" @click="enableAdmin">Switch on administrator mode</v-btn>
    <v-btn v-else-if="usable" variant="outlined" size="small" :to="{ name: 'scenario', params: { scenarioId: scenario.id } }">Go to the scenario</v-btn>
  </div>
</template>

<script setup lang="ts">
// Why somebody cannot change a page, and what to do about it.
import { computed } from 'vue';
import type { Scenario } from '@/api/types';
import { useAdminMode } from '@/composables/admin';
import { useAuthStore } from '@/stores/auth';

const props = defineProps<{ scenario: Scenario; noun: string }>();
const auth = useAuthStore();
const enableAdmin = useAdminMode();
const ended = computed(() => props.scenario.campaign?.state === 'ended');
const administrator = computed(() => !!props.scenario.library && auth.can.superuser && !auth.can.admin);
const usable = computed(() => !!props.scenario.library && auth.operatorOf.length > 0);
const why = computed(() => {
  if (ended.value) return 'Its campaign is over, so it stays as people saw it.';
  if (administrator.value) return 'It belongs to the library, which administrators and library editors change.';
  if (usable.value) return 'It belongs to the library. Press “Use” in its scenario to get a copy for a company that you can change.';
  if (props.scenario.library) return 'It belongs to the library, which administrators and library editors change.';
  return `Only operators of ${props.scenario.company?.name ?? 'this company'} can change it.`;
});
</script>

<style scoped>
.look-only { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 14px; padding: 8px 16px; border-bottom: 1px solid var(--ax-line); overflow-wrap: anywhere; }
</style>
