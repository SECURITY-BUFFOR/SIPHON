// Browser tests. Run them with scripts/e2e.sh, which starts a server of its own.
import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './e2e',
  outputDir: './test-results',
  timeout: 45_000,
  expect: { timeout: 10_000 },
  // Every test makes the accounts, companies and agents it needs, so all can run side by side.
  fullyParallel: true,
  workers: 6,
  reporter: [['list']],
  use: {
    actionTimeout: 10_000,
    // While something still moves, Playwright scrolls the page and tries again. On a busy computer
    // that pulls a menu away from under the click.
    contextOptions: { reducedMotion: 'reduce' },
    baseURL: process.env.SIPHON_E2E_URL,
    screenshot: 'only-on-failure',
    trace: 'retain-on-failure',
    launchOptions: { executablePath: process.env.CHROMIUM_PATH },
  },
});
