<template>
  <p v-if="from" class="ax-meta"><a :href="from.href" target="_blank" rel="noopener noreferrer">{{ from.text }}</a></p>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import { credit } from '@/util/countries';

const props = defineProps<{ type: string | null | undefined }>();
const from = computed(() => credit(props.type));
</script>
