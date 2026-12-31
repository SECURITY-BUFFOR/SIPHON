<template>
  <section v-if="r && (r.problems.length || r.not_given)" class="ax-notice ax-notice--stop" aria-labelledby="uncounted">
    <h2 id="uncounted">Not everything can be counted</h2>
    <ul>
      <li v-for="p in r.problems" :key="p.problem" class="wrap">{{ count(p.count, 'result') }} cannot be used. {{ p.text }}</li>
      <li v-if="r.not_given" class="wrap">{{ count(r.not_given, 'result') }} came from an agent that did not get this campaign, as far as this server knows. They are counted. After a restored backup this can be right.</li>
    </ul>
  </section>

  <div class="ax-two-col mb-8">
    <v-card v-if="r" tag="section" class="pa-4" aria-labelledby="progress">
      <div class="d-flex justify-space-between ga-3 mb-3">
        <h2 id="progress" class="ax-h3">How far people went</h2>
        <picture-button title="How far people went" :campaign="campaign.name" :make="picture" />
      </div>
      <ol class="steps">
        <li v-for="s in r.steps" :key="s.key">
          <span class="wrap"><router-link :to="who({ step: s.key })">{{ s.title }}</router-link><template v-if="s.key === 'opened'"> *</template></span>
          <span class="number"><b>{{ s.people.toLocaleString('en') }}</b> <span class="muted share">{{ percent(s.people, sent) }}</span></span>
          <div class="track" :title="`${s.title}: ${s.people} of ${sent}`" aria-hidden="true"><i v-if="s.people" :style="{ width: `${(100 * s.people) / sent}%` }" /></div>
          <router-link v-if="s.key === 'real' && r.to_decide" :to="who({ step: 'to_decide' })" class="muted below">{{ r.to_decide.toLocaleString('en') }} not decided yet</router-link>
        </li>
      </ol>
      <p v-if="r.steps.some((s) => s.key === 'opened')" class="ax-meta mt-3 mb-0">* Unreliable: mail programs block pictures, or load them by themselves.</p>
    </v-card>
    <v-card tag="section" class="pa-4" aria-labelledby="sending">
      <h2 id="sending" class="ax-h3 mb-2">Sending</h2>
      <dl class="ax-facts">
        <slot />
        <template v-if="r">
          <dt>Reported</dt>
          <dd class="d-flex flex-wrap align-center reported">
            <router-link v-if="r.reported" :to="who({ step: 'reported' })">{{ people(r.reported) }}</router-link><span v-else>Nobody</span>
            <v-btn v-if="canEnter" variant="outlined" size="small" @click="entering = true">Enter a report</v-btn>
            <p v-if="campaign.sending?.mailbox_fails_since" class="ax-problem w-100 mb-0">The <router-link :to="`/companies/${campaign.company.id}/senders`">mailbox</router-link> cannot be read. Since {{ moment(campaign.sending.mailbox_fails_since) }} no reports from there are counted.</p>
            <p v-if="campaign.sending?.mailbox_left_out" class="muted w-100 mb-0">{{ count(campaign.sending.mailbox_left_out, 'email') }} in the <router-link :to="`/companies/${campaign.company.id}/senders`">mailbox</router-link> could not be read. Reports among them have to be entered by hand.</p>
          </dd>
          <template v-if="r.scanned !== null">
            <dt>QR code</dt>
            <dd><router-link v-if="r.scanned" :to="who({ step: 'scanned' })">{{ people(r.scanned) }}</router-link><span v-else>Nobody</span> scanned it</dd>
          </template>
          <template v-if="r.finished"><dt>At the end</dt><dd><router-link :to="who({ step: 'finished' })">{{ people(r.finished) }}</router-link></dd></template>
          <template v-if="left"><dt>Left out</dt><dd>{{ left }} by programs, such as mail scanners</dd></template>
          <template v-if="r.passed_on"><dt>Passed on</dt><dd><router-link :to="who({ step: 'passed_on' })">{{ people(r.passed_on) }}</router-link>, maybe: another browser in another network</dd></template>
          <template v-if="r.not_let_in"><dt>Not let in</dt><dd><router-link :to="who({ step: 'not_let_in' })">{{ people(r.not_let_in) }}</router-link> from where the engagement lets nobody in</dd></template>
        </template>
      </dl>
    </v-card>
  </div>

  <campaign-pace :campaign="campaign" />
  <campaign-choices :campaign="campaign" />

  <template v-if="r">
    <section v-if="r.departments.some((d) => d.name)" class="mb-8" aria-labelledby="departments">
      <h2 id="departments" class="ax-h3 mb-3">Departments</h2>
      <v-table class="ax-table">
        <thead><tr><th>Department</th><th class="n d-none d-md-table-cell">People</th><th class="n d-none d-sm-table-cell">Clicked</th><th class="n d-none d-md-table-cell">Gave a password</th><th class="n d-none d-md-table-cell">Real</th><th class="wide"><span class="d-none d-md-inline">Share that gave a password</span><span class="d-md-none">Gave a password</span></th></tr></thead>
        <tbody>
          <tr v-for="d in departments.slice(0, allDepartments ? undefined : FEW)" :key="d.name ?? ''">
            <td class="wrap"><router-link :to="who({ department: d.name ?? '' })">{{ d.name ?? 'No department' }}</router-link></td>
            <td class="n d-none d-md-table-cell">{{ d.people.toLocaleString('en') }}</td>
            <td class="n d-none d-sm-table-cell">{{ d.clicked.toLocaleString('en') }}</td>
            <td class="n d-none d-md-table-cell">{{ d.password.toLocaleString('en') }}</td>
            <td class="n d-none d-md-table-cell">{{ d.real.toLocaleString('en') }}</td>
            <td :title="`${d.name ?? 'No department'}: ${d.password} of ${d.people}`">
              <div class="part">
                <div class="track d-none d-md-block" aria-hidden="true"><i v-if="d.password" :style="{ width: `${(100 * d.password) / d.people}%` }" /></div>
                <span class="n"><span class="d-md-none">{{ d.password.toLocaleString('en') }} of {{ d.people.toLocaleString('en') }}, </span>{{ percent(d.password, d.people) }}</span>
              </div>
            </td>
          </tr>
        </tbody>
      </v-table>
      <v-btn v-if="departments.length > FEW && !allDepartments" variant="outlined" class="mt-3" @click="allDepartments = true">Show all {{ departments.length }}</v-btn>
    </section>

    <section v-if="r.services.length" class="mb-8" aria-labelledby="services">
      <h2 id="services" class="ax-h3 mb-3">Services</h2>
      <v-table class="ax-table">
        <thead><tr><th>Password for</th><th class="n d-none d-sm-table-cell">People</th><th class="n">Real</th><th class="n d-none d-md-table-cell">Not real</th><th class="n d-none d-md-table-cell">Unsure</th><th class="n">To decide</th></tr></thead>
        <tbody>
          <tr v-for="s in r.services" :key="s.id ?? ''">
            <td class="wrap">{{ s.name ?? 'No service' }}<div class="muted d-sm-none">{{ people(s.password) }}</div></td>
            <td class="n d-none d-sm-table-cell">{{ s.password.toLocaleString('en') }}</td>
            <td class="n">{{ s.real.toLocaleString('en') }}</td>
            <td class="n d-none d-md-table-cell">{{ s.not_real.toLocaleString('en') }}</td>
            <td class="n d-none d-md-table-cell">{{ s.unsure.toLocaleString('en') }}</td>
            <td class="n">{{ s.to_decide.toLocaleString('en') }}</td>
          </tr>
        </tbody>
      </v-table>
    </section>
    <section v-if="r.attachments.length" class="mb-8" aria-labelledby="attachments">
      <h2 id="attachments" class="ax-h3 mb-3">Attachments</h2>
      <v-table class="ax-table">
        <thead><tr><th>File</th><th class="n">Opened</th><th class="n">Used its link</th></tr></thead>
        <tbody>
          <tr v-for="a in r.attachments" :key="a.id ?? ''"><td class="wrap py-2">{{ a.name }}</td><td class="n">{{ a.opened.toLocaleString('en') }}</td><td class="n">{{ a.followed.toLocaleString('en') }}</td></tr>
        </tbody>
      </v-table>
      <p class="ax-meta mt-3 mb-0"><router-link v-if="r.opened_a_file" :to="who({ step: 'opened_a_file' })">{{ people(r.opened_a_file) }}</router-link><template v-else>Nobody</template> opened one, as far as SIPHON can see: Office files tell it only after “Enable Editing”, and PDF files and invitations only when their link is used.</p>
    </section>
    <section v-if="r.pages.length" class="mb-8" aria-labelledby="pages">
      <h2 id="pages" class="ax-h3 mb-3">Pages</h2>
      <v-table class="ax-table">
        <thead><tr><th>Page</th><th class="n">Opened</th><th class="n">Sent the form</th></tr></thead>
        <tbody>
          <tr v-for="p in r.pages" :key="p.id"><td class="wrap">{{ p.name }}</td><td class="n">{{ p.opened.toLocaleString('en') }}</td><td class="n">{{ p.sent === null ? '—' : p.sent.toLocaleString('en') }}</td></tr>
        </tbody>
      </v-table>
    </section>
  </template>

  <report-form v-model="entering" :campaign-id="campaign.id" @saved="load" @entered="load" />
