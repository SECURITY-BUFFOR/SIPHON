<template>
  <section v-if="refused" class="ax-notice" aria-labelledby="refused">
    <h2 id="refused">This review is not open for you</h2>
    <ul><li>{{ refused.text }}<v-btn v-if="refused.factor" variant="outlined" size="small" :to="{ name: 'security' }">Add one</v-btn></li></ul>
  </section>

  <template v-else-if="r">
    <section v-if="last" class="ax-notice" aria-labelledby="step">
      <h2 id="step">{{ closed ? 'This review is closed' : 'This review is open again' }}</h2>
      <ul>
        <li v-if="closed" class="d-flex">
          <span class="wrap grow">Closed by {{ last.by }} on {{ moment(last.at) }}. The verdicts stay as they are. Passwords can still be shown.</span>
          <v-btn variant="outlined" size="small" @click="openAgain">Open again</v-btn>
        </li>
        <li v-else-if="last.step === 'late'" class="wrap">On {{ moment(last.at) }} a password arrived after the review was closed. What came since then is marked as new.</li>
        <li v-else class="wrap">Opened by {{ last.by }} on {{ moment(last.at) }}: {{ last.reason }}</li>
      </ul>
    </section>

    <p v-if="!r.total" class="ax-empty">Nobody gave a password yet.</p>
    <template v-else>
      <div class="d-flex align-center flex-wrap top">
        <h2 class="ax-h2">{{ r.to_decide ? `${r.to_decide.toLocaleString('en')} of ${r.total.toLocaleString('en')} to decide` : 'Everything is decided' }}</h2>
        <span v-if="masked !== 'all'" class="muted">{{ factor }}</span>
        <v-spacer />
        <v-btn v-if="!closed" variant="outlined" @click="closing = true">Close review</v-btn>
      </div>
      <div class="d-flex align-center flex-wrap top">
        <v-btn-toggle v-if="!closed" v-model="which" mandatory density="compact" variant="outlined" divided role="group" aria-label="Which ones">
          <v-btn value="open" :aria-pressed="which === 'open'">To decide</v-btn>
          <v-btn value="all" :aria-pressed="which === 'all'">All</v-btn>
        </v-btn-toggle>
        <v-select v-if="services.length > 1" v-model="service" :items="services" label="Service" density="compact" hide-details class="field" />
        <v-text-field v-model="search" prepend-inner-icon="mdi-magnify" placeholder="Search" aria-label="Search" clearable density="compact" hide-details class="field" />
      </div>

      <div v-if="found.length" class="entries">
        <div v-for="e in found.slice(0, limit)" :key="keyOf(e)" role="group" :aria-label="nameOf(e.person)" class="entry">
          <div class="wrap">
            <b>{{ nameOf(e.person) }}</b>
            <div class="muted">{{ [e.person.department, services.length > 1 ? nameOfService(e) : ''].filter(Boolean).join(' · ') || e.person.email }}</div>
            <div v-if="e.attempts.length > 1" class="muted">{{ e.attempts.length }} attempts, {{ e.different === 1 ? (e.attempts.some((a) => a.masked) ? 'they look the same' : 'all the same') : `${e.different} different ones` }}</div>
          </div>
          <div class="attempts">
            <div v-for="a in all.has(keyOf(e)) ? e.attempts : e.attempts.slice(0, FEW)" :key="keyOfAttempt(a)" class="attempt">
              <div class="wrap">
                <span :class="{ muted: !a.username }">{{ a.username || 'No username' }}</span> <span v-if="a.new" class="new">New</span>
                <div class="muted">{{ hintsOf(a, e.service?.name ?? undefined) }}</div>
                <div class="ax-meta">{{ moment(a.at) }}</div>
              </div>
              <div class="secret">
                <span v-if="a.masked" class="password">{{ a.masked }}</span>
                <template v-else-if="shown?.key === keyOfAttempt(a)">
                  <span class="password">{{ shown.password }}</span>
                  <span class="muted left">hidden in {{ left }} s</span>
                  <v-btn variant="outlined" size="small" @click="hide">Hide</v-btn>
                </template>
                <template v-else>
                  <span class="password" aria-hidden="true">••••••••</span>
                  <v-btn variant="outlined" size="small" :loading="asked === keyOfAttempt(a)" @click="show(a)">Show</v-btn>
                </template>
              </div>
            </div>
            <v-btn v-if="e.attempts.length > FEW && !all.has(keyOf(e))" variant="text" size="small" class="more" @click="all.add(keyOf(e))">{{ e.attempts.length - FEW }} more</v-btn>
          </div>
          <div class="verdict">
            <v-btn-toggle :model-value="e.verdict?.verdict" density="compact" variant="outlined" divided role="group" :aria-label="`Verdict for ${nameOf(e.person)}`" :disabled="closed" @update:model-value="choose(e, $event ?? null)">
              <v-btn v-for="v in VERDICTS" :key="v.value" :value="v.value" :aria-pressed="e.verdict?.verdict === v.value" :disabled="closed">{{ v.title }}</v-btn>
            </v-btn-toggle>
            <div v-if="e.verdict" class="muted wrap">{{ e.verdict.by }}, {{ moment(e.verdict.at) }}</div>
            <div v-if="e.verdict?.note" class="wrap">{{ e.verdict.note }}</div>
            <button v-if="e.verdict && !closed" type="button" class="link" @click="write(e)">{{ e.verdict.note ? 'Change the note' : 'Add a note' }}</button>
          </div>
        </div>
      </div>
      <p v-else class="ax-empty">
        {{ search ? 'Nobody found.' : 'Nothing to decide here.' }}
        <v-btn v-if="!search && which === 'open'" variant="outlined" size="small" @click="which = 'all'">Show all</v-btn>
      </p>
      <div v-if="found.length > limit" class="text-center mt-4"><v-btn variant="outlined" @click="limit += PAGE">Load more</v-btn></div>
      <p v-if="masked" class="muted mt-4">{{ masked === 'all' ? 'Whole passwords were not collected.' : 'Some passwords were not collected.' }} Of them there are only the first and last character and the length.</p>
      <p v-if="masked !== 'all'" class="muted mt-4">Every time somebody shows a password, the audit log keeps who, whose and when.</p>
    </template>
  </template>
  <v-progress-linear v-else indeterminate />

  <form-dialog v-model="closing" title="Close review?" button-text="Close review" :busy="busy" @submit="close">
    <p v-if="r?.to_decide">{{ r.to_decide === 1 ? '1 is' : `${r.to_decide.toLocaleString('en')} are` }} not decided. The results say so.</p>
    <p>The verdicts stay as they are now. Nothing is deleted, and it can be opened again.</p>
    <p v-if="campaign.state !== 'ended'">The campaign is not over: the next password opens the review again.</p>
  </form-dialog>
  <form-dialog v-model="opening" title="Open the review again?" button-text="Open again" :busy="busy" @submit="reopen">
    <p>The reason stays with the review and in the audit log.</p>
    <v-text-field v-model="reason" label="Reason" :error-messages="errors.reason" autofocus />
  </form-dialog>
  <form-dialog v-model="taking" title="Take the verdict back?" button-text="Take back" color="error" :busy="busy" @submit="takeBack">
    <p class="wrap">{{ about ? nameOf(about.person) : '' }} is to decide again. The note is deleted with it.</p>
  </form-dialog>
  <form-dialog v-model="writing" :title="`Note about ${about ? nameOf(about.person) : ''}`" :busy="busy" @submit="save">
    <v-text-field v-model="note" label="Note" :error-messages="errors.note" autofocus hint="Such as how you found out. Never the password itself." persistent-hint />
  </form-dialog>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue';
