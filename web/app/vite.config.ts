import { fileURLToPath, URL } from 'node:url';
import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';
import vuetify from 'vite-plugin-vuetify';

// The backend serves `web/dist/index.html` as the SPA entry and `web/dist/static/` under `/static/`.
// Vite therefore emits into `dist/static` with base `/static/`; `scripts/finalize-dist.mjs` lifts index.html.
export default defineConfig({
  base: '/static/',
  plugins: [vue(), vuetify({ autoImport: true, styles: { configFile: 'src/vuetify-settings.scss' } })],
  resolve: {
    alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
  },
  build: {
    outDir: '../dist/static',
    emptyOutDir: true,
    sourcemap: false,
    assetsDir: 'assets',
  },
  server: {
    port: 3000,
    proxy: {
      // The certificate of scripts/dev.sh is SIPHON's own.
      '/api': { target: 'https://localhost:8100', changeOrigin: false, secure: false },
      '/frame': { target: 'https://localhost:8100', changeOrigin: false, secure: false },
    },
  },
});
