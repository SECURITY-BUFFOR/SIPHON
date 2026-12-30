import { reactive, watch } from 'vue';

// Per-browser interface preferences (theme, navigation). Kept in localStorage, which can be
// unavailable (private windows, blocked storage): every access is guarded and the defaults always
// work.

export type ThemePref = 'system' | 'light' | 'dark';

type Settings = {
  theme: ThemePref;
  navExpanded: boolean;
  /** The version whose alert this person has closed. */
  hiddenUpdate: string;
};

const KEY = 'siphon.ui';
const DEFAULTS: Settings = { theme: 'system', navExpanded: false, hiddenUpdate: '' };

function load(): Settings {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) return { ...DEFAULTS, ...(JSON.parse(raw) as Partial<Settings>) };
  } catch {
    /* storage unavailable or corrupt: defaults */
  }
  return { ...DEFAULTS };
}

export const uiSettings = reactive<Settings>(load());

watch(
  uiSettings,
  (v) => {
    try {
      localStorage.setItem(KEY, JSON.stringify(v));
    } catch {
      /* storage unavailable */
    }
  },
  { deep: true },
);

export function prefersDark(): boolean {
  return !!window.matchMedia?.('(prefers-color-scheme: dark)').matches;
}

/** Vuetify theme name for the stored preference. */
export function initialTheme(): 'light' | 'dark' {
  if (uiSettings.theme === 'system') return prefersDark() ? 'dark' : 'light';
  return uiSettings.theme;
}