import { api, ApiError } from '@/api/client';
import type { Attempt, Campaign, Review, ReviewEntry, Verdict } from '@/api/types';
import { useReauth } from '@/composables/reauth';
import { useRepeat } from '@/composables/repeat';
import { useSubmit } from '@/composables/submit';
import { useToastStore } from '@/stores/toast';
import { moment, relative } from '@/util/format';
import { hintsOf, keyOf, matches, nameOf, VERDICTS, withEntry } from '@/util/review';
import FormDialog from '@/components/FormDialog.vue';

/** So many entries, and so many attempts of one person, are on the page at first. */
const PAGE = 50;
const FEW = 3;

const props = defineProps<{ campaign: Campaign }>();
const guarded = useReauth();
const toast = useToastStore();
const { busy, errors, submit } = useSubmit('reason', 'note');
const url = computed(() => `/api/v1/campaigns/${props.campaign.id}/review`);
const r = ref<Review | null>(null);
const refused = ref<{ text: string; factor: boolean } | null>(null);
const last = computed(() => r.value?.steps.at(-1));
const closed = computed(() => r.value?.state === 'closed');

// ---- reading ----

let turn = 0;
/** An answer from before a change must not bring the old state back. */
async function read() {
  const mine = ++turn;
  const now = await api<Review>('GET', url.value);
  if (mine === turn) r.value = now;
}
function put(now: Review) {
  turn++;
  r.value = now;
}
async function load() {
  try {
    await read();
  } catch (e) {
    if (e instanceof ApiError && e.status === 403) refused.value = { text: e.code === 'mfa-required' ? 'Reviewers need a second factor.' : e.messages.join(' '), factor: e.code === 'mfa-required' };
    else toast.error(e);
  }
}
onMounted(load);
/** With so many entries an answer is several megabytes. */
const MANY = 1000;
useRepeat(read, () => (refused.value ? Infinity : props.campaign.state === 'ended' || (r.value?.entries.length ?? 0) > MANY ? 30_000 : 5000));