</template>

<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import type { LocationQueryRaw } from 'vue-router';
import { api } from '@/api/client';
import type { Campaign, Results } from '@/api/types';
import { useRepeat } from '@/composables/repeat';
import { useToastStore } from '@/stores/toast';
import { count, moment, percent } from '@/util/format';
import { count as people } from '@/util/people';
import { bars } from '@/util/picture';
import CampaignChoices from '@/components/CampaignChoices.vue';
import CampaignPace from '@/components/CampaignPace.vue';
import PictureButton from '@/components/PictureButton.vue';
import ReportForm from '@/components/ReportForm.vue';

/** So many departments are on the page at first. */
const FEW = 12;

const props = defineProps<{ campaign: Campaign }>();
const toast = useToastStore();
const r = ref<Results | null>(null);
async function read() {
  r.value = await api<Results>('GET', `/api/v1/campaigns/${props.campaign.id}/results`);
}
const load = () => read().catch(toast.error);
onMounted(load);
useRepeat(read, () => (props.campaign.state === 'ended' ? 30_000 : 5000));

const sent = computed(() => r.value?.steps[0].people ?? 0);
const picture = () =>
  bars('How far people went', `${people(sent.value)} got the email`, (r.value?.steps ?? []).map((s) => ({
    text: s.title, value: s.people.toLocaleString('en'), share: percent(s.people, sent.value), part: sent.value ? s.people / sent.value : 0,
  })));
