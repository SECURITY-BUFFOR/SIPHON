<template>
  <div>
    <p class="muted">Click a block to put it behind what is selected, or drag it to its place.</p>
    <details :open="!CLOSED.has(OWN)" role="group" :aria-label="`${OWN}: blocks`" @toggle="(e) => kept(OWN, e)">
      <summary class="ax-label">{{ OWN }}</summary>
      <slot />
    </details>
    <details v-for="g in email ? EMAIL_BLOCKS : BLOCKS" :key="g.group" :open="!CLOSED.has(g.group)" role="group" :aria-label="`${g.group}: blocks`" @toggle="(e) => kept(g.group, e)">
      <summary class="ax-label">{{ g.group }}</summary>
      <div class="blocks">
        <button v-for="b in g.blocks" :key="b.what" type="button" class="block" @click="emit('insert', b.what)" @pointerdown="(e) => begin(e, b.title, pull(b.what))">
          <v-icon v-if="b.icon" :icon="b.icon" size="20" aria-hidden="true" />
          <svg v-else viewBox="0 0 44 30" width="44" height="30" aria-hidden="true">
            <path :d="drawing(b.what).fill" fill="currentColor" />
            <path :d="drawing(b.what).line" fill="none" stroke="currentColor" />
          </svg>
          {{ b.title }}
        </button>
      </div>
    </details>
  </div>
</template>

<script lang="ts">
/** Groups that somebody closed stay closed, on other pages too. */
const CLOSED = new Set<string>();
const OWN = 'Your own';
</script>

<script setup lang="ts">
import { usePull, type Pull } from '@/composables/pull';
import type { New, Ready } from '@/editor/source';
import { DRAWINGS } from '@/util/drawings';
import { BLOCKS, EMAIL_BLOCKS } from '@/util/element';

defineProps<{
  email?: boolean;
  /** What happens when a block is dragged. */
  pull: (what: New) => Pull;
}>();
const emit = defineEmits<{ insert: [what: New] }>();
const begin = usePull();
const drawing = (what: New) => DRAWINGS[what as Ready] ?? {};
function kept(group: string, e: Event) {
  if ((e.currentTarget as HTMLDetailsElement).open) CLOSED.delete(group);
  else CLOSED.add(group);
}
</script>

<style scoped>
.muted { font-size: 13px; margin: 0 0 12px; }
details + details { margin-top: 14px; }
summary { margin: 0 0 6px; cursor: pointer; }
.blocks { display: grid; grid-template-columns: repeat(auto-fill, minmax(88px, 1fr)); gap: 6px; }
.block {
  display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 4px; min-height: 60px; padding: 6px 4px; border: 1px solid var(--ax-line);
  font-size: 12px; line-height: 1.25; text-align: center; cursor: grab; user-select: none;
}
.block:hover { border-color: rgb(var(--v-theme-primary)); }
</style>