/** Whether these are passwords that nobody collected. */
const masked = computed(() => {
  const all = (r.value?.entries ?? []).flatMap((e) => e.attempts);
  const some = all.filter((a) => a.masked).length;
  return some ? (some === all.length ? 'all' : 'some') : null;
});
const factor = computed(() => {
  void left.value; // the text gets older
  const known = r.value?.second_factor;
  return known ? `You signed in with your second factor ${relative(known.at)}.` : 'To show a password you sign in again with your second factor.';
});

// ---- which ones ----

const which = ref<'open' | 'all'>('open');
const service = ref('all');
const search = ref<string | null>('');
const limit = ref(PAGE);
/** What was decided here stays in sight, so that it can be corrected. */
const touched = reactive(new Set<string>());
const all = reactive(new Set<string>());
watch([which, service, search], () => {
  limit.value = PAGE;
  touched.clear();
});
const nameOfService = (e: ReviewEntry) => e.service?.name ?? 'No service';
const services = computed(() => {
  const names = new Map((r.value?.entries ?? []).map((e) => [e.service?.id ?? 'none', nameOfService(e)]));
  const items = [...names].map(([value, title]) => ({ value, title }));
  return items.length > 1 ? [{ value: 'all', title: 'All services' }, ...items] : items;
});
const found = computed(() =>
  (r.value?.entries ?? []).filter(
    (e) => (closed.value || which.value === 'all' || e.to_decide || touched.has(keyOf(e))) && (service.value === 'all' || (e.service?.id ?? 'none') === service.value) && matches(e, search.value?.trim() ?? ''),
  ),
);

// ---- one password at a time, for a moment ----

const keyOfAttempt = (a: Attempt) => `${a.submission}/${a.position}`;
const shown = ref<{ key: string; password: string; until: number } | null>(null);
const asked = ref('');
const left = ref(0);
let timer = 0;
function hide() {
  window.clearInterval(timer);
  shown.value = null;
  asked.value = '';
}
function tick() {
  left.value = Math.ceil(((shown.value?.until ?? 0) - Date.now()) / 1000);
  if (left.value <= 0) hide();
}
async function show(a: Attempt) {
  hide();
  const key = keyOfAttempt(a);
  asked.value = key;
  const got = await guarded(() => api<{ password: string; seconds: number }>('POST', `/api/v1/submissions/${a.submission}/password`, { position: a.position }));
  // Somebody left the page meanwhile, or asked for another one.
  if (asked.value !== key) return;
  hide();
  if (!got) return;
  shown.value = { key, password: got.password, until: Date.now() + got.seconds * 1000 };
  timer = window.setInterval(tick, 250);
  tick();
}
const leave = () => document.visibilityState !== 'visible' && hide();
onMounted(() => {
  document.addEventListener('visibilitychange', leave);
  window.addEventListener('pagehide', hide);
});
onBeforeUnmount(() => {
  hide();
  document.removeEventListener('visibilitychange', leave);
  window.removeEventListener('pagehide', hide);
});

