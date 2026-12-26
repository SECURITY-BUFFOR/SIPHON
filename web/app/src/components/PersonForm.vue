<template>
  <form-dialog v-model="open" :title="person ? 'Change person' : 'Add person'" :button-text="person ? 'Save' : 'Add'" :busy="busy" @submit="save">
    <p v-if="person" class="ax-meta">This also changes the person on other lists of this company.</p>
    <v-text-field v-for="(f, i) in FIELDS" :key="f.value" v-model="form[f.value]" :label="f.title" :autofocus="i === 0" :error-messages="errors[f.value]" />
    <v-text-field v-for="name in Object.keys(extra)" :key="name" v-model="extra[name]" :label="name" :error-messages="errors.extra" />
  </form-dialog>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue';
import { api } from '@/api/client';
import type { Person } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import FormDialog from '@/components/FormDialog.vue';
import { PARTS } from '@/util/people';

type Field = 'email' | 'first_name' | 'last_name' | 'department' | 'position';
const FIELDS = PARTS.slice(0, 5) as { value: Field; title: string }[];
/** `url` is that of the list. */
const props = defineProps<{ url: string; person: Person | null }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [] }>();
const { busy, errors, submit } = useSubmit(...FIELDS.map((f) => f.value), 'extra');
const form = ref<Record<Field, string>>({ email: '', first_name: '', last_name: '', department: '', position: '' });
const extra = ref<Record<string, string>>({});

watch(open, (now) => {
  if (!now) return;
  for (const { value } of FIELDS) form.value[value] = props.person?.[value] ?? '';
  extra.value = { ...props.person?.extra };
  errors.value = {};
});
async function save() {
  const people = `${props.url}/people`;
  const saved = await submit(() =>
    props.person ? api<Person>('PUT', `${people}/${props.person.id}`, { ...form.value, extra: extra.value }) : api<Person>('POST', people, form.value),
  );
  if (!saved) return;
  open.value = false;
  emit('saved');
}
</script>
