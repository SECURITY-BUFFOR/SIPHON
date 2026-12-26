import type { Pace } from '@/api/types';

/** What people did, in the order in which it is shown everywhere. */
export type Key = 'clicked' | 'password' | 'reported';
/** `name` stands in the legend, `end` at the end of a line, and `did` behind a number. */
export const KINDS: Record<Key, { name: string; end: string; did: string; light: string }> = {
  clicked: { name: 'Clicked', end: 'Clicked', did: 'clicked', light: '#767676' },
  password: { name: 'Gave a password', end: 'Password', did: 'gave a password', light: '#6a3fc4' },
  reported: { name: 'Reported', end: 'Reported', did: 'reported', light: '#00805c' },
};
export const KEYS = Object.keys(KINDS) as Key[];

export type Tick = { at: number; text: string };
/** What stands below a chart. Places are between 0, the left end, and 1. */
export type Axis = {
  points: number[];
  /** One set after the other, until one has room. In the last one ticks can be left out. */
  ticks: Tick[][];
  /** What a point is, for people. */
  say: (point: number) => string;
};
export type Lines = Record<Key, number[]>;

const FONT = '"IBM Plex Sans", system-ui, sans-serif';
export const SMALL = `13px ${FONT}`;
export const STRONG = `600 13px ${FONT}`;
export const TITLE = `600 17px ${FONT}`;

let pen: CanvasRenderingContext2D | null = null;
export function wide(text: string, font = SMALL): number {
  pen ??= document.createElement('canvas').getContext('2d');
  if (!pen) return text.length * 8;
  pen.font = font;
  return pen.measureText(text).width;
}

/** Whole numbers from 0 up to `top` or a little more, not more than five or six. */
export function scale(top: number): number[] {
  let step = 1;
  for (let power = 1; top / step > 4; power *= 10) step = [1, 2, 5].map((n) => n * power).find((s) => top / s <= 4) ?? step;
  return Array.from({ length: Math.max(1, Math.ceil(top / step)) + 1 }, (_, i) => i * step);
}

/** The same places in the same order, but none closer than `gap` to another one, and none below `bottom`. */
export function apart(places: number[], gap: number, bottom: number): number[] {
  const order = places.map((at, i) => ({ at, i })).sort((a, b) => a.at - b.at || a.i - b.i);
  for (let n = 1; n < order.length; n++) order[n].at = Math.max(order[n].at, order[n - 1].at + gap);
  let limit = bottom;
  for (const place of order.reverse()) {
    place.at = Math.min(place.at, limit);
    limit = place.at - gap;
  }
  const found: number[] = [];
  for (const { at, i } of order) found[i] = at;
  return found;
}

export type Drawing = {
  width: number;
  height: number;
  left: number;
  right: number;
  top: number;
  bottom: number;
  xs: number[];
  y: (value: number) => number;
  levels: { y: number; text: string }[];
  ticks: { x: number; text: string }[];
  lines: { key: Key; path: string; x: number; y: number; label: { x: number; y: number }; value: string; name: string }[];
};

export const number = (n: number) => n.toLocaleString('en');
const GAP = 14;

/** Where everything is in a chart of this size. */
export function draw(width: number, height: number, axis: Axis, lines: Lines): Drawing {
  const levels = scale(Math.max(...KEYS.map((key) => lines[key][lines[key].length - 1] ?? 0), 1));
  const ends = KEYS.map((key) => ({ key, value: number(lines[key][lines[key].length - 1] ?? 0), name: KINDS[key].end }));
  const left = Math.ceil(Math.max(...levels.map((level) => wide(number(level))))) + 10;
  const right = width - Math.ceil(Math.max(...ends.map((e) => wide(`${e.value} `, STRONG) + wide(e.name)))) - 18;
  const [top, bottom] = [10, height - 28];
  const x = (at: number) => left + (right - left) * at;
  const y = (value: number) => bottom - ((bottom - top) * value) / levels[levels.length - 1];
  const labels = apart(ends.map(({ key }) => y(lines[key][lines[key].length - 1] ?? 0)), 18, bottom);

  /** The middle of a text that stays inside. */
  const place = ({ at, text }: Tick) => ({ x: Math.min(Math.max(x(at), wide(text) / 2), width - wide(text) / 2), text });
  const free = (a: { x: number; text: string }, b: { x: number; text: string }) => b.x - a.x >= (wide(a.text) + wide(b.text)) / 2 + GAP;
  const sets = axis.ticks.map((set) => set.map(place));
  let ticks = sets.find((set) => set.length <= 9 && set.every((tick, i) => !i || free(set[i - 1], tick)));
  if (!ticks) {
    ticks = [];
    for (const tick of sets[sets.length - 1] ?? []) if (!ticks.length || free(ticks[ticks.length - 1], tick)) ticks.push(tick);
  }
  return {
    width, height, left, right, top, bottom, ticks, y,
    xs: axis.points.map(x),
    levels: levels.map((level) => ({ y: y(level), text: number(level) })),
    lines: ends.map(({ key, value, name }, i) => ({
      key, value, name,
      path: `M${axis.points.map((at, n) => `${x(at).toFixed(1)},${y(lines[key][n] ?? 0).toFixed(1)}`).join('L')}`,
      x: right,
      y: y(lines[key][lines[key].length - 1] ?? 0),
      label: { x: right + 14, y: labels[i] },
    })),
  };
}

