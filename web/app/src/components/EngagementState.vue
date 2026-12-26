<template>
  <span class="ax-state" :class="{ 'ax-state--on': state === 'running', 'ax-state--stop': state === 'stopped' || waits }" :title="title" data-testid="engagement-state"><slot>{{ waits ? 'Stop not confirmed' : STATES[state] }}</slot></span>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import type { EngagementStateName, MissingPart } from '@/api/types';
import { MISSING, STATES } from '@/util/engagement';

const props = defineProps<{ state: EngagementStateName; missing?: MissingPart[]; unconfirmed?: unknown[] }>();
/** An agent may still serve it. */
const waits = computed(() => !!props.unconfirmed?.length);
const title = computed(() => (props.state === 'incomplete' && props.missing?.length ? `Missing: ${props.missing.map((m) => MISSING[m].title.toLowerCase()).join(', ')}` : undefined));
</script>
