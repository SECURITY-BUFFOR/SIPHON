<template>
  <v-dialog v-model="open" :max-width="wide ? 860 : 520">
    <v-form @submit.prevent="send">
      <v-card>
        <v-card-title>{{ title }}</v-card-title>
        <v-card-text class="fields"><slot /></v-card-text>
        <v-card-actions>
          <v-spacer />
          <v-btn variant="text" @click="open = false">Cancel</v-btn>
          <v-btn type="submit" variant="flat" :color="color" :loading="busy" :disabled="disabled">{{ buttonText }}</v-btn>
        </v-card-actions>
      </v-card>
    </v-form>
  </v-dialog>
</template>

<script setup lang="ts">
const props = withDefaults(defineProps<{ title: string; buttonText?: string; color?: string; busy?: boolean; disabled?: boolean; wide?: boolean }>(), { buttonText: 'Save', color: 'primary' });
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ submit: [] }>();
/** Enter in a field works, too, also while the button waits for an answer. */
const send = () => props.busy || props.disabled || emit('submit');
</script>

<style scoped>
.fields { display: flex; flex-direction: column; gap: 12px; }
.fields :deep(p) { margin: 0; }
</style>
