import type { Handling, Known, Rule, Scenario, StageField, StageShort } from '@/api/types';

export const HANDLING: Record<Handling, string> = {
  keep: 'Keep the answer',
  record_only: 'Only record that it was filled in',
  username: 'Username',
  password: 'Password',
  masked_password: 'Masked password',
  one_time_code: 'One-time code, only recorded',
};
export const isPassword = (h: Handling) => h === 'password' || h === 'masked_password';
/** Whether a page with these fields leaves passwords out: all of them, or none. */
export const leavesOut = (fields: Pick<StageField, 'handling'>[]) => fields.some((f) => f.handling === 'masked_password');
/** What somebody can choose for a field of such a page. */
export function handlings(fields: Pick<StageField, 'handling'>[]) {
  const other = leavesOut(fields) ? 'password' : 'masked_password';
  return (Object.keys(HANDLING) as Handling[]).filter((h) => h !== other).map((value) => ({ value, title: HANDLING[value] }));
}

/** What happens to files that an email takes from other servers. */
export const LEFT_OUT = 'Emails leave them out, so that no other server learns who opens them. Save these files and use them from here.';
/** Whether a link in an email leads to the first page of the campaign. */
export const isCampaign = (address: string) => /^\{\{\s*link\s*\}\}$/.test(address.trim());

/** What stands for the picture with everybody's QR code. */
export const QR_CODE = '{{ qrcode }}';
export const isQrCode = (address: string) => /^\{\{\s*qrcode\s*\}\}$/.test(address.trim());
/** What stands for the picture with the logo of the company. */
export const LOGO = '{{ company.logo }}';
export const isLogo = (address: string) => /^\{\{\s*company\.logo\s*\}\}$/.test(address.trim());
export const hasQrCode = (html: string) => /\{\{\s*qrcode\s*\}\}/.test(html);

/** Nobody learns what was typed there, so rules cannot compare it. */
export const isSecret = (h: Handling) => isPassword(h) || h === 'one_time_code';

const plural = (n: number, one: string) => (n === 1 ? `1 ${one}` : `${n} ${one}s`);

/** What a page asks for: "Username, password, 2 more fields". */
export function asks(stage: StageShort): string {
  const has = (h: Handling) => stage.fields.some((f) => f.handling === h);
  const known: [Handling, string][] = [['username', 'username'], ['password', 'password'], ['masked_password', 'password (not collected)'], ['one_time_code', 'one-time code']];
  const named = known.filter(([h]) => has(h)).map(([, name]) => name);
  const others = stage.fields.filter((f) => !known.some(([h]) => h === f.handling)).length;
  if (!named.length) return others ? plural(others, 'field') : '';
  const said = [...named, ...(others ? [plural(others, 'more field')] : [])].join(', ');
  return said[0].toUpperCase() + said.slice(1);
}

/** What the lists of people say. */
export const KNOWN: Record<Known, string> = { department: 'Department', position: 'Position' };

/** "“HR”, “IT” or “Sales”". The end of a long list is only counted, as in the report, unless it is `whole`. */
export function namesOf(values: string[], word: 'and' | 'or', whole = false): string {
  const said = values.slice(0, whole ? undefined : values.length > 5 ? 4 : 5).map((v) => `“${v}”`);
  if (values.length > said.length) said.push(`${values.length - said.length} more`);
  return said.length > 1 ? `${said.slice(0, -1).join(', ')} ${word} ${said.at(-1)}` : (said[0] ?? '…');
}
/** When a rule fits: "“VPN” is “no”", or "Department is “HR” or “IT”". */
export function ruleTest(rule: Rule, stage: Pick<StageShort, 'fields'>, whole = false): string {
  const { test } = rule;
  const name = 'person' in rule ? KNOWN[rule.person] : `“${stage.fields.find((f) => f.name === rule.field)?.label ?? rule.field}”`;
  const fits = { empty: 'is empty', not_empty: 'is filled in', equals: 'is', contains: 'contains', matches: 'matches', one_of: 'is' }[test.is];
  return `${name} ${fits}${'value' in test ? ` ${namesOf([test.value].flat(), 'or', whole)}` : ''}`;
}
/** What it does then: "finish". */
export const ruleThen = ({ then }: Rule, stages: StageShort[]) =>
  then.do === 'go_to' ? `go to “${stages.find((s) => s.id === then.stage)?.name ?? 'a deleted page'}”` : then.do === 'ask_again' ? 'ask again' : 'finish';
/** A rule as a sentence: "If “VPN” is “no”, finish". */
export const ruleText = (rule: Rule, stage: Pick<StageShort, 'fields'>, stages: StageShort[], whole = false) => `If ${ruleTest(rule, stage, whole)}, ${ruleThen(rule, stages)}`;

/** One line about each page of a scenario. */
export function summary(scenario: Scenario, number: number): string[] {
  const stage = scenario.stages[number];
  const last = number === scenario.stages.length - 1;
  const rules = stage.rules.slice(0, 2).map((r) => ruleText(r, stage, scenario.stages));
  if (stage.rules.length > 2) rules.push(plural(stage.rules.length - 2, 'more rule'));
  return [asks(stage), ...rules, last && !scenario.redirect_url ? 'The end: people stay on this page' : ''].filter(Boolean);
}

/** The file that an address in a page names, by its path from the page. `null`: it names none here. */
export function filePath(address: string): string | null {
  const plain = address.trim().replace(/\\/g, '/');
  if (/^([a-z][a-z\d+.-]*:|\/\/)/i.test(plain)) return null;
  const letters = plain.split(/[?#]/)[0].replace(/(%[\da-f]{2})+/gi, (code) => {
    try {
      return decodeURIComponent(code);
    } catch {
      return code;
    }
  });
  const parts: string[] = [];
  for (const part of letters.split('/')) {
    if (part === '..') parts.pop();
    else if (part && part !== '.') parts.push(part);
  }
  return parts.join('/');
}
