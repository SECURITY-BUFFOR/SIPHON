<template>
  <div>
    <div class="colour">
      <label :for="id">{{ label }}</label>
      <input :id="id" type="color" :value="shown" @change="(e) => emit('change', throughLike((e.target as HTMLInputElement).value, own))" />
      <v-btn
        v-if="look.company.value"
        icon="mdi-domain"
        variant="text"
        size="x-small"
        :aria-label="`Use the company’s colour as ${label.toLowerCase()}`"
        :title="`Use the company’s colour as ${label.toLowerCase()}`"
        :aria-pressed="own === COMPANY"
        :color="own === COMPANY ? 'primary' : undefined"
        @click="emit('change', COMPANY)"
      />
      <v-btn v-if="own || look.differ(property)" icon="mdi-undo-variant" variant="text" size="x-small" :aria-label="`${label} as before`" :title="`${label} as before`" @click="emit('change', '')" />
    </div>
    <button v-if="beaten" type="button" class="link beaten" @click="beaten.go">{{ beaten.title }}</button>
  </div>
</template>

<script setup lang="ts">
// One colour of an element.
import { computed, useId } from 'vue';
import { useLook } from '@/composables/look';
import { COMPANY, solidColour, throughLike } from '@/util/look';

const props = defineProps<{ label: string; property: string; /** Instead of what is written there. */ value?: string }>();
const emit = defineEmits<{ change: [colour: string] }>();
const look = useLook();
const id = useId();
const own = computed(() => props.value ?? look.own(props.property));
const shown = computed(() => solidColour(own.value, look.company.value ?? '#000000') ?? solidColour(props.value === undefined ? look.seen(props.property) : '', '#000000') ?? '#ffffff');
const beaten = computed(() => look.beaten(props.property));
</script>

<style scoped>
.colour { display: flex; align-items: center; gap: 4px; min-height: 32px; }
.colour label { flex: 1; font-size: 13px; }
.colour input { width: 34px; height: 26px; padding: 2px; border: 1px solid rgba(var(--v-theme-on-surface), 0.5); background: none; cursor: pointer; }
.beaten { font-size: 12px; text-align: left; }
</style>
