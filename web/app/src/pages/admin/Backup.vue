<template>
  <div class="page">
    <div class="page-header">
      <h1 class="ax-h1">Backup</h1>
    </div>
    <p class="ax-meta mb-6" style="max-width: 72ch">
      A backup holds everything: all data and all files, also captured passwords.
      <template v-if="status?.configured">One is made every night into <code>{{ status.folder }}</code>; the newest {{ status.keep }} are kept. Copy that folder to another machine.</template>
    </p>
    <v-alert v-if="status?.missing_files" type="error" variant="tonal" density="compact" class="mb-6">
      {{ status.missing_files }} stored {{ status.missing_files === 1 ? 'file is' : 'files are' }} missing in the storage folder. No old backup is removed until this is solved. <a href="https://siphon.securitybuffor.com/docs/setup/backups/" target="_blank" rel="noopener noreferrer">How to get files out of a backup</a>.
    </v-alert>
    <div class="ax-two-col">
      <v-card class="pa-5">
        <h2 class="ax-section-title mb-1">Create a backup</h2>
        <div class="ax-meta mb-4">Last backup: <strong>{{ status?.last_backup ? relative(status.last_backup) : 'never' }}</strong></div>
        <v-alert v-if="status && !status.configured" type="warning" variant="tonal" density="compact" class="mb-4">
          Backups are off: set <code>BACKUP_KEY</code> (at least 20 characters) in <code>app.env</code>.
        </v-alert>
        <v-alert v-else-if="stale" type="warning" variant="tonal" density="compact" class="mb-4">The last backup is more than two days old. See Tasks for the reason.</v-alert>
        <v-text-field
          v-model="key"
          name="backup-key"
          :type="showKey ? 'text' : 'password'"
          label="Backup key"
          autocomplete="off"
          :disabled="!status?.configured"
          :append-inner-icon="showKey ? 'mdi-eye-off-outline' : 'mdi-eye-outline'"
          hint="The value of BACKUP_KEY; it is checked, never stored."
          persistent-hint
          @click:append-inner="showKey = !showKey"
          @keydown.enter="key && !busy && download()"
        />
        <div class="d-flex mt-5">
          <v-spacer />
          <v-btn color="primary" prepend-icon="mdi-download" :loading="busy" :disabled="!key || !status?.configured" @click="download">Create and download</v-btn>
        </div>
        <v-divider class="my-5" />
        <h2 class="ax-section-title mb-2">Restoring</h2>
        <p class="ax-meta mb-2">On the new server, with <code>ENCRYPTION_KEYS</code> and <code>BACKUP_KEY</code> of this one in <code>app.env</code>. It replaces everything there. <a href="https://siphon.securitybuffor.com/docs/setup/backups/" target="_blank" rel="noopener noreferrer">All steps</a>.</p>
        <pre class="restore-cmd">siphon restore --input backup.siphonbak --yes</pre>
      </v-card>

      <section>
        <h2 class="ax-section-title mb-3">History</h2>
        <v-table v-if="logs.length" class="ax-table">
          <thead>
            <tr><th>When</th><th>What</th><th>By</th></tr>
          </thead>
          <tbody>
            <tr v-for="l in logs" :key="l.id">
              <td class="text-no-wrap" :title="dateTime(l.created)">{{ relative(l.created) }}</td>
              <td>{{ TYPES[l.type] ?? l.type.replace(/_/g, ' ') }}</td>
              <td class="muted">{{ l.user?.username || 'Server' }}</td>
            </tr>
          </tbody>
        </v-table>
        <div v-else class="ax-empty">
          <v-icon icon="mdi-database-off-outline" size="36" />
          <div>No backups yet.</div>
        </div>
      </section>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { api, apiBlob, download as save } from '@/api/client';
import { useToastStore } from '@/stores/toast';
import { dateTime, relative } from '@/util/format';

const toast = useToastStore();
type Status = { configured: boolean; last_backup: string | null; folder: string; keep: number; missing_files: number };
const status = ref<Status | null>(null);
const key = ref('');
const showKey = ref(false);
const busy = ref(false);
const TYPES: Record<string, string> = { backup: 'Backup', restore: 'Restore' };
const stale = computed(() => !!status.value?.last_backup && Date.now() - new Date(status.value.last_backup).getTime() > 2 * 86_400_000);

async function load() {
  status.value = await api<Status>('GET', '/api/v1/utils/backup').catch(() => null);
}
async function download() {
  busy.value = true;
  try {
    const { blob, filename } = await apiBlob('POST', '/api/v1/utils/backup', { key: key.value });
    save(blob, filename || 'siphon.siphonbak');
    key.value = '';
    toast.success('Backup downloaded');
    await Promise.all([load(), loadLogs()]);
  } catch (e) {
    toast.error(e);
  } finally {
    busy.value = false;
  }
}

const logs = ref<{ id: string; created: string; type: string; user: { username: string } | null }[]>([]);
async function loadLogs() {
  try {
    logs.value = (await api<{ results: typeof logs.value }>('GET', '/api/v1/utils/backuplogs')).results;
  } catch {
    logs.value = [];
  }
}
void load();
onMounted(loadLogs);
</script>

<style scoped>
.restore-cmd { font-family: var(--ax-mono); font-size: 13px; padding: 10px 12px; background: rgba(var(--v-theme-on-surface), 0.05); white-space: pre-wrap; margin: 0; }
</style>
