/** What everybody gets at a web address who has no valid link, as a form holds it. */
import type { MailHeader, NeutralKind, WebAddress } from '@/api/types';
import { filledIn, headerRow, type HeaderRow } from '@/components/HeaderRows.vue';

export type Strangers = {
  kind: NeutralKind;
  scenario: string | null;
  url: string;
  /** "Not found" as the operator wrote it; `null`: nobody looked at it here, so it stays as it is. */
  page: string | null;
  status: string;
  headers: HeaderRow[];
  content: string;
  /** Whether the answer that is stored is here. */
  loaded: boolean;
};
/** What the server says about it. */
export type Written = { status: number | null; headers: MailHeader[]; content: string | null };

/** The page of the agent, `NOT_FOUND` in `siphon-agent/src/pages.rs`, with a place for styles. They are those that browsers have anyway. */
export const USUAL_PAGE = `<!DOCTYPE html>
<html lang="en">
<head>
<title>Not found</title>
<style>
body { margin: 8px; color: black; background: white; font-family: serif; }
h1 { font-size: 2em; }
</style>
</head>
<body>
<h1>Not found</h1>
</body>
</html>
`;

/** What the agent sends with its own page. */
const USUAL_HEADERS: MailHeader[] = [
  { name: 'Content-Type', value: 'text/html; charset=utf-8' },
  { name: 'Cache-Control', value: 'no-store' },
  { name: 'Referrer-Policy', value: 'no-referrer' },
  { name: 'X-Content-Type-Options', value: 'nosniff' },
  { name: 'X-Robots-Tag', value: 'noindex' },
];

export function strangersAt(a: WebAddress | null): Strangers {
  const neutral = a?.neutral;
  return {
    kind: neutral?.kind ?? 'not_found',
    scenario: neutral?.scenario?.id ?? null,
    url: neutral?.url ?? '',
    page: null,
    status: '404',
    headers: USUAL_HEADERS.map(headerRow),
    content: USUAL_PAGE,
    loaded: neutral?.kind !== 'answer',
  };
}

/** Puts in what is stored: an answer has a status, the page has none. */
export function fillIn(form: Strangers, { status, headers, content }: Written) {
  if (status === null) form.page = content ?? USUAL_PAGE;
  else Object.assign(form, { status: String(status), headers: headers.map(headerRow), content: content ?? '', loaded: true });
}

/** The fields of a request. What is not here stays as it is. */
export function toSend(form: Strangers): Record<string, unknown> {
  const { kind, scenario, url, page, status, headers, content, loaded } = form;
  const neutral = { neutral: kind };
  switch (kind) {
    case 'page': return { ...neutral, neutral_scenario: scenario };
    case 'redirect': return { ...neutral, neutral_url: url };
    case 'answer': return loaded ? { ...neutral, neutral_status: status.trim() === '' ? null : Number(status), neutral_headers: filledIn(headers), neutral_content: content } : neutral;
    default: return page === null ? neutral : { ...neutral, neutral_content: page === USUAL_PAGE ? '' : page };
  }
}
