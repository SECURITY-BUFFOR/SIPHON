<template>
  <nav aria-label="Files">
    <ul class="files">
      <li>
        <button type="button" class="file" :aria-label="page" :aria-current="shown === page || undefined" @click="emit('open', page)">
          <v-icon icon="mdi-language-html5" size="16" aria-hidden="true" />
          <span class="name">{{ page }}</span>
        </button>
        <ul v-if="places.length" class="files places">
          <li v-for="x in places" :key="x.at" class="row">
            <button type="button" class="file" :aria-label="`${KINDS[x.kind]} in ${page.toLowerCase()}, line ${x.line}`" @click="emit('go', x.at)">
              <v-icon :icon="x.kind === 'styles' ? 'mdi-language-css3' : 'mdi-language-javascript'" size="16" aria-hidden="true" />
              <span class="name">{{ KINDS[x.kind] }}</span>
            </button>
            <span class="ax-meta">line {{ x.line }}</span>
          </li>
        </ul>
      </li>
      <li v-for="g in folders(files)" :key="g.folder" :class="{ folder: g.folder }">
        <span v-if="g.folder" class="ax-label">{{ g.folder }}</span>
        <ul class="files">
          <li v-for="f in g.files" :key="f.path" class="row">
            <button type="button" class="file" :aria-label="f.path" :title="f.path" :aria-current="shown === f.path || undefined" @click="emit('open', f.path)">
              <v-icon :icon="iconOf(f)" size="16" aria-hidden="true" />
              <span class="name">{{ nameIn(f.path) }}</span>
            </button>
            <span class="ax-meta">{{ changed.includes(f.path) ? 'not saved' : bytes(f.size) }}</span>
          </li>
        </ul>
      </li>
    </ul>
  </nav>
</template>

<script setup lang="ts">
import type { StageFile } from '@/api/types';
import { folders, isDrawing, isPicture, isScript, isStyles, mayBeText, nameIn, type Written } from '@/util/files';
import { bytes } from '@/util/format';

defineProps<{
  files: StageFile[];
  /** What the text of the page itself is called here. */
  page: string;
  /** Styles and scripts that stand in it. */
  places: Written[];
  shown: string;
  /** Paths of files whose changes are not saved. */
  changed: string[];
}>();
const emit = defineEmits<{ open: [path: string]; go: [at: number] }>();
const KINDS = { styles: 'Styles', script: 'Script' };
function iconOf(f: StageFile): string {
  if (isStyles(f.path)) return 'mdi-language-css3';
  if (isScript(f.path)) return 'mdi-language-javascript';
  if (isPicture(f) || isDrawing(f.path)) return 'mdi-image-outline';
  if (f.content_type.startsWith('font/')) return 'mdi-format-font';
  return mayBeText(f) ? 'mdi-file-document-outline' : 'mdi-file-outline';
}
</script>

<style scoped>
.files { margin: 0; padding: 0; list-style: none; }
.places { margin-left: 16px; }
.folder { margin-top: 10px; }
.folder > .ax-label { display: block; margin-bottom: 2px; overflow-wrap: anywhere; }
.row { display: flex; align-items: center; gap: 6px; }
.row > .ax-meta { flex: none; font-size: 12px; }
.file { display: flex; flex: 1; align-items: center; gap: 8px; width: 100%; min-width: 0; min-height: 32px; padding: 4px 8px; border: 1px solid transparent; font-size: 13px; text-align: left; }
.file:hover { border-color: rgb(var(--v-theme-primary)); }
.file[aria-current] { background: rgb(var(--v-theme-primary)); color: rgb(var(--v-theme-on-primary)); }
.name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
