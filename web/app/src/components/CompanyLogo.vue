<template>
  <img v-if="company.logo" :src="company.logo" :alt="alt" class="logo" :style="size" />
  <span v-else class="logo letter" :style="{ ...size, background: company.colour }" aria-hidden="true">{{ company.name.charAt(0).toUpperCase() }}</span>
</template>

<script setup lang="ts">
import { computed } from 'vue';

const props = withDefaults(defineProps<{ company: { name: string; colour: string; logo: string | null }; px?: number; alt?: string }>(), { px: 28, alt: '' });
const size = computed(() => ({ width: `${props.px}px`, height: `${props.px}px`, fontSize: `${props.px / 2}px` }));
</script>

<style scoped>
.logo { flex: none; display: inline-grid; place-items: center; object-fit: contain; }
.letter { border: 1px solid var(--ax-line); color: #fff; font-weight: 600; line-height: 1; }
</style>
