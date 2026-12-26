import { formatDistanceToNow, format, parseISO } from 'date-fns';

export function relative(iso: string | null | undefined): string {
  if (!iso) return '';
  return formatDistanceToNow(new Date(iso), { addSuffix: true });
}

export function dateTime(iso: string | null | undefined): string {
  if (!iso) return '';
  return format(new Date(iso), 'yyyy-MM-dd HH:mm');
}

/** The time of a moment today, as in "10:42". */
export const clock = (iso: string) => format(new Date(iso), 'HH:mm');

/** A day (`YYYY-MM-DD`) as "11 January 2027". */
export const day = (iso: string) => format(parseISO(iso), 'd MMMM yyyy');

/** A moment as "11 January 2027 at 10:42". */
export const moment = (iso: string) => format(parseISO(iso), "d MMMM yyyy 'at' HH:mm");

/** "1 page", "1,204 pages". */
export const count = (n: number, one: string) => `${n.toLocaleString('en')} ${n === 1 ? one : `${one}s`}`;

/** A part of a whole as "12%". What is there is never "0%", and what is missing never "100%". */
export function percent(part: number, whole: number): string {
  if (!whole) return '0%';
  const share = Math.round((part / whole) * 100);
  if (!share && part) return '<1%';
  return share === 100 && part < whole ? '>99%' : `${share}%`;
}

/** "1.4 MB" style sizes (base 1024). */
export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
}
