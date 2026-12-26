<template>
  <v-autocomplete ref="field" v-model="zone" :items="zones" label="Time zone" :hint="hint" persistent-hint @update:focused="(on) => on && selectText()" @click:control="selectText" />
</template>

<script setup lang="ts">
import { computed, nextTick, ref, type ComponentPublicInstance } from 'vue';

withDefaults(defineProps<{ hint?: string }>(), { hint: 'New engagements start and end in this time zone.' });
const zone = defineModel<string>({ required: true });
const zones = computed(() => [...new Set([zone.value, ...Intl.supportedValuesOf('timeZone')])].filter(Boolean).sort());

/** So that typing replaces the zone that is there instead of adding to it. */
const field = ref<ComponentPublicInstance | null>(null);
async function selectText() {
  await nextTick();
  (field.value?.$el as HTMLElement | undefined)?.querySelector('input')?.select();
}
</script>
