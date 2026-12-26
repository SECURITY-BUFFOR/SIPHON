<template>
  <span class="ax-state" :class="{ 'ax-state--on': agent.online }" data-testid="agent-state">{{ stateOf(agent) }}</span>
</template>

<script setup lang="ts">
import type { Agent } from '@/api/types';
import { stateOf } from '@/util/agent';

defineProps<{ agent: Agent }>();
</script>
