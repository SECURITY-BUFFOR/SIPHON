<template>
  <v-combobox
    :model-value="modelValue" :items="offers" label="Tags" multiple chips closable-chips clear-on-select hide-selected :delimiters="[',']"
    hint="Choose some, or type a new one and press Enter." persistent-hint :error-messages="errors"
    @update:model-value="(tags: string[]) => emit('update:modelValue', known(tags, offers))"
  >
    <template #chip="{ props: p, item }"><v-chip v-bind="p" :close-label="`Remove ${item.title}`" /></template>
  </v-combobox>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { api } from '@/api/client';
import { known, offered } from '@/util/tags';

/** `url` lists the tags that are in use where the scenario is, or will be. */
const props = defineProps<{ modelValue: string[]; url: string; errors?: string[] }>();
const emit = defineEmits<{ 'update:modelValue': [tags: string[]] }>();
const used = ref<string[]>([]);
const offers = computed(() => offered(used.value));
onMounted(async () => {
  // Without them there are still the common ones, and everything can be typed.
  used.value = await api<string[]>('GET', props.url).catch(() => []);
});
</script>
