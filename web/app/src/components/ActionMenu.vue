<template>
  <v-menu @after-enter="enter">
    <template #activator="{ props: p }">
      <slot :props="p"><v-btn v-bind="p" icon="mdi-dots-horizontal" variant="text" size="small" :aria-label="label" /></slot>
    </template>
    <v-list ref="list" role="menu" density="compact" :aria-label="label">
      <v-list-item v-for="a in actions" :key="a.title" role="menuitem" :prepend-icon="a.icon" :title="a.title" :disabled="a.disabled" :aria-disabled="a.disabled ? 'true' : undefined" @click="a.run" />
    </v-list>
  </v-menu>
</template>

<script setup lang="ts">
import { ref } from 'vue';
import type { VList } from 'vuetify/components';

export type Action = { title: string; icon: string; disabled?: boolean; run: () => unknown };
defineProps<{ label: string; actions: Action[] }>();
const list = ref<VList>();
/** Whoever opens it with the keyboard goes on in it. */
function enter() {
  if (!list.value?.$el.contains(document.activeElement)) list.value?.focus('first');
}
</script>
