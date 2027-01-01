import { defineStore } from 'pinia';
import { api, ApiError } from '@/api/client';
import type { ApiSettings, LoginResponse, User } from '@/api/types';

const operated = (user: User | null) => (user?.companies ?? []).filter((c) => c.roles.includes('operator'));

export const useAuthStore = defineStore('auth', {
  state: () => ({
    user: null as User | null,
    settings: null as ApiSettings | null,
    loaded: false,
    /** What single sign-on asks for before the sign-in is done. */
    asked: null as LoginResponse | null,
    /** The session has ended, and the page is still open. */
    ended: false,
    /** Nothing is known about the session: the server did not answer when the page was opened. */
    unreachable: false,
  }),
  getters: {
    loggedIn: (s) => !!s.user,
    can(s) {
      const scope = s.user?.scope ?? [];
      return {
        /** Administrator mode is on. */
        admin: scope.includes('admin'),
        /** May switch it on. */
        superuser: s.user?.is_superuser ?? false,
        libraryEditor: s.user?.is_library_editor ?? false,
        manager: s.user?.is_manager ?? false,
        createCompanies: scope.includes('manager'),
        changeLibrary: scope.includes('library_editor'),
        /** Reviewers and viewers do not see it: they can be people of a client. */
        library: scope.includes('library_editor') || operated(s.user).length > 0,
      };
    },
    /** The companies whose scenarios and campaigns this person changes. */
    operatorOf: (s) => operated(s.user),
    /** Whether this person looks after a company: its settings and members. */
    manages: (s) => (company: string) =>
      !!s.user?.scope.includes('admin') || !!s.user?.companies?.some((c) => c.id === company && c.roles.includes('manager')),
  },
  actions: {
    async fetchSettings() {
      this.settings = await api<ApiSettings>('GET', '/api/public/utils/settings');
    },
    /** After a change of one's own roles. */
    async refresh() {
      this.user = await api<User>('GET', '/api/v1/users/self');
    },
    async fetchUser() {
      try {
        await this.refresh();
      } catch (e) {
        // Any other error says nothing about who is there.
        if (!(e instanceof ApiError) || ![401, 403].includes(e.status)) throw e;
        this.user = null;
      }
    },
    /** Load the session user and the public settings once. */
    async init() {
      if (this.loaded) return;
      await this.fetchUser();
      await this.fetchSettings();
      this.loaded = true;
    },
    async login(username: string, password: string) {
      return api<LoginResponse>('POST', '/api/v1/auth/login', { username, password });
    },
    async loginCode(id: string, code: string) {
      return api<LoginResponse>('POST', '/api/v1/auth/login/code', { id, code });
    },
    async loginChangePassword(password: string) {
      return api<LoginResponse>('POST', '/api/v1/auth/login/change-password', { password });
    },
    async finishLogin() {
      this.ended = false;
      await this.fetchUser();
      await this.fetchSettings();
    },
    async logout() {
      // Whoever hears of an error is still signed in, and can try again.
      await api('POST', '/api/v1/auth/logout', {});
      this.user = null;
      await this.fetchSettings();
    },
    /** Switch administrator mode on. Returns false when the identity must be confirmed first. */
    async enableAdmin(): Promise<boolean> {
      try {
        this.user = await api<User>('POST', '/api/v1/users/self/admin/enable', {});
        return true;
      } catch (e) {
        if (e instanceof ApiError && e.code === 'reauth-required') return false;
        throw e;
      }
    },
    async disableAdmin() {
      this.user = await api<User>('POST', '/api/v1/users/self/admin/disable', {});
    },
  },
});
