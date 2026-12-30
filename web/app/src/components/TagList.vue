<template>
  <ul v-if="tags.length" class="tags" aria-label="Tags">
    <li v-for="tag in tags" :key="tag">
      <button v-if="chosen" type="button" class="tag" :class="{ on: isChosen(chosen, tag) }" :aria-pressed="isChosen(chosen, tag)" :title="isChosen(chosen, tag) ? 'Show others again' : `Show only “${tag}”`" @click.stop="emit('toggle', tag)">{{ tag }}</button>
      <span v-else class="tag">{{ tag }}</span>
    </li>
  </ul>
</template>

<script setup lang="ts">
import { isChosen } from '@/util/tags';

/** With `chosen` each tag is a button for the filter of a list. */
defineProps<{ tags: string[]; chosen?: string[] }>();
const emit = defineEmits<{ toggle: [tag: string] }>();
</script>

<style scoped>
.tags { display: flex; flex-wrap: wrap; gap: 4px; margin: 0; padding: 0; list-style: none; }
.tags li { min-width: 0; max-width: 100%; }
.tag { display: block; max-width: 100%; padding: 1px 7px; border: 1px solid var(--ax-line); font-size: 12px; line-height: 18px; text-align: left; overflow-wrap: anywhere; }
button.tag { cursor: pointer; }
button.tag:hover { border-color: currentColor; }
.on { background: rgb(var(--v-theme-primary)); border-color: rgb(var(--v-theme-primary)); color: rgb(var(--v-theme-on-primary)); }
</style>
