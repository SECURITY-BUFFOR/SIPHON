<template>
  <auth-frame :title="error ? 'Sign-in failed' : 'Signing in…'">
    <template v-if="!error">
      <v-progress-circular indeterminate class="mb-3" />
    </template>
    <template v-else>
      <v-alert type="error" variant="tonal" class="mb-4 text-left">{{ error }}</v-alert>
      <v-btn :to="{ name: 'login' }" variant="outlined">Back to sign in</v-btn>
    </template>
  </auth-frame>
</template>

<script setup lang="ts">
import { onMounted, ref } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { api, ApiError, qs } from '@/api/client';
import type { LoginResponse } from '@/api/types';
import { useSignedIn } from '@/composables/signedIn';
import { useAuthStore } from '@/stores/auth';
import { takeWayBack } from '@/util/wayBack';
import AuthFrame from '@/components/shell/AuthFrame.vue';

const route = useRoute();
const router = useRouter();
const auth = useAuthStore();
const signedIn = useSignedIn();
const error = ref('');

onMounted(async () => {
  const q = Object.fromEntries(Object.entries(route.query).map(([k, v]) => [k, Array.isArray(v) ? String(v[0]) : String(v ?? '')]));
  try {
    const res = await api<LoginResponse>('GET', `/api/v1/auth/login/oidc/${encodeURIComponent(String(route.params.provider))}/complete${qs(q)}`);
    const way = takeWayBack();
    if (res.status !== 'success') {
      auth.asked = res;
      return void (await router.replace({ name: auth.user ? 'reauth' : 'login', query: { redirect: way.to, ...(way.admin ? { then: 'admin' } : {}) } }));
    }
    await signedIn(way);
  } catch (e) {
    error.value = e instanceof ApiError ? e.messages.join(' ') : 'Signing in failed';
  }
});
</script>
