/** One action on several elements, as one change of the text. */
import { ChangeSet } from '@codemirror/state';
import { apply, Source, type Change, type Edit } from './source';

/** What to do with an element, once it is known where it stands. */
export type Act = (source: Source, at: number) => Change | null;
/** `where` tells where a place of the text before is now, after the elements before this one were changed. */
export type ActOnOne = (source: Source, at: number, number: number, where: (at: number) => number) => Change | null;

/** For elements that may be that way already: then nothing is to be done. */
export const same = (act: Act): Act => (source, at) => act(source, at) ?? { edits: [], at };

/** Changes that come one after the other. */
export class Steps {
  private changes: ChangeSet;
  constructor(public source: Source) {
    this.changes = ChangeSet.empty(source.html.length);
  }
  readonly where = (at: number) => this.changes.mapPos(at, 1);
  /** Makes the next one. Returns where what was there before is now; `null` when it is not possible. */
  next(act: (source: Source) => Change | null): { at: number | null; moved: (at: number) => number } | null {
    const change = act(this.source);
    if (!change) return null;
    const { html } = this.source;
    const step = ChangeSet.of(change.edits, html.length, '\n');
    if (change.edits.length) this.source = new Source(apply(html, change.edits));
    this.changes = this.changes.compose(step);
    return { at: change.at, moved: (at) => step.mapPos(at, 1) };
  }
  edits(): Edit[] {
    const edits: Edit[] = [];
    this.changes.iterChanges((from, to, _from, _to, text) => edits.push({ from, to, insert: text.sliceString(0, undefined, '\n') }));
    return edits;
  }
}

/** `all`: where the elements that stood at `from` are now, without those that are gone. */
export type Several = Change & { from: number[]; all: number[] };

/** All of them are changed, or none. What stands in another one of them goes with that one. `last`: the last one comes first. */
export function several(html: string, places: number[], act: ActOnOne, last = false): Several | null {
  const source = new Source(html);
  const chosen = new Set(places);
  const own = [...chosen].sort((a, b) => a - b).filter((at) => !source.find(at)?.path.some((p) => p.at !== at && chosen.has(p.at)));
  if (!own.length) return null;
  if (last) own.reverse();
  const steps = new Steps(source);
  let all: number[] = [];
  for (const [number, place] of own.entries()) {
    const done = steps.next((s) => act(s, steps.where(place), number, steps.where));
    if (!done) return null;
    all = [...all.map(done.moved), ...(done.at === null ? [] : [done.at])];
  }
  return { edits: steps.edits(), at: all[0] ?? null, from: own, all };
}

/** Several actions on one element, all or none. */
export function chain(html: string, at: number, acts: Act[]): Change | null {
  const steps = new Steps(new Source(html));
  let now: number | null = at;
  for (const act of acts) {
    if (now === null) return null;
    const place = now;
    const done: ReturnType<Steps['next']> = steps.next((s) => act(s, place));
    if (!done) return null;
    now = done.at;
  }
  return { edits: steps.edits(), at: now };
}
