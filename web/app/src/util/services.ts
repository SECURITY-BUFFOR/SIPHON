import type { Service, StageShort } from '@/api/types';

/** What a page can imitate, with the words that follow "the password of". */
const ALL: Record<string, [name: string, one: string]> = {
  vpn: ['VPN', 'a VPN'],
  webmail: ['Webmail', 'a webmail'],
  sso: ['Single sign-on', 'a single sign-on'],
  payroll: ['Payroll', 'a payroll system'],
  hr: ['HR', 'an HR system'],
  files: ['Files', 'a file share'],
  intranet: ['Intranet', 'an intranet'],
  other: ['Other', 'another service'],
};
export const kindName = (kind: string) => ALL[kind]?.[0] ?? kind;
export const oneOf = (kind: string) => ALL[kind]?.[1] ?? kind;
export const KINDS = Object.entries(ALL).map(([value, [title, one]]) => ({ value, title, one }));

/** Which service each page of a copy asks for; `null` is chosen later. */
export type Choices = Record<string, string | null>;
/** The only service of the kind that a page asks for. Of several, SIPHON picks none. */
export function suggested(pages: StageShort[], services: Service[]): Choices {
  const only = (kind: string | null) => {
    const fitting = services.filter((s) => s.kind === kind);
    return fitting.length === 1 ? fitting[0].id : null;
  };
  return Object.fromEntries(pages.map((p) => [p.id, only(p.service_kind)]));
}
