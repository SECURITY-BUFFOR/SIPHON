import { createRouter, createWebHistory, type RouteLocationNormalized, type RouteRecordRaw } from 'vue-router';
import { useAuthStore } from '@/stores/auth';
import { useToastStore } from '@/stores/toast';

const managersOnly = (to: RouteLocationNormalized) => useAuthStore().manages(String(to.params.companyId)) || { name: 'company-engagements', params: to.params };

const routes: RouteRecordRaw[] = [
  { path: '/login', name: 'login', component: () => import('@/pages/Login.vue'), meta: { public: true } },
  { path: '/login/forgot-password', name: 'forgot-password', component: () => import('@/pages/ForgotPassword.vue'), meta: { public: true } },
  { path: '/login/set-password', name: 'set-password', component: () => import('@/pages/SetPassword.vue'), meta: { public: true } },
  { path: '/login/oidc/:provider/callback', name: 'oidc-callback', component: () => import('@/pages/LoginOidcCallback.vue'), meta: { public: true } },
  { path: '/login/reauth', name: 'reauth', component: () => import('@/pages/Login.vue'), meta: { public: true, reauth: true } },
  { path: '/', redirect: '/companies' },
  { path: '/companies', name: 'companies', component: () => import('@/pages/companies/Companies.vue') },
  {
    path: '/companies/:companyId',
    component: () => import('@/pages/companies/CompanyLayout.vue'),
    children: [
      { path: '', redirect: { name: 'company-engagements' } },
      { path: 'engagements', name: 'company-engagements', component: () => import('@/pages/companies/CompanyEngagements.vue') },
      { path: 'results', name: 'company-results', component: () => import('@/pages/companies/CompanyResults.vue') },
      { path: 'scenarios', name: 'company-scenarios', component: () => import('@/pages/companies/CompanyScenarios.vue') },
      { path: 'lists', name: 'company-lists', component: () => import('@/pages/companies/CompanyLists.vue') },
      { path: 'senders', name: 'company-senders', component: () => import('@/pages/companies/CompanySenders.vue') },
      { path: 'services', name: 'company-services', component: () => import('@/pages/companies/CompanyServices.vue') },
      { path: 'members', name: 'company-members', component: () => import('@/pages/companies/CompanyMembers.vue'), beforeEnter: managersOnly },
      { path: 'settings', name: 'company-settings', component: () => import('@/pages/companies/CompanySettings.vue'), beforeEnter: managersOnly },
    ],
  },
  { path: '/engagements/:engagementId', name: 'engagement', component: () => import('@/pages/engagements/Engagement.vue') },
  { path: '/campaigns/:campaignId/:tab(people|review)?', name: 'campaign', component: () => import('@/pages/campaigns/Campaign.vue') },
  { path: '/campaigns/:campaignId/people/:personId', name: 'campaign-person', component: () => import('@/pages/campaigns/CampaignPerson.vue') },
  { path: '/campaigns/:campaignId/versions/:number', name: 'campaign-version', component: () => import('@/pages/campaigns/CampaignVersion.vue') },
  { path: '/lists/:listId', name: 'list', component: () => import('@/pages/people/PeopleList.vue') },
  { path: '/library', name: 'library', component: () => import('@/pages/library/Library.vue') },
  { path: '/scenarios/:scenarioId', name: 'scenario', component: () => import('@/pages/scenarios/Scenario.vue') },
  { path: '/scenarios/:scenarioId/email', name: 'email', component: () => import('@/pages/scenarios/PageEditor.vue') },
  { path: '/scenarios/:scenarioId/email/import', name: 'email-import', component: () => import('@/pages/scenarios/EmailReport.vue') },
  { path: '/scenarios/:scenarioId/email/attachments/:attachmentId', name: 'attachment', component: () => import('@/pages/scenarios/PageEditor.vue') },
  { path: '/scenarios/:scenarioId/pages/:stageId', name: 'page', component: () => import('@/pages/scenarios/PageEditor.vue') },
  { path: '/scenarios/:scenarioId/pages/:stageId/import', name: 'page-import', component: () => import('@/pages/scenarios/ImportReport.vue') },
  { path: '/users', name: 'users', component: () => import('@/pages/Users.vue') },
  { path: '/users/new', name: 'user-new', component: () => import('@/pages/UserEdit.vue') },
  { path: '/users/self', name: 'self', component: () => import('@/pages/Self.vue') },
  { path: '/users/self/security', name: 'security', component: () => import('@/pages/Security.vue') },
  { path: '/users/:userId', name: 'user', component: () => import('@/pages/UserEdit.vue') },
  { path: '/settings', name: 'settings', component: () => import('@/pages/Configuration.vue') },
  { path: '/admin/agents', name: 'agents', component: () => import('@/pages/admin/Agents.vue') },
  { path: '/admin/agents/:agentId', name: 'agent', component: () => import('@/pages/admin/Agent.vue') },
  { path: '/admin/auditlog', name: 'auditlog', component: () => import('@/pages/admin/AuditLog.vue') },
  { path: '/admin/countries', name: 'countries', component: () => import('@/pages/admin/CountryData.vue') },
  { path: '/admin/axiom', name: 'axiom', component: () => import('@/pages/admin/Axiom.vue') },
  { path: '/admin/backup', name: 'backup', component: () => import('@/pages/admin/Backup.vue') },
  { path: '/admin/tasks', name: 'tasks', component: () => import('@/pages/admin/Tasks.vue') },
  { path: '/about', name: 'about', component: () => import('@/pages/About.vue') },
  { path: '/:pathMatch(.*)*', name: 'notfound', component: () => import('@/pages/NotFound.vue'), meta: { public: true } },
];

export const router = createRouter({ history: createWebHistory('/'), routes });

/** The page whose files were missing last, so that it loads itself again only once. */
const RELOADED = 'siphon:reloaded';
let filesGone = false;
// The files of a page have other names after an update of SIPHON.
window.addEventListener('vite:preloadError', () => (filesGone = true));
router.onError((_, to) => {
  if (!filesGone) return;
  filesGone = false;
  if (sessionStorage.getItem(RELOADED) === to.path) {
    sessionStorage.removeItem(RELOADED);
    useToastStore().push('This page could not be loaded. Try again in a minute.', 'error', 6000);
    return;
  }
  sessionStorage.setItem(RELOADED, to.path);
  window.location.assign(to.fullPath);
});
router.afterEach((_to, _from, failure) => {
  if (!failure) sessionStorage.removeItem(RELOADED);
});

router.beforeEach(async (to) => {
  const auth = useAuthStore();
  try {
    await auth.init();
  } catch {
    auth.unreachable = true;
    return false;
  }
  if (to.meta.public || auth.loggedIn) return true;
  return { name: 'login', query: { redirect: to.fullPath } };
});
