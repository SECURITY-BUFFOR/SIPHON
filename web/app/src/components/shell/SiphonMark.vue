<template>
  <svg :width="size" :height="size" viewBox="0 0 64 64" aria-hidden="true" class="siphon-mark">
    <rect width="64" height="64" fill="rgb(var(--v-theme-primary))" />
    <path d="M50 12v9H26l-4 4v2l4 4h18l7 7v7l-7 7H30v-9h10l2-2v-1l-2-2H22l-9-9v-8l9-9z M20 43l5 7v3l-3 3h-4l-3-3v-3z" fill="rgb(var(--v-theme-on-primary))" />
  </svg>
</template>

<script setup lang="ts">
withDefaults(defineProps<{ size?: number }>(), { size: 24 });
</script>
