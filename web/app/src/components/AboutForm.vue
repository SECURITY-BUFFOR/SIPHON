<template>
  <form-dialog v-model="open" :title="scenario ? 'Scenario' : 'New scenario'" :button-text="scenario ? 'Save' : 'Create'" :busy="busy" @submit="save">
    <v-text-field v-model="form.name" label="Name" autofocus :error-messages="errors.name" />
    <v-textarea v-model="form.description" label="Description" rows="2" auto-grow hint="For whoever looks for a scenario." persistent-hint :error-messages="errors.description" />
    <tag-field v-model="form.tags" :url="tagsUrl" :errors="errors.tags" />
    <v-select v-model="form.language" label="Language" :items="languages(scenario?.language)" :error-messages="errors.language" />
  </form-dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { api } from '@/api/client';
import type { Scenario } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { languages } from '@/util/languages';
import FormDialog from '@/components/FormDialog.vue';
import TagField from '@/components/TagField.vue';

/** Without a scenario it makes an empty one at `url`. */
const props = defineProps<{ url: string; scenario?: Scenario | null }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ saved: [scenario: Scenario] }>();
const { busy, errors, submit } = useSubmit('name', 'description', 'language', 'tags');
const form = ref({ name: '', description: '', language: '', tags: [] as string[] });
/** Of the same company, or of the library. */
const tagsUrl = computed(() => {
  if (!props.scenario) return `${props.url}/tags`;
  return props.scenario.company ? `/api/v1/companies/${props.scenario.company.id}/scenarios/tags` : '/api/v1/library/tags';
});

watch(open, (now) => {
  if (!now) return;
  const { name = '', description = '', language = '', tags = [] } = props.scenario ?? {};
  [form.value, errors.value] = [{ name, description, language, tags }, {}];
});
async function save() {
  const saved = await submit(() => api<Scenario>(props.scenario ? 'PATCH' : 'POST', props.url, form.value));
  if (!saved) return;
  open.value = false;
  emit('saved', saved);
}
</script>
