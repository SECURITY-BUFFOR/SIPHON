<template>
  <p v-if="!list.some((b) => b.can_change)" class="ax-meta hint">Select a part of the {{ noun }} and choose <v-icon icon="mdi-bookmark-plus-outline" size="16" aria-hidden="true" /> “Keep as a block” to use it again elsewhere.</p>
  <ul v-if="list.length" class="all">
    <li v-for="b in list" :key="b.id" class="own">
      <button type="button" class="name" :aria-label="b.name" :aria-busy="coming.includes(b.id)" :title="b.library ? `${b.name}, from the library` : b.name" @click="emit('use', b)" @pointerdown="(e) => begin(e, b.name, pull(b))">
        <v-progress-circular v-if="coming.includes(b.id)" indeterminate size="16" width="2" />
        <v-icon v-else :icon="b.library ? 'mdi-bookshelf' : 'mdi-bookmark-outline'" size="18" aria-hidden="true" />
        <span>{{ b.name }}</span>
      </button>
      <action-menu v-if="b.can_change" :label="`Actions for ${b.name}`" :actions="[{ title: 'Rename', icon: 'mdi-pencil', run: () => ask(b, 'rename') }, { title: 'Remove', icon: 'mdi-delete-outline', run: () => ask(b, 'remove') }]" />
    </li>
  </ul>
  <form-dialog v-model="renaming" title="Rename the block" :busy="busy" @submit="rename">
    <v-text-field v-model="name" label="Name" autofocus :error-messages="errors.name" />
  </form-dialog>
  <form-dialog v-model="removing" :title="`Remove “${about?.name}”?`" button-text="Remove" color="error" :busy="busy" @submit="remove">
    <p>Pages and emails that have it keep it. {{ about?.library ? 'Nobody can use it any more, in any company.' : 'Nobody can use it any more.' }}</p>
  </form-dialog>
</template>

<script setup lang="ts">
// Blocks that somebody kept, of the company and of the library.
import { computed, ref, shallowRef } from 'vue';
import { api } from '@/api/client';
import type { OwnBlock } from '@/api/types';
import { usePull, type Pull } from '@/composables/pull';
import { useSubmit } from '@/composables/submit';
import ActionMenu from '@/components/ActionMenu.vue';
import FormDialog from '@/components/FormDialog.vue';

const props = defineProps<{
  list: OwnBlock[];
  /** Those that are on their way to the page. */
  coming: string[];
  scenarioUrl: string;
  noun: string;
  pull: (block: OwnBlock) => Pull;
}>();
const emit = defineEmits<{ use: [block: OwnBlock]; changed: [] }>();
const begin = usePull();
const { busy, errors, submit } = useSubmit('name');
const about = shallowRef<OwnBlock | null>(null);
const name = ref('');
const [renaming, removing] = [ref(false), ref(false)];
const url = computed(() => `${props.scenarioUrl}/blocks/${about.value?.id}`);
function ask(block: OwnBlock, what: 'rename' | 'remove') {
  [about.value, name.value, errors.value] = [block, block.name, {}];
  (what === 'rename' ? renaming : removing).value = true;
}
async function rename() {
  if (!(await submit(() => api('PATCH', url.value, { name: name.value })))) return;
  renaming.value = false;
  emit('changed');
}
async function remove() {
  if ((await submit(async () => (await api('DELETE', url.value)) ?? true)) === undefined) return;
  removing.value = false;
  emit('changed');
}
</script>

<style scoped>
.hint { margin: 0; }
.hint + .all { margin-top: 8px; }
.all { margin: 0; padding: 0; list-style: none; }
.own { display: flex; align-items: center; border: 1px solid var(--ax-line); }
.own + .own { margin-top: 6px; }
.own:hover { border-color: rgb(var(--v-theme-primary)); }
.name { display: flex; flex: 1; align-items: center; gap: 8px; min-width: 0; min-height: 36px; padding: 6px 8px; font-size: 13px; text-align: left; cursor: grab; user-select: none; }
.name span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
