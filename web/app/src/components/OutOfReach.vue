<template>
  <p>{{ agent }} is offline and may go on serving {{ url }} until the next contact. To stop everything it serves now, run on the machine:</p>
  <command-line command="sudo siphon-agent stop" />
</template>

<script setup lang="ts">
import CommandLine from '@/components/CommandLine.vue';

/** For a change that takes an address away from an agent that cannot be told now. */
defineProps<{ agent: string; url: string }>();
</script>
