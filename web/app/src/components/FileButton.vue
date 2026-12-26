<template>
  <v-btn variant="outlined" prepend-icon="mdi-upload" v-bind="$attrs" @click="open">{{ buttonText }}</v-btn>
  <input ref="input" type="file" hidden :aria-label="label" :accept="accept" @change="chosen" />
</template>

<script setup lang="ts">
import { ref } from 'vue';

defineOptions({ inheritAttrs: false });
defineProps<{ label: string; buttonText: string; accept?: string }>();
const emit = defineEmits<{ file: [file: File] }>();
const input = ref<HTMLInputElement | null>(null);
const open = () => input.value?.click();
function chosen() {
  const file = input.value?.files?.[0];
  if (file) emit('file', file);
  // Choosing the same file again must count as a choice.
  if (input.value) input.value.value = '';
}
defineExpose({ open });
</script>
