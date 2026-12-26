<template>
  <div class="sides">
    <div class="all">
      <look-field :label="label" :property="property" @change="(value) => look.set({ [property]: value || null })" />
      <v-btn icon="mdi-arrow-expand-all" variant="text" size="small" :aria-label="`${label} for each ${what}`" :title="`${label} for each ${what}`" :aria-expanded="open" :color="open ? 'primary' : undefined" @click="each = !open" />
    </div>
    <div v-if="open" class="each">
      <look-field v-for="x in parts" :key="x.property" :label="`${label}: ${x.title}`" :property="x.property" @change="(value) => look.set({ [x.property]: value || null })" />
    </div>
  </div>
</template>

<script setup lang="ts">
// A size for all sides or corners of an element, or one for each.
import { computed, ref } from 'vue';
import { useLook } from '@/composables/look';
import LookField from '@/components/LookField.vue';

const props = defineProps<{ label: string; property: string; what: 'side' | 'corner'; parts: { property: string; title: string }[] }>();
const look = useLook();
/** What somebody wanted to see. Otherwise it depends on whether they differ. */
const each = ref<boolean | null>(null);
const open = computed(() => each.value ?? (look.own(props.property) === '' && props.parts.some((x) => look.own(x.property) !== '')));
</script>

<style scoped>
.sides { grid-column: 1 / -1; display: grid; gap: 12px; }
.all { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 4px; }
.each { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px 10px; }
</style>
