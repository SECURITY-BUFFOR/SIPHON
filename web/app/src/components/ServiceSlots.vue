<template>
  <div v-if="pages.length" class="slots">
    <h3 class="ax-h3">What the pages imitate</h3>
    <div v-for="p in pages" :key="p.id" role="group" :aria-label="p.name" class="slot">
      <div class="about">
        <b>{{ p.name }}</b>
        <div class="ax-meta">asks for the password of {{ oneOf(p.service_kind ?? '') }}</div>
      </div>
      <v-select v-model="choices[p.id]" label="Service" :items="items(p)" hide-details />
    </div>
    <p v-if="error" class="ax-problem">{{ error }}</p>
    <p v-if="!services.length" class="ax-meta">{{ company }} has no service yet. An operator adds them under “Services”.</p>
    <p v-else-if="open" class="ax-meta">A campaign does not start before every page has its service.</p>
  </div>
</template>

<script setup lang="ts">
// The services of a company for the pages of a copy that ask for a password.
import { computed } from 'vue';
import type { Service, StageShort } from '@/api/types';
import { oneOf, type Choices } from '@/util/services';

const props = defineProps<{ pages: StageShort[]; services: Service[]; company: string; error?: string }>();
const choices = defineModel<Choices>({ required: true });
const open = computed(() => props.pages.some((p) => !choices.value[p.id]));
/** Those of the right kind come first. */
function items(p: StageShort) {
  const fits = (s: Service) => Number(s.kind === p.service_kind);
  const list = [...props.services].sort((a, b) => fits(b) - fits(a));
  return [...list.map((s) => ({ value: s.id, title: s.name })), { value: null, title: 'Choose later' }];
}
</script>

<style scoped>
.slots { display: flex; flex-direction: column; gap: 8px; }
.slot { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); align-items: center; gap: 8px 16px; padding: 10px 0; border-top: 1px solid var(--ax-line); }
.about { overflow-wrap: anywhere; }
@media (max-width: 480px) { .slot { grid-template-columns: minmax(0, 1fr); } }
</style>
