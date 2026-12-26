import type { Attempt, PasswordVerdict, Review, ReviewEntry, Verdict } from '@/api/types';

export const VERDICTS: { value: Verdict; title: string }[] = [
  { value: 'real', title: 'Real' },
  { value: 'not_real', title: 'Not real' },
  { value: 'unsure', title: 'Unsure' },
];

/** What is known of the passwords of a person. */
export const FOUND: Record<PasswordVerdict, string> = { real: 'Real', not_real: 'Not real', unsure: 'Unsure', to_decide: 'Not decided yet' };

export const keyOf = (e: ReviewEntry) => `${e.participation}/${e.service?.id ?? 'none'}`;
export const nameOf = (p: { first_name: string; last_name: string; email: string }) => `${p.first_name} ${p.last_name}`.trim() || p.email;

/** What can be said about a password without showing it. */
export function hintsOf(a: Attempt, service: string | undefined): string {
  const h = a.hints;
  const kinds = h.kinds && [h.kinds.lower || h.kinds.upper ? 'letters' : '', h.kinds.digits ? 'digits' : '', h.kinds.others ? 'signs' : ''].filter(Boolean);
  return [
    h.fits_person === null ? '' : h.fits_person ? 'fits this person' : 'does not fit this person',
    `${h.length === 1 ? '1 character' : `${h.length} characters`}${kinds ? ` (${kinds.join(', ')})` : ''}${h.too_short ? `, too short for ${service ?? 'this service'}` : ''}`,
    h.typed_again ? (a.masked ? 'looks the same as another one' : 'typed more than once') : '',
    h.used_elsewhere ? (a.masked ? 'looks like one for something else' : 'typed for something else, too') : '',
  ].filter(Boolean).join(' · ');
}

/** Whether everything somebody searches for is said about this person or what they typed. */
export function matches(e: ReviewEntry, search: string): boolean {
  const said = [nameOf(e.person), e.person.email, e.person.department, ...e.attempts.map((a) => a.username ?? '')].join(' ').toLowerCase();
  return search.toLowerCase().split(/\s+/).every((word) => said.includes(word));
}

/** The review with this entry as it is now. */
export function withEntry(r: Review, now: ReviewEntry): Review {
  const entries = r.entries.map((e) => (keyOf(e) === keyOf(now) ? now : e));
  return { ...r, entries, to_decide: entries.filter((e) => e.to_decide).length };
}
