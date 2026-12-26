const names = new Intl.DisplayNames('en', { type: 'language', fallback: 'code' });
/** "Polish" for "pl". */
export const languageName = (code: string) => names.of(code) ?? code;

const COMMON = 'bg cs da de el en es et fi fr hr hu it lt lv nb nl pl pt ro sk sl sv tr uk'.split(' ');
/** What a form offers; a language that is there already stays possible. */
export function languages(now = ''): { value: string; title: string }[] {
  const codes = now && !COMMON.includes(now) ? [...COMMON, now] : COMMON;
  const list = codes.map((value) => ({ value, title: languageName(value) }));
  return [{ value: '', title: 'Not said' }, ...list.sort((a, b) => a.title.localeCompare(b.title))];
}
