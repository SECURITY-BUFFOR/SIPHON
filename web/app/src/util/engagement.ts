import type { EngagementStateName, MissingPart } from '@/api/types';

export const STATES: Record<EngagementStateName, string> = {
  incomplete: 'Not ready',
  upcoming: 'Upcoming',
  running: 'Running',
  ended: 'Ended',
  stopped: 'Stopped',
};

export const MISSING: Record<MissingPart, { title: string; text: string }> = {
  domains: { title: 'Domains', text: 'Which email domains the client allows.' },
  dates: { title: 'First and last day', text: 'When the client allows tests.' },
  approver: { title: 'Approver', text: 'Who at the client signed, with role and contact.' },
  authorization: { title: 'Signed authorization', text: 'Upload the file the client signed.' },
  emergency_contact: { title: 'Emergency contact', text: 'Whom to call if something goes wrong.' },
};
