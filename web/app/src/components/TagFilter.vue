<template>
  <v-autocomplete v-model="chosen" :items="items" label="Tags" multiple chips closable-chips clear-on-select hide-details>
    <template #chip="{ props: p, item }"><v-chip v-bind="p" :close-label="`Remove ${item.title}`" /></template>
  </v-autocomplete>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import { counted } from '@/util/tags';

/** A scenario fits when it has all of the chosen tags. */
const props = defineProps<{ scenarios: { tags: string[] }[] }>();
const chosen = defineModel<string[]>({ required: true });
const items = computed(() => counted(props.scenarios).map(({ tag, count }) => ({ value: tag, title: tag, props: { subtitle: count === 1 ? '1 scenario' : `${count} scenarios` } })));
</script>
