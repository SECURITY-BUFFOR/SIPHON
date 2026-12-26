<template>
  <company-tabs :company-id="companyId" :active="String(route.name)" />
  <router-view v-slot="{ Component }">
    <component :is="Component" v-if="company" :key="company.id" :company="company" @changed="(c: Company) => (company = c)" />
  </router-view>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useRoute } from 'vue-router';
import { api } from '@/api/client';
import type { Company } from '@/api/types';
import { useLoadError } from '@/composables/notfound';
import { useBreadcrumbs } from '@/stores/appbar';
import { COMPANY_PAGES } from '@/util/companyPages';
import CompanyTabs from '@/components/CompanyTabs.vue';

const route = useRoute();
const loadError = useLoadError();
const companyId = computed(() => String(route.params.companyId));
const company = ref<Company | null>(null);
useBreadcrumbs(() => [
  { title: 'Companies', to: { name: 'companies' } },
  ...(company.value ? [{ title: company.value.name, to: { name: 'company-engagements', params: { companyId: companyId.value } } }, { title: COMPANY_PAGES.find((p) => p.name === route.name)?.title ?? '' }] : []),
]);

watch(
  companyId,
  async (id) => {
    if (!route.params.companyId) return; // on the way to another page
    company.value = null;
    try {
      company.value = await api<Company>('GET', `/api/v1/companies/${encodeURIComponent(id)}`);
    } catch (e) {
      loadError(e);
    }
  },
  { immediate: true },
);
</script>
