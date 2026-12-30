// Audit event codes (`<area>.<object>[.<action>]`, defined by the backend in
// crates/siphon-core/src/audit.rs) with the labels the audit page shows.

export type AuditTone = 'default' | 'warning' | 'error';

export interface AuditArea {
  id: string;
  label: string;
  icon: string;
  events: Record<string, string>;
}

export const AUDIT_AREAS: AuditArea[] = [
  {
    id: 'auth',
    label: 'Sign-in and sessions',
    icon: 'mdi-login-variant',
    events: {
      'auth.sign_in.succeeded': 'Signed in',
      'auth.sign_in.failed': 'Sign-in failed',
      'auth.sign_out': 'Signed out',
      'auth.admin_mode.on': 'Administrator mode on',
      'auth.admin_mode.off': 'Administrator mode off',
    },
  },
  {
    id: 'account',
    label: 'Account security',
    icon: 'mdi-shield-key-outline',
    events: {
      'account.password.changed': 'Password changed',
      'account.password.reset_requested': 'Password reset requested',
      'account.mfa.added': 'Second factor added',
      'account.mfa.removed': 'Second factor removed',
      'account.api_token.created': 'API token created',
      'account.api_token.revoked': 'API token revoked',
      'account.identity.linked': 'Sign-in identity linked',
      'account.identity.unlinked': 'Sign-in identity unlinked',
    },
  },
  {
    id: 'user',
    label: 'Users',
    icon: 'mdi-account-cog-outline',
    events: {
      'user.created': 'User created',
      'user.updated': 'User updated',
      'user.roles.changed': 'User roles changed',
      'user.deleted': 'User deleted',
      'user.axiom_connected': 'Account connected with AXIOM',
      'user.axiom_disconnected': 'Account disconnected from AXIOM',
    },
  },
  {
    id: 'company',
    label: 'Companies',
    icon: 'mdi-domain',
    events: {
      'company.created': 'Company created',
      'company.updated': 'Company updated',
      'company.deleted': 'Company deleted',
      'company.member.changed': 'Company roles changed',
      'company.results_exported': 'Results of several campaigns saved as a file',
      'company.passwords_exported': 'Results of several campaigns with whole passwords saved as a file',
    },
  },
  {
    id: 'service',
    label: 'Services',
    icon: 'mdi-application-outline',
    events: {
      'service.created': 'Service created',
      'service.updated': 'Service updated',
      'service.deleted': 'Service deleted',
    },
  },
  {
    id: 'list',
    label: 'Lists of people',
    icon: 'mdi-account-multiple-outline',
    events: {
      'list.created': 'List created',
      'list.updated': 'List renamed',
      'list.deleted': 'List deleted',
      'list.imported': 'People imported',
      'list.exported': 'List saved as a file',
      'list.person.added': 'Person added',
      'list.person.updated': 'Person changed',
      'list.person.removed': 'Person taken off',
    },
  },
  {
    id: 'sender',
    label: 'Senders',
    icon: 'mdi-email-fast-outline',
    events: {
      'sender.created': 'Sender created',
      'sender.updated': 'Sender changed',
      'sender.deleted': 'Sender deleted',
      'mailbox.updated': 'Mailbox for reported emails changed',
      'mailbox.deleted': 'Mailbox for reported emails removed',
    },
  },
  {
    id: 'scenario',
    label: 'Scenarios',
    icon: 'mdi-sign-direction',
    events: {
      'scenario.created': 'Scenario created',
      'scenario.updated': 'Scenario updated',
      'scenario.copied': 'Scenario copied',
      'scenario.exported': 'Scenario saved as a file',
      'scenario.imported': 'Scenario made from a file',
      'scenario.deleted': 'Scenario deleted',
      'scenario.email.created': 'Email of a scenario created',
      'scenario.email.imported': 'Email of a scenario imported',
      'scenario.email.updated': 'Email of a scenario updated',
    },
  },
  {
    id: 'page',
    label: 'Pages',
    icon: 'mdi-file-code-outline',
    events: {
      'page.created': 'Page created',
      'page.imported': 'Page imported',
      'page.updated': 'Page updated',
      'page.deleted': 'Page deleted',
    },
  },
  {
    id: 'block',
    label: 'Blocks',
    icon: 'mdi-view-dashboard-outline',
    events: {
      'block.created': 'Block kept',
      'block.updated': 'Block renamed',
      'block.deleted': 'Block removed',
    },
  },
  {
    id: 'campaign',
    label: 'Campaigns',
    icon: 'mdi-bullseye-arrow',
    events: {
      'campaign.created': 'Campaign created',
      'campaign.updated': 'Campaign updated',
      'campaign.deleted': 'Campaign deleted',
      'campaign.started': 'Campaign started',
      'campaign.paused': 'Campaign paused',
      'campaign.continued': 'Campaign continued',
      'campaign.ended': 'Campaign ended',
      'campaign.answers': 'Answers arrived',
      'campaign.send_again': 'Email of a campaign sent again',
      'campaign.address_refused': 'Address outside of the engagement refused',
      'campaign.test_email': 'Test email of a campaign sent',
      'campaign.reported': 'Report of an email entered',
      'campaign.reports_entered': 'Reports of emails entered from files',
      'campaign.reports_found': 'Reports of emails found in the mailbox',
      'campaign.not_reported': 'Report of an email taken back',
      'campaign.exported': 'Results saved as a file',
      'campaign.passwords_exported': 'Results with whole passwords saved as a file',
    },
  },
  {
    id: 'review',
    label: 'Review',
    icon: 'mdi-eye-check-outline',
    events: {
      'review.password_shown': 'Password shown',
      'review.verdict': 'Verdict about a password',
      'review.note': 'Note about a password',
      'review.closed': 'Review closed',
      'review.reopened': 'Review opened again',
    },
  },
  {
    id: 'engagement',
    label: 'Engagements',
    icon: 'mdi-file-sign',
    events: {
      'engagement.created': 'Engagement created',
      'engagement.updated': 'Engagement updated',
      'engagement.scope.changed': 'Scope changed',
      'engagement.visitors.changed': 'Allowed visitors changed',
      'engagement.mark.changed': 'Engagement header changed',
      'engagement.authorization.added': 'Authorization added',
      'engagement.authorization.removed': 'Authorization removed',
      'engagement.stopped': 'Engagement stopped',
      'engagement.resumed': 'Engagement resumed',
      'engagement.deleted': 'Engagement deleted',
      'engagement.finding_created': 'Finding created in AXIOM',
    },
  },
  {
    id: 'agent',
    label: 'Agents',
    icon: 'mdi-server-network',
    events: {
      'agent.created': 'Agent created',
      'agent.enrolled': 'Agent set up',
      'agent.updated': 'Agent updated',
      'agent.removed': 'Agent removed',
    },
  },
  {
    id: 'address',
    label: 'Web addresses',
    icon: 'mdi-web',
    events: {
      'address.created': 'Web address added',
      'address.updated': 'Web address changed',
      'address.deleted': 'Web address removed',
      'address.test_email': 'Test email sent',
      'address.certificate.changed': 'Certificate changed',
    },
  },
  {
    id: 'backup',
    label: 'Backups',
    icon: 'mdi-database-arrow-down-outline',
    events: {
      'backup.created': 'Backup created',
      'backup.restored': 'Backup restored',
    },
  },
  {
    id: 'countries',
    label: 'Country data',
    icon: 'mdi-earth',
    events: {
      'countries.uploaded': 'Country data uploaded',
      'countries.reset': 'Back to the built-in country data',
    },
  },
  {
    id: 'settings',
    label: 'Settings',
    icon: 'mdi-cog-outline',
    events: { 'settings.changed': 'Settings changed' },
  },
];

const AREA_BY_ID = new Map(AUDIT_AREAS.map((a) => [a.id, a]));

export function auditArea(code: string): AuditArea | undefined {
  return AREA_BY_ID.get(code.split('.')[0]);
}

/** The label of an event code; unknown codes are shown in a readable form of the code itself. */
export function auditLabel(code: string): string {
  const known = auditArea(code)?.events[code];
  if (known) return known;
  const text = code.replace(/[._]+/g, ' ').trim();
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** Failures stand out; removals and revocations are highlighted less. */
export function auditTone(code: string): AuditTone {
  if (code.endsWith('.failed')) return 'error';
  if (/\.(deleted|removed|revoked|unlinked|restored|stopped)$/.test(code) || code === 'auth.admin_mode.on') return 'warning';
  return 'default';
}
