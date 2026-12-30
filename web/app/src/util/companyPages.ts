/** The pages of a company, as tabs and in the path at the top. */
export const COMPANY_PAGES: { name: string; title: string; manager?: boolean }[] = [
  { name: 'company-engagements', title: 'Engagements' },
  { name: 'company-results', title: 'Results' },
  { name: 'company-scenarios', title: 'Scenarios' },
  { name: 'company-lists', title: 'People' },
  { name: 'company-senders', title: 'Senders' },
  { name: 'company-services', title: 'Services' },
  { name: 'company-members', title: 'Members', manager: true },
  { name: 'company-settings', title: 'Settings', manager: true },
];