// ---- deciding ----

/** `seen` tells SIPHON on how many passwords a verdict is based: another one can arrive any time. */
async function decide(e: ReviewEntry, what: { verdict: Verdict; seen: number } | { verdict: null } | { note: string }) {
  touched.add(keyOf(e));
  const to = `/api/v1/participations/${e.participation}/verdicts/${e.service?.id ?? 'none'}`;
  const now = await submit(() => api<ReviewEntry>('PUT', to, what));
  if (now && r.value) put(withEntry(r.value, now));
  else await load();
  return !!now;
}
const about = ref<ReviewEntry | null>(null);
const taking = ref(false);
/** Pressing the chosen one again takes it back. */
async function choose(e: ReviewEntry, verdict: Verdict | null) {
  if (verdict) await decide(e, { verdict, seen: e.attempts.length });
  else if (!e.verdict?.note) await decide(e, { verdict: null });
  else {
    about.value = e;
    taking.value = true;
  }
}
async function takeBack() {
  if (about.value) await decide(about.value, { verdict: null });
  taking.value = false;
}
const writing = ref(false);
const note = ref('');
function write(e: ReviewEntry) {
  about.value = e;
  note.value = e.verdict?.note ?? '';
  errors.value = {};
  writing.value = true;
}
async function save() {
  const e = about.value;
  if (e && (await decide(e, { note: note.value }))) writing.value = false;
}

const closing = ref(false);
const opening = ref(false);
const reason = ref('');
async function close() {
  const seen = (r.value?.entries ?? []).reduce((all, e) => all + e.attempts.length, 0);
  const now = await submit(() => api<Review>('POST', `${url.value}/close`, { seen, to_decide: r.value?.to_decide }));
  closing.value = false;
  if (now) put(now);
  else await load();
}
function openAgain() {
  reason.value = '';
  errors.value = {};
  opening.value = true;
}
async function reopen() {
  const now = await submit(() => api<Review>('POST', `${url.value}/reopen`, { reason: reason.value }));
  if (!now) return errors.value.reason ? undefined : load();
  opening.value = false;
  put(now);
}
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; min-width: 0; }
.grow { flex: 1 1 260px; }
.top { gap: 12px; margin-bottom: 16px; }
.field { flex: 0 1 260px; }
.entries { border: 1px solid var(--ax-line); }
.entry { display: grid; grid-template-columns: minmax(140px, 1fr) minmax(0, 3fr) auto; gap: 12px 24px; padding: 14px 16px; }
.entry + .entry { border-top: 1px solid var(--ax-line); }
.attempts { display: grid; gap: 12px; min-width: 0; }
.attempt { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 4px 16px; }
.secret { display: flex; flex-wrap: wrap; gap: 4px 12px; align-items: center; align-content: flex-start; min-width: 0; }
.password { font-family: var(--ax-mono); white-space: pre-wrap; overflow-wrap: anywhere; min-width: 0; }
.left { white-space: nowrap; }
.new { font: 16px/1 var(--ax-machine); padding: 1px 6px; background: rgb(var(--v-theme-primary)); color: rgb(var(--v-theme-on-primary)); }
.verdict { width: 262px; }
.verdict > .v-btn-toggle { max-width: 100%; margin-bottom: 4px; }
.more { justify-self: start; margin-left: -8px; padding: 0 8px; }
@media (max-width: 1100px) {
  .entry { grid-template-columns: minmax(0, 1fr); }
  .verdict { width: auto; }
}
@media (max-width: 600px) { .attempt { grid-template-columns: minmax(0, 1fr); } }
</style>
