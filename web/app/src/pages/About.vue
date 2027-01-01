<template>
  <div class="page page-narrow">
    <div class="d-flex align-center mb-4" style="gap: 16px">
      <siphon-mark :size="40" />
      <h1 class="ax-h1">About SIPHON</h1>
    </div>
    <p class="mb-6" style="max-width: 72ch">SIPHON runs authorized phishing campaigns, from the first email to the report.</p>
    <v-card>
      <v-list lines="two" class="py-0">
        <template v-for="(link, i) in LINKS" :key="link.href">
          <v-divider v-if="i" />
          <v-list-item :href="link.href" target="_blank" rel="noopener noreferrer" :title="link.title" :subtitle="link.text" :prepend-icon="link.icon" append-icon="mdi-open-in-new" />
        </template>
      </v-list>
    </v-card>
  </div>
</template>

<script setup lang="ts">
import SiphonMark from '@/components/shell/SiphonMark.vue';

const LINKS = [
  { title: 'Documentation', text: 'How to install and use SIPHON', icon: 'mdi-book-open-page-variant-outline', href: 'https://siphon.securitybuffor.com/docs/' },
  { title: 'SECURITY-BUFFOR', text: 'The company behind SIPHON: securitybuffor.com', icon: 'mdi-web', href: 'https://securitybuffor.com/' },
  { title: 'About the creator', text: 'Who made SIPHON', icon: 'mdi-account-outline', href: 'https://securitybuffor.com/about/' },
];
</script>
