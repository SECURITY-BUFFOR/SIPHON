<template>
  <v-app>
    <template v-if="showShell">
      <v-app-bar :height="48" theme="dark" flat border="b" color="surface" class="topbar">
        <v-btn
          icon
          variant="text"
          size="small"
          class="ml-1"
          :aria-label="navOpen ? 'Collapse navigation' : 'Expand navigation'"
          @click="toggleNav"
        >
          <siphon-mark :size="26" />
        </v-btn>
        <router-link :to="{ name: 'companies' }" class="wordmark">SIPHON</router-link>

        <nav aria-label="Breadcrumb" class="crumbs">
          <template v-for="(c, i) in crumbs" :key="i">
            <span class="crumb-sep" :class="{ 'crumb--far': i < crumbs.length - 1 }" aria-hidden="true">/</span>
            <router-link v-if="c.to && i < crumbs.length - 1" :to="c.to" class="crumb" :class="{ 'crumb--far': i < crumbs.length - 2 }">{{ c.title }}</router-link>
            <span v-else class="crumb crumb--current" :aria-current="i === crumbs.length - 1 ? 'page' : undefined">{{ c.title }}</span>
          </template>
        </nav>

        <v-spacer />
        <admin-mode-button class="mr-2" />
        <notification-bell />
        <user-menu class="mr-2" />
      </v-app-bar>
      <update-bar />

      <v-navigation-drawer
        v-model="drawer"
        :rail="!mobile && !uiSettings.navExpanded"
        :permanent="!mobile"
        :temporary="mobile"
        :mobile="mobile"
        :width="232"
        :rail-width="56"
        theme="dark"
        color="surface"
        border="e"
        class="nav"
      >
        <v-list nav class="pt-2">
          <nav-item v-for="item in mainItems" :key="item.title" v-bind="item" />
        </v-list>
        <template v-if="adminItems.length">
          <div class="nav-group">{{ railMode ? '' : 'Administration' }}</div>
          <v-list nav class="py-0">
            <nav-item v-for="item in adminItems" :key="item.title" v-bind="item" />
          </v-list>
        </template>
        <template #append>
          <v-list nav>
            <nav-item title="About" icon="mdi-information-outline" :to="{ name: 'about' }" :active="route.name === 'about'" />
          </v-list>
        </template>
      </v-navigation-drawer>

      <v-main class="main">
        <!-- Each page of a scenario, and each attachment, gets an editor of its own. -->
        <router-view :key="String(route.params.stageId ?? route.params.attachmentId ?? '')" />
      </v-main>
      <signed-out />
    </template>
    <v-main v-else>
      <auth-frame v-if="auth.unreachable" title="The server does not answer" :on="false">
        <p class="mb-6">Nothing is lost. Try again in a moment.</p>
        <v-btn color="primary" @click="reload">Try again</v-btn>
      </auth-frame>
      <router-view v-else />
    </v-main>
    <toast-queue />
  </v-app>
</template>

<script setup lang="ts">
import { computed, defineComponent, h, onBeforeUnmount, ref, watch } from 'vue';
import { VListItem, VTooltip } from 'vuetify/components';
import { useRoute, type RouteLocationRaw } from 'vue-router';
import { useDisplay, useTheme } from 'vuetify';
import { useAuthStore } from '@/stores/auth';
import { appBar, type Crumb } from '@/stores/appbar';
import { initialTheme, uiSettings } from '@/stores/settings';
import ToastQueue from '@/components/ToastQueue.vue';
import NotificationBell from '@/components/NotificationBell.vue';
import AuthFrame from '@/components/shell/AuthFrame.vue';
import AdminModeButton from '@/components/shell/AdminModeButton.vue';
import SignedOut from '@/components/shell/SignedOut.vue';
import UpdateBar from '@/components/shell/UpdateBar.vue';
import UserMenu from '@/components/shell/UserMenu.vue';
import SiphonMark from '@/components/shell/SiphonMark.vue';

const auth = useAuthStore();
const route = useRoute();
const theme = useTheme();
const { smAndDown: mobile } = useDisplay();

/** Only with a page: before there is one, nobody knows where to come back to. */
const showShell = computed(() => auth.loggedIn && route.matched.length > 0 && !route.meta.public && !route.meta.bare);
const drawer = ref(!mobile.value);
const railMode = computed(() => !mobile.value && !uiSettings.navExpanded);
const navOpen = computed(() => (mobile.value ? drawer.value : uiSettings.navExpanded));
watch(mobile, (m) => (drawer.value = !m));
watch(() => route.fullPath, () => {
  if (mobile.value) drawer.value = false;
});
function toggleNav() {
  if (mobile.value) drawer.value = !drawer.value;
  else uiSettings.navExpanded = !uiSettings.navExpanded;
}

// Theme follows the stored preference, and the OS setting while on "system".
const media = window.matchMedia?.('(prefers-color-scheme: dark)');
const applyTheme = () => (theme.global.name.value = initialTheme());
watch(() => uiSettings.theme, applyTheme);
media?.addEventListener?.('change', applyTheme);
onBeforeUnmount(() => media?.removeEventListener?.('change', applyTheme));

const reload = () => window.location.reload();

