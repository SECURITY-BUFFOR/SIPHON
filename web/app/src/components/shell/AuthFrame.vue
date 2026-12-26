<template>
  <v-theme-provider theme="dark" with-background class="auth">
    <div class="auth-inner">
      <div class="auth-form">
        <h1 class="ax-h1">{{ title }}</h1>
        <p v-if="on" class="auth-app">SIPHON campaign server</p>
        <slot />
      </div>
      <siphon-computer :on="on" class="auth-computer" />
    </div>
  </v-theme-provider>
</template>

<script setup lang="ts">
// Pages outside the workspace (sign-in, password reset, not found): the form beside the computer.
import SiphonComputer from './SiphonComputer.vue';

withDefaults(defineProps<{ title: string; on?: boolean }>(), { on: true });
</script>

<style scoped>
.auth { min-height: 100vh; min-height: 100svh; display: flex; }
.auth-inner { margin: auto; padding: 32px 24px; display: flex; flex-wrap: wrap; align-items: center; justify-content: center; gap: 48px 80px; }
.auth-form { width: min(360px, 100vw - 48px); }
.auth-form h1 { margin-bottom: 20px; }
.auth-app { margin: -16px 0 24px; color: #c0c0c0; }
.auth-computer { --c: 5px; }
@media (max-width: 960px) { .auth-computer { --c: min(calc((100vw - 48px) / 92), 4px); } }
</style>