// ---- times ----

const some = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;
/** "45 seconds", "1 min 30 s", "22 minutes", "3 h 10 min", "2 days 4 h": what matters, and not more. */
export function span(seconds: number): string {
  const parts = (big: number, one: string, short: string, small: number, rest: string) => {
    const [whole, more] = [Math.floor(seconds / big), Math.floor((seconds % big) / small)];
    return more ? `${whole} ${short} ${more} ${rest}` : some(whole, one);
  };
  if (seconds < 60) return some(seconds, 'second');
  if (seconds < 600) return parts(60, 'minute', 'min', 1, 's');
  if (seconds < 3600) return some(Math.floor(seconds / 60), 'minute');
  if (seconds < 86_400) return parts(3600, 'hour', 'h', 60, 'min');
  return parts(86_400, 'day', seconds < 172_800 ? 'day' : 'days', 3600, 'h');
}

const AFTER = [[60, '1 min'], [300, '5 min'], [900, '15 min'], [3600, '1 hour'], [14_400, '4 hours'], [86_400, '1 day'], [604_800, '1 week'], [2_592_000, '30 days'], [31_536_000, '1 year']] as const;

/** The first minutes get as much room as the days after them. */
export function afterEmail(seconds: number[]): Axis {
  const [first, last] = [seconds[0], seconds[seconds.length - 1]];
  const at = (s: number) => Math.log(s / first) / Math.log(last / first);
  return {
    points: seconds.map(at),
    ticks: [AFTER.filter(([s]) => s <= last).map(([s, text]) => ({ at: at(s), text }))],
    say: (i) => `${span(seconds[i])} after the email`,
  };
}

/** The days of a campaign, where the client is. */
export function byDays(days: NonNullable<Pace['days']>, zone: string): Axis {
  const format = new Intl.DateTimeFormat('en-GB', { timeZone: zone, day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  const last = days.clicked.length - 1;
  // Steps are always of the same length, but not every day is: around midnight counts as midnight.
  const whole = days.step >= 86_400;
  const all = days.clicked.map((_, i) => {
    const time = Date.parse(days.from) + (i * days.step + (whole ? 7200 : 0)) * 1000;
    const part = Object.fromEntries(format.formatToParts(time).map((p) => [p.type, p.value]));
    return { at: i / last, day: `${part.day} ${part.month}`, time: `${part.hour}:${part.minute}`, minutes: Number(part.hour) * 60 + Number(part.minute) };
  });
  const starts = all.filter((p, i) => !i || p.day !== all[i - 1].day).map((p) => ({ at: p.at, text: p.day }));
  const hours = [15, 30, 60, 120, 180, 360, 720].map((step) =>
    all.filter((p) => p.minutes % step === 0).map((p, i) => ({ at: p.at, text: i && p.minutes ? p.time : p.minutes ? `${p.day}, ${p.time}` : p.day })),
  );
  // The first day can be so short that there is no room for its name.
  const later = starts.length > 2 ? [starts.slice(1)] : [];
  const every = [2, 3, 7, 14, 28, 56].map((n) => starts.filter((_, i) => i % n === 0));
  return {
    points: all.map((p) => p.at),
    ticks: [...(last * days.step <= 172_800 ? hours : []), starts, ...later, ...every].filter((set) => set.length > 1),
    say: (i) => (whole ? all[i].day : `${all[i].day}, ${all[i].time}`),
  };
}
