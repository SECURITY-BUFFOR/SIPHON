<template>
  <div class="look-field">
    <v-select
      v-if="items"
      :label="label"
      :model-value="look.differ(property) ? null : (value ?? look.own(property))"
      :items="all"
      density="compact"
      hide-details
      @update:model-value="(now: string) => emit('change', now)"
    />
    <v-text-field
      v-else
      :key="String(look.again.value)"
      :label="label"
      :model-value="value ?? look.own(property)"
      :placeholder="hint ?? shown"
      persistent-placeholder
      density="compact"
      :hide-details="!wrong"
      :error-messages="wrong ? (check ? check.hint : plain ? 'Write a number such as 2 or 1.5.' : look.unit(property) === 'mm' ? 'Write millimetres such as 5, or a size such as 50%.' : 'Write a size such as 16 or 1.5em.') : undefined"
      @change="(e: Event) => typed((e.target as HTMLInputElement).value)"
    />
    <button v-if="beaten" type="button" class="link beaten" @click="beaten.go">{{ beaten.title }}</button>
  </div>
</template>

<script setup lang="ts">
// One thing about the look of an element: a size to type, or a list to choose from.
import { computed, ref, watch } from 'vue';
import { useLook } from '@/composables/look';
import type { Choice } from '@/util/look';
import { withUnit } from '@/util/units';

const props = defineProps<{
  label: string;
  property: string;
  items?: Choice[];
  /** Instead of what is written there. */
  value?: string;
  /** Shown in the empty field. */
  hint?: string;
  /** When it is only a part of the value. */
  check?: { fits: RegExp; hint: string };
  /** Numbers have no unit. */
  plain?: boolean;
}>();
const emit = defineEmits<{ change: [value: string] }>();
const look = useLook();
const wrong = ref(false);
watch(look.again, () => (wrong.value = false));
const beaten = computed(() => look.beaten(props.property));
/** Nobody needs thousandths of a pixel. */
const shown = computed(() => withUnit(look.seen(props.property), look.unit(props.property)));
/** What is written there and not in the list stands in it as it is. */
const all = computed(() => {
  const now = props.value ?? look.own(props.property);
  const list = [{ value: '', title: 'As before' }, ...props.items!];
  return list.some((x) => x.value === now) ? list : [...list, { value: now, title: now }];
});

function typed(text: string) {
  const now = props.plain ? text.trim() : text.trim().replace(/(^|\s)(-?\d*\.?\d+)(?=\s|$)/g, (all, space, n) => (Number(n) ? `${space}${n}${look.unit(props.property)}` : all));
  wrong.value = !!now && !(props.check ? props.check.fits.test(now) : CSS.supports(props.property, now));
  if (!wrong.value && (now !== (props.value ?? look.own(props.property)) || look.differ(props.property))) emit('change', now);
}
</script>

<style scoped>
.beaten { margin-top: 2px; font-size: 12px; text-align: left; }
</style>
