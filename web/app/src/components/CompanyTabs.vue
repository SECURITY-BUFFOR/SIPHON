<template>
  <v-theme-provider theme="dark" with-background class="frame-header">
    <nav class="frame-tabs" aria-label="Company">
      <router-link v-for="t in tabs" :key="t.name" :to="{ name: t.name, params: { companyId } }" class="frame-tab" :class="{ 'frame-tab--active': t.name === active }" :aria-current="t.name === active ? 'page' : undefined">{{ t.title }}</router-link>
    </nav>
  </v-theme-provider>
</template>

<script setup lang="ts">
import { computed } from 'vue';
import { useAuthStore } from '@/stores/auth';
import { COMPANY_PAGES } from '@/util/companyPages';

const props = defineProps<{ companyId: string; active: string }>();
const auth = useAuthStore();
const tabs = computed(() => COMPANY_PAGES.filter((p) => !p.manager || auth.manages(props.companyId)));
</script>
