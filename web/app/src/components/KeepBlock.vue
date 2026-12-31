<template>
  <form-dialog v-model="open" title="Keep as a block" button-text="Keep" :busy="busy" @submit="keep">
    <v-text-field v-model="name" label="Name" autofocus :error-messages="errors.name" />
    <p class="ax-meta">You find it under Blocks, “Your own”, in {{ where }}. It has its look and its pictures with it. What you change here later does not change the block.</p>
  </form-dialog>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue';
import { api } from '@/api/client';
import type { OwnBlock } from '@/api/types';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import FormDialog from '@/components/FormDialog.vue';

/** `take` gives the selected element, and the rules of which something stays behind; `null` when it cannot be kept. */
const props = defineProps<{ url: string; where: string; /** What it is for, where that is not clear from the address. */ kind?: string; take: () => Promise<{ html: string; lost: string[] } | null> }>();
const open = defineModel<boolean>({ required: true });
const emit = defineEmits<{ kept: [] }>();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('name');
const name = ref('');
watch(open, (now) => {
  if (now) [name.value, errors.value] = ['', {}];
});
const NAMED = 3;
async function keep() {
  let lost: string[] = [];
  const made = await submit(async () => {
    const taken = await props.take();
    if (!taken) throw new Error('This part cannot be kept: it has no clear beginning or end in the text. Select what is around it.');
    lost = taken.lost;
    return api<OwnBlock>('POST', `${props.url}/blocks`, { name: name.value, html: taken.html, ...(props.kind ? { for: props.kind } : {}) });
  });
  if (!made) return;
  open.value = false;
  const done = `“${made.name}” is one of your blocks now.`;
  const others = lost.length - NAMED;
  const rules = `${lost.slice(0, NAMED).join(', ')}${others > 0 ? ` and ${others} more` : ''}`;
  if (lost.length) toast.push(`${done} Not everything that ${lost.length === 1 ? 'this rule says' : 'these rules say'} could come along: ${rules}`, 'warning', 10_000);
  else toast.push(done);
  emit('kept');
}
</script>
