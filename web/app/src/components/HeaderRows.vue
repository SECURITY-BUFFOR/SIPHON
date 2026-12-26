<template>
  <fieldset class="headers">
    <legend>Headers</legend>
    <p class="ax-meta"><slot>Extra lines in every email from here, the same for everybody. The header of an engagement is on its own page.</slot></p>
    <div v-for="(row, n) in rows" :key="row.key" class="row">
      <v-text-field v-model="row.name" :label="`Name ${n + 1}`" :list="names" autocomplete="off" density="compact" hide-details />
      <v-text-field v-model="row.value" :label="`Value ${n + 1}`" autocomplete="off" density="compact" hide-details />
      <v-btn icon="mdi-close" variant="text" size="small" :aria-label="`Remove header ${n + 1}`" @click="rows.splice(n, 1)" />
    </div>
    <datalist :id="names"><option v-for="name in usual ?? OF_EMAILS" :key="name" :value="name" /></datalist>
    <p v-if="errors?.length" class="ax-problem" role="alert">{{ errors[0] }}</p>
    <v-btn variant="outlined" size="small" prepend-icon="mdi-plus" @click="add">Add header</v-btn>
  </fieldset>
</template>

<script lang="ts">
import type { MailHeader } from '@/api/types';

export type HeaderRow = MailHeader & { key: number };
let last = 0;
export const headerRow = (h?: MailHeader): HeaderRow => ({ name: h?.name ?? '', value: h?.value ?? '', key: ++last });
/** What to send: a row that nobody filled in is no header. */
export const filledIn = (rows: HeaderRow[]): MailHeader[] => rows.filter((r) => r.name.trim() || r.value.trim()).map(({ name, value }) => ({ name, value }));
</script>

<script setup lang="ts">
import { useId } from 'vue';

const OF_EMAILS = ['Reply-To', 'X-Mailer', 'Importance', 'X-Priority', 'Organization', 'List-Unsubscribe', 'Auto-Submitted', 'Sender'];
const rows = defineModel<HeaderRow[]>({ required: true });
defineProps<{ errors?: string[]; /** Names to choose from. */ usual?: string[] }>();
const names = useId();
const add = () => rows.value.push(headerRow());
</script>

<style scoped>
.headers { border: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; align-items: stretch; }
.headers legend { font-weight: 600; margin-bottom: 4px; }
.headers > .v-btn { align-self: flex-start; }
.row { display: grid; grid-template-columns: 2fr 3fr auto; gap: 8px; align-items: center; }
@media (max-width: 480px) {
  .row { grid-template-columns: 1fr auto; margin-bottom: 8px; }
  .row > :nth-child(2) { grid-row: 2; }
}
</style>
