<template>
  <section aria-labelledby="fields" class="part">
    <h2 id="fields" class="ax-h3">Fields on this page</h2>
    <ul v-if="fields.length" class="plain">
      <li v-for="f in fields" :key="f.name">
        <div class="two">
          <button type="button" class="link mono" title="Show it in the page" @click="emit('reveal', f.name)">{{ f.name }}</button>
          <span v-if="readonly" class="muted">{{ HANDLING[f.handling] }}</span>
          <v-select v-else :model-value="f.handling" :aria-label="`What happens with ${f.name}`" :items="handlings(fields)" density="compact" hide-details @update:model-value="(handling: Handling) => set(f, { handling })" />
        </div>
        <div v-if="readonly">{{ f.label }}</div>
        <v-text-field v-else :model-value="f.label" :aria-label="`Label of ${f.name}`" density="compact" hide-details maxlength="100" @change="(e: Event) => set(f, { label: (e.target as HTMLInputElement).value })" />
      </li>
    </ul>
    <p v-else class="muted">People cannot fill in anything here.</p>
    <template v-if="fields.some((f) => isPassword(f.handling))">
      <v-checkbox :model-value="out" label="Do not collect passwords" density="compact" hide-details :readonly="readonly" :disabled="busy" @update:model-value="(on: boolean | null) => emit('leaveOut', !!on)" />
      <p v-if="!out" class="muted">When this is on, only the first and last character and the length leave the browser.</p>
      <template v-else>
        <p class="muted">Of “Summer2024!” only <span class="mono">S***!***11</span> is sent, and nobody can see the rest later.</p>
        <p v-if="script">The script <button type="button" class="link mono" @click="emit('openScript')">{{ SCRIPT }}</button> does it in the browser. You can change it.</p>
        <p v-else>
          The page does not use {{ SCRIPT }}. Unless another script does it, whole passwords get as far as the agent, which shortens them.
          <button v-if="!readonly" type="button" class="link" @click="emit('leaveOut', true)">Use the script</button>
        </p>
      </template>
    </template>
  </section>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { Handling, StageField } from '@/api/types';
import { SCRIPT } from '@/util/passwords';
import { HANDLING, handlings, isPassword, leavesOut } from '@/util/scenario';

/** `script`: the page uses the one that leaves passwords out. */
const props = defineProps<{ fields: StageField[]; script: boolean; busy: boolean; readonly?: boolean }>();
const emit = defineEmits<{ change: [fields: StageField[]]; reveal: [name: string]; leaveOut: [on: boolean]; openScript: [] }>();
const out = computed(() => leavesOut(props.fields));
function set(field: StageField, change: Partial<StageField>) {
  emit('change', props.fields.map((f) => (f.name === field.name ? { ...f, ...change } : f)));
}
</script>

<style scoped>
.two { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 196px); align-items: center; gap: 8px; margin-bottom: 6px; }
</style>