const canEnter = computed(() => props.campaign.company.roles.includes('operator'));
const entering = ref(false);
/** The people behind a number. */
const who = (query: LocationQueryRaw) => ({ name: 'campaign', params: { campaignId: props.campaign.id, tab: 'people' }, query });
const left = computed(() => {
  const { visits = 0, pictures = 0, files = 0 } = r.value?.automatic ?? {};
  const all = [visits ? count(visits, 'visit') : '', pictures ? count(pictures, 'picture') : '', files ? count(files, 'attachment') : ''].filter(Boolean);
  return all.length > 1 ? `${all.slice(0, -1).join(', ')} and ${all.at(-1)}` : all.join('');
});

const allDepartments = ref(false);
/** Where most people gave a password comes first. */
const departments = computed(() => {
  const share = (d: Results['departments'][number]) => d.password / d.people;
  return [...(r.value?.departments ?? [])].sort((a, b) => share(b) - share(a));
});
</script>

<style scoped>
.wrap { overflow-wrap: anywhere; min-width: 0; }
.steps { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: fit-content(40%) max-content minmax(0, 1fr); gap: 10px 14px; }
.steps > li { display: grid; grid-template-columns: subgrid; grid-column: 1 / -1; align-items: center; }
.number { text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }
.share { display: inline-block; min-width: 46px; }
.track { height: 14px; border-left: 1px solid rgba(var(--v-theme-on-surface), 0.6); }
.track > i { display: block; height: 100%; min-width: 2px; background: rgb(var(--v-theme-primary)); }
.below { grid-column: 1 / -1; font-size: 13px; }
.reported { gap: 4px 12px; }
.n { text-align: right !important; font-variant-numeric: tabular-nums; }
.part { display: grid; grid-template-columns: minmax(0, 1fr) 44px; gap: 10px; align-items: center; }
.part > .track { height: 10px; min-width: 60px; }
@media (min-width: 960px) { .wide { width: 38%; } }
@media (max-width: 959px) { .part { grid-template-columns: minmax(0, 1fr); } }
@media (max-width: 600px) {
  .steps { grid-template-columns: minmax(0, 1fr) max-content; }
  .steps .track { grid-column: 1 / -1; }
}
</style>
