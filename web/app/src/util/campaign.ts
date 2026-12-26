import type { RouteLocationRaw } from 'vue-router';
import type { Campaign, CampaignStateName, Scenario } from '@/api/types';
import { day } from '@/util/format';

export const STATES: Record<CampaignStateName, string> = {
  draft: 'Not started',
  waiting: 'Waiting',
  running: 'Running',
  paused: 'Paused',
  ended: 'Ended',
};

/** What somebody reads before they finish one. */
export const FINISH = 'No more emails go out, and its links lead nowhere. What people did so far stays. There is no way back.';

const days = (n: number) => (n === 1 ? '1 day' : `${n} days`);

/** When the emails go out, and what limits it. */
export function schedule({ schedule: s }: Campaign): [string, string] {
  const from = s.date ? `${day(s.date)} at ${s.time}` : 'Right after the start';
  const over = s.days ? `, over ${days(s.days)}` : ', as fast as the sender may';
  const hours = s.hours ? `Only from Monday to Friday, ${s.hours.from} to ${s.hours.to}, ${s.time_zone}` : `At any hour. Times are those of ${s.time_zone}.`;
  return [from + over, hours];
}

type Crumb = { title: string; to?: RouteLocationRaw };
/** The path to a campaign, without the campaign itself. */
export const pathToCampaign = (company: { id: string; name: string }, engagement: { id: string; name: string }): Crumb[] => [
  { title: company.name, to: { name: 'company-engagements', params: { companyId: company.id } } },
  { title: engagement.name, to: { name: 'engagement', params: { engagementId: engagement.id } } },
];

// The copy of a campaign, an entry of the library and a scenario of a company are shown and changed alike.

/** The path to a scenario, without the scenario itself. */
export function pathToScenario({ campaign, company }: Scenario): Crumb[] {
  if (!company) return [{ title: 'Library', to: { name: 'library' } }];
  if (campaign) return [...pathToCampaign(company, campaign.engagement), { title: campaign.name, to: { name: 'campaign', params: { campaignId: campaign.id } } }];
  return [{ title: company.name, to: { name: 'company-scenarios', params: { companyId: company.id } } }];
}
export const nameOfScenario = (s: Scenario) => (s.campaign ? 'Pages and email' : s.name);
export const tabOfScenario = (s: Scenario) => (s.campaign ? 'company-engagements' : 'company-scenarios');
/** What people got to see in a campaign that is over stays as it was. */
export const canChangeScenario = (s: Scenario | null) => !!(s?.library?.can_change || s?.company?.roles.includes('operator')) && s.campaign?.state !== 'ended';
