<template>
  <div class="around">
    <div class="ways" :style="{ width: `${drawn.width}px`, height: `${drawn.height}px` }">
      <svg aria-hidden="true" :width="drawn.width" :height="drawn.height">
        <g v-for="l in lines" :key="l.key" :class="{ chosen: l.rule !== null && l.rule === chosen }">
          <path class="way" :d="l.path" />
          <path class="head" :d="l.head" />
        </g>
      </svg>
      <ol aria-label="Ways through the pages">
        <li v-for="b in drawn.boxes" :key="b.key">
          <div class="box" :class="[b.kind, { lost: b.lost }]" :style="{ top: `${b.top}px`, height: `${b.height}px`, width: `${BOX_WIDTH}px` }">
            <div v-if="b.lost" class="nobody">Nobody gets here</div>
            <div class="cut" :title="b.title">
              <router-link v-if="b.stage" :to="page(b.stage.id)" class="link">{{ b.title }}</router-link>
              <router-link v-else-if="b.kind === 'email' && scenario.email" :to="{ name: 'email', params: { scenarioId: scenario.id } }" class="link">{{ b.title }}</router-link>
              <b v-else>{{ b.title }}</b>
            </div>
            <div class="cut muted" :title="b.about">{{ b.about }}</div>
          </div>
          <span v-for="w in b.ways" :key="w.number" class="say" :style="{ top: `${w.top - 11}px`, left: `${WORDS_AT}px`, maxWidth: `${WORDS_WIDTH}px` }">
            <router-link
              :to="page(b.key, w.number)"
              class="cut"
              :title="`${w.text}: ${w.leads}`"
              :aria-label="`${w.text}: ${w.leads}`"
              @mouseenter="chosen = `${b.key} ${w.number}`"
              @mouseleave="chosen = null"
              @focus="chosen = `${b.key} ${w.number}`"
              @blur="chosen = null"
            >{{ w.text }}</router-link>
            <span v-if="w.again">: asks again</span>
            <span v-else-if="isGone(w)">: a deleted page</span>
          </span>
          <span v-if="b.otherwise !== null" class="say" :style="{ top: `${b.otherwise}px`, left: `${BOX_WIDTH / 2 + 8}px` }">otherwise</span>
        </li>
      </ol>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, ref } from 'vue';
import type { Scenario, StageInOrder } from '@/api/types';
import { BOX_WIDTH, WORDS_AT, WORDS_WIDTH, drawing, type Way } from '@/util/ways';

/** `about` says what else there is to know about a page. */
const props = defineProps<{ scenario: Scenario; about: (page: StageInOrder) => string }>();
/** The rule that somebody points at. */
const chosen = ref<string | null>(null);
const drawn = computed(() => drawing(props.scenario, props.about));
// The chosen one lies above the others.
const lines = computed(() => [...drawn.value.lines].sort((a, b) => Number(a.rule === chosen.value) - Number(b.rule === chosen.value)));
const page = (stageId: string, rule?: number) => ({ name: 'page', params: { scenarioId: props.scenario.id, stageId }, query: rule === undefined ? {} : { rule } });
const isGone = ({ rule: { then } }: Way) => then.do === 'go_to' && !props.scenario.stages.some((s) => s.id === then.stage);
</script>

<style scoped>
.around { overflow-x: auto; padding: 2px 2px 12px; }
.ways { position: relative; }
svg, ol { position: absolute; top: 0; left: 0; }
ol { width: 100%; height: 100%; margin: 0; padding: 0; list-style: none; }
.way { fill: none; stroke: currentColor; }
.head { fill: currentColor; }
.chosen { color: rgb(var(--v-theme-primary)); }
.chosen .way { stroke-width: 3; }
.box { position: absolute; left: 0; box-sizing: border-box; padding: 9px 14px; border: 1px solid; background: rgb(var(--v-theme-background)); line-height: 22px; }
.box.end { border: 3px double; padding: 7px 12px; }
.box.lost { border: 1px dashed rgb(var(--v-theme-error)); }
.nobody { color: rgb(var(--v-theme-error)); font: 16px/22px var(--ax-machine); }
.cut { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.box .muted, .say { font-size: 13px; }
.say { position: absolute; display: flex; line-height: 22px; padding: 0 6px; white-space: nowrap; background: rgb(var(--v-theme-background)); }
.say a { color: inherit; text-underline-offset: 3px; }
</style>
