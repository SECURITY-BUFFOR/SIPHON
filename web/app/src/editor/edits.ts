/** Changes of a text. */
export type Edit = { from: number; to: number; insert: string };

/** The text after these edits, which are about different parts of it. */
export function apply(html: string, edits: Edit[]): string {
  let done = '';
  let from = 0;
  for (const e of [...edits].sort((a, b) => a.from - b.from)) {
    done += html.slice(from, e.from) + e.insert;
    from = e.to;
  }
  return done + html.slice(from);
}

/** The smallest edit that makes one text of the other. */
export function difference(from: number, before: string, now: string): Edit[] {
  if (before === now) return [];
  let start = 0;
  while (start < before.length && before[start] === now[start]) start++;
  let end = 0;
  while (end < Math.min(before.length, now.length) - start && before.at(-1 - end) === now.at(-1 - end)) end++;
  // Both halves of a letter that takes two places stay together.
  if (/[\ud800-\udbff]/.test(before[start - 1] ?? '')) start--;
  if (/[\udc00-\udfff]/.test(before.at(-end) ?? '') && end) end--;
  return [{ from: from + start, to: from + before.length - end, insert: now.slice(start, now.length - end) }];
}

/** An element that a change took to another place, with everything in it. */
export type Moved = { from: number; to: number; length: number };
/** Where something in one of them is now; `null` when it was in none. */
export function followed(moves: Moved[], at: number): number | null {
  const inside = moves.filter((m) => m.from <= at && at < m.from + m.length).sort((a, b) => b.from - a.from)[0];
  return inside ? inside.to + at - inside.from : null;
}
