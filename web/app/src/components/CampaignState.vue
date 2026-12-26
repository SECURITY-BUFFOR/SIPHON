<template>
  <span class="ax-state" :class="{ 'ax-state--on': campaign.state === 'running', 'ax-state--stop': campaign.state === 'paused' && campaign.paused?.why !== 'operator' }" data-testid="campaign-state">{{ STATES[campaign.state] }}</span>
</template>

<script setup lang="ts">
import type { Campaign } from '@/api/types';
import { STATES } from '@/util/campaign';

defineProps<{ campaign: Campaign }>();
</script>