type Item = { title: string; icon: string; to: RouteLocationRaw; active: boolean };
const at = (pages: RegExp) => pages.test(route.path);
/** An entry of the library has the same address as other scenarios; its path at the top begins here. */
const inLibrary = computed(() => {
  const to = crumbs.value[0]?.to;
  return route.name === 'library' || (typeof to === 'object' && 'name' in to && to.name === 'library');
});
const mainItems = computed<Item[]>(() => [
  { title: 'Companies', icon: 'mdi-domain', to: { name: 'companies' }, active: crumbs.value.length > 0 && !inLibrary.value && at(/^\/(companies|engagements|campaigns|lists|scenarios)/) },
  ...(auth.can.library ? [{ title: 'Library', icon: 'mdi-bookshelf', to: { name: 'library' }, active: inLibrary.value }] : []),
]);
const adminItems = computed<Item[]>(() =>
  auth.can.admin
    ? [
        { title: 'Users', icon: 'mdi-account-outline', to: { name: 'users' }, active: at(/^\/users(?!\/self)/) },
        { title: 'Agents', icon: 'mdi-server-network', to: { name: 'agents' }, active: at(/^\/admin\/agents/) },
        { title: 'Settings', icon: 'mdi-cog-outline', to: { name: 'settings' }, active: route.name === 'settings' },
        { title: 'Audit log', icon: 'mdi-clipboard-text-clock-outline', to: { name: 'auditlog' }, active: route.name === 'auditlog' },
        { title: 'Tasks', icon: 'mdi-timer-cog-outline', to: { name: 'tasks' }, active: route.name === 'tasks' },
        { title: 'Country data', icon: 'mdi-earth', to: { name: 'countries' }, active: route.name === 'countries' },
        { title: 'AXIOM', icon: 'mdi-file-document-check-outline', to: { name: 'axiom' }, active: route.name === 'axiom' },
        { title: 'Backup', icon: 'mdi-database-export-outline', to: { name: 'backup' }, active: route.name === 'backup' },
      ]
    : [],
);

/** Nav entry: tooltip in rail mode, active for the whole section (e.g. a company page under Companies). */
const NavItem = defineComponent({
  props: { title: { type: String, required: true }, icon: { type: String, required: true }, to: { type: [String, Object], required: true }, active: Boolean },
  setup(props) {
    return () =>
      h(VTooltip, { text: props.title, location: 'end', disabled: !railMode.value }, {
        activator: ({ props: p }: { props: Record<string, unknown> }) =>
          h(VListItem, { ...p, to: props.to, prependIcon: props.icon, title: props.title, active: props.active, class: 'nav-item' }),
      });
  },
});

const ROUTE_TITLES: Record<string, Crumb[]> = {
  companies: [{ title: 'Companies' }],
  library: [{ title: 'Library' }],
  users: [{ title: 'Users' }],
  'user-new': [{ title: 'Users', to: { name: 'users' } }, { title: 'New user' }],
  user: [{ title: 'Users', to: { name: 'users' } }, { title: 'User' }],
  self: [{ title: 'Profile' }],
  security: [{ title: 'Profile', to: { name: 'self' } }, { title: 'Security and sign-in' }],
  agents: [{ title: 'Agents' }],
  settings: [{ title: 'Settings' }],
  auditlog: [{ title: 'Audit log' }],
  tasks: [{ title: 'Tasks' }],
  countries: [{ title: 'Country data' }],
  axiom: [{ title: 'AXIOM' }],
  backup: [{ title: 'Backup' }],
  about: [{ title: 'About' }],
};
const crumbs = computed<Crumb[]>(() => appBar.crumbs ?? ROUTE_TITLES[String(route.name)] ?? []);
</script>

<style scoped>
.topbar :deep(.v-toolbar__content) { padding: 0 4px; }
.wordmark, .crumbs { font: 16px/24px var(--ax-machine); }
.wordmark { color: rgb(var(--v-theme-on-surface)); text-decoration: none; margin: 0 8px 0 4px; white-space: nowrap; flex-shrink: 0; }
.crumbs { margin-right: 12px; display: flex; align-items: center; gap: 8px; min-width: 0; overflow: hidden; white-space: nowrap; color: #c0c0c0; }
.crumb { text-decoration: none; overflow: hidden; text-overflow: ellipsis; }
a.crumb:hover { color: rgb(var(--v-theme-on-surface)); text-decoration: underline; text-underline-offset: 4px; }
.crumb--current { color: rgb(var(--v-theme-on-surface)); flex-shrink: 0; }
.crumb-sep { color: #808080; flex-shrink: 0; }
.nav-group { font: 16px/24px var(--ax-machine); color: #c0c0c0; padding: 16px 20px 4px; min-height: 44px; white-space: nowrap; }
.nav :deep(.nav-item) { min-height: 40px; margin-bottom: 2px; }
.nav :deep(.nav-item .v-list-item-title) { font: 16px/24px var(--ax-machine); }
.main { min-height: 100vh; }
@media (max-width: 600px) {
  .wordmark, .crumb--far, .crumb-sep:first-child { display: none; }
  .crumb--current { flex-shrink: 1; }
}
</style>
