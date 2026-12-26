<template>
  <section v-if="asked.length" class="mb-8" aria-labelledby="choices">
    <h2 id="choices" class="ax-h3 mb-3">What people chose</h2>
    <div class="ax-two-col">
      <v-card v-for="(q, i) in asked" :key="q.id" tag="section" class="pa-4" :aria-labelledby="`question-${i}`">
        <div class="d-flex justify-space-between ga-3 mb-3">
          <h3 :id="`question-${i}`" class="title">{{ q.label }}</h3>
          <picture-button :title="q.label" :campaign="campaign.name" :make="() => bars(q.label, q.below, q.rows)" />
        </div>
        <ul class="answers">
          <li v-for="row in q.rows" :key="row.text">
            <span class="wrap">{{ row.text }}</span><b class="n">{{ row.value }}</b><span class="n muted">{{ row.share }}</span>
            <div class="track" aria-hidden="true"><i v-if="row.part" :style="{ width: `${100 * row.part}%` }" /></div>
          </li>
        </ul>
        <v-btn v-if="q.offered > FEW && !all.has(q.id)" variant="outlined" size="small" class="mt-3" @click="all.add(q.id)">Show all {{ q.offered }}</v-btn>
        <p class="ax-meta mt-3 mb-0">{{ q.below }}</p>
      </v-card>
    </div>
  </section>
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue';
import { api } from '@/api/client';
import type { Campaign, Question } from '@/api/types';
import { useRepeat } from '@/composables/repeat';
import { useToastStore } from '@/stores/toast';
import { count, percent } from '@/util/format';
import { type Bar, bars } from '@/util/picture';
import PictureButton from '@/components/PictureButton.vue';

/** Longer lists begin with what most people chose, and the rest is there on demand. */
const FEW = 12;

const props = defineProps<{ campaign: Campaign }>();
const toast = useToastStore();
const questions = ref<Question[]>([]);
const all = reactive(new Set<string>());
async function read() {
  questions.value = await api<Question[]>('GET', `/api/v1/campaigns/${props.campaign.id}/choices`);
}
onMounted(() => read().catch(toast.error));
useRepeat(read, () => (props.campaign.state === 'ended' ? 60_000 : 15_000));

const asked = computed(() =>
  questions.value.filter((q) => q.answers).map((q) => {
    const bar = (text: string, n: number): Bar => ({ text, value: n.toLocaleString('en'), share: percent(n, q.answers), part: n / q.answers });
    const choices = q.choices.length > FEW ? [...q.choices].sort((a, b) => b.people - a.people) : q.choices;
    const id = `${q.stage.id} ${q.label}`;
    const rows = choices.slice(0, all.has(id) ? undefined : FEW).map((c) => bar(c.text, c.people));
    if (q.other) rows.push(bar('Something else', q.other));
    if (q.empty) rows.push(bar('Left empty', q.empty));
    return { id, rows, label: q.label, below: `${count(q.answers, 'answer')} · ${q.stage.name}`, offered: choices.length };
  }),
);
</script>

<style scoped>
.title { font-size: 14px; font-weight: 600; margin: 0; min-width: 0; overflow-wrap: anywhere; }
.wrap { overflow-wrap: anywhere; min-width: 0; }
.answers { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: fit-content(45%) max-content max-content minmax(0, 1fr); gap: 8px 14px; }
.answers > li { display: grid; grid-template-columns: subgrid; grid-column: 1 / -1; align-items: center; }
.n { text-align: right; font-variant-numeric: tabular-nums; }
.track { height: 14px; border-left: 1px solid rgba(var(--v-theme-on-surface), 0.6); }
.track > i { display: block; height: 100%; min-width: 2px; background: rgb(var(--v-theme-primary)); }
@media (max-width: 600px) {
  .answers { grid-template-columns: minmax(0, 1fr) max-content max-content; }
  .track { grid-column: 1 / -1; }
}
</style>
