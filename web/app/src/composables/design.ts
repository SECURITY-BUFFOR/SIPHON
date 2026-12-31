import { computed, ref, shallowRef, type Ref } from 'vue';
import type PageFrame from '@/components/PageFrame.vue';
import type { Box, Carried, Marks, OnPage, Stands } from '@/components/PageFrame.vue';
import type { Pull } from '@/composables/pull';
import { chain, same, several, Steps, type Act } from '@/editor/several';
import { apply, type Change, type Found, type New, type Source, type Spot } from '@/editor/source';
import { difference, followed, type Moved } from '@/editor/edits';
import { widthOf } from '@/editor/table';
import { withoutLook } from '@/editor/words';
import { WRITTEN, type Noun } from '@/util/element';
import { inUnit } from '@/util/units';

type How = { all?: boolean; x?: number; y?: number };

/**
 * The page in Design, and what people do on it. The page in the frame is always a little older than
 * the text: whatever the frame says about a place is told in places of the text as it is now.
 */
export function useDesign(to: {
  html: Ref<string>;
  /** The text as it is now, read. */
  source: () => Source;
  /** The selected elements. */
  chosen: Ref<Found[]>;
  noun: Noun;
  select: (places: number[]) => void;
  change: (change: Change & { from?: number[]; all?: number[] }, places: number[]) => void;
  refuse: (why?: string) => void;
  /** Whoever types in a field beside the page is done with it. */
  leaveField: () => void;
  /** Nobody can type in it on the page. */
  noText: () => void;
}) {
  const frame = ref<InstanceType<typeof PageFrame> | null>(null);
  /** The page as the server made it for Design, and the text it was made of. */
  const page = shallowRef<string | null>(null);
  const shownText = ref<string | null>(null);
  type Move<T = number> = (at: number) => T;
  /** What happened to the text since then. */
  let moves: Move[] = [];
  const now = (at: number) => moves.reduce((place, move) => move(place), at);
  let watched: Move[] = [];
  /** Places that somebody needs again later. */
  const held = new Set<{ where: Move; gone: Move<boolean> }[]>();
  /** Tells where places of the text are, however it changes from now on. */
  function hold() {
    const own: { where: Move; gone: Move<boolean> }[] = [];
    held.add(own);
    const now = (at: number) => own.reduce((place, move) => move.where(place), at);
    /** Whether the element that stood there was taken away. */
    const gone = (at: number) => own.some((move) => move.gone(at) || ((at = move.where(at)), false));
    return { now, gone, end: () => void held.delete(own) };
  }
  /** Does something that may change the text. Returns where the places before it are then. */
  function after(work: () => void): Move {
    const own: Move[] = (watched = []);
    work();
    watched = [];
    return (at) => own.reduce((place, move) => move(place), at);
  }
  /** The page is somebody else's: what its frame says is checked before it is used. */
  const isPlace = (at: unknown): at is number => Number.isInteger(at) && (at as number) >= 0 && (at as number) <= (shownText.value?.length ?? -1);
  const isSpot = ({ into, before, beside }: Spot) => [into, before, beside].every((at) => at == null || isPlace(at));
  const isTyped = ({ at, parts, href }: OnPage) => isPlace(at) && Array.isArray(parts) && parts.every(Array.isArray) && (href == null || typeof href === 'string');
  const here = ({ into, before, beside }: Spot): Spot => ({ into: into === null ? null : now(into), before: before === null ? null : now(before), ...(beside === undefined ? {} : { beside: now(beside) }) });

  /** Until the changed page is there, the same ones stay selected on it. */
  const pick = computed<number[]>((before) => (shownText.value === to.html.value ? to.chosen.value.map((f) => f.at) : (before ?? [])));
  const box = shallowRef<Box | null>(null);
  const marks = shallowRef<Marks | null>(null);
  /** Where the selected element is on its page of paper. */
  const lastStands = shallowRef<Stands | null>(null);
  // What the frame told may be about the one that was selected before.
  const stands = computed(() => (lastStands.value && to.chosen.value[0]?.at === now(lastStands.value.at) ? lastStands.value : null));

  // ---- typing on the page ----

  /** Somebody types on the page. */
  const writes = ref(false);
  /** What was typed there and is not in the text yet. */
  const onPage = shallowRef<OnPage | null>(null);
  /** Something is dragged on the page. */
  let dragged = false;
  /** A newer page that waits until neither goes on. */
  let waiting: [string, string] | null = null;
  /** Where typing begins as soon as the page is there. */
  let next: { at: number; how: How; text: string } | null = null;
  /** The page in the frame is not as it came: somebody typed in it. */
  let typedIn = false;

  function show(seen: string, text: string) {
    if (writes.value || dragged) {
      waiting = [seen, text];
      return;
    }
    waiting = null;
    const same = page.value === seen;
    [page.value, shownText.value] = [seen, text];
    if (same) settle();
    [moves, typedIn] = [[], false];
    // The frame has it by then.
    if (next) setTimeout(goOn);
  }
  /** The text is the shown one again, after an Undo for example. No other page comes to show that. */
  function settle() {
    if (shownText.value !== to.html.value) return;
    moves = [];
    if (!typedIn || writes.value) return;
    typedIn = false;
    frame.value?.again();
  }
  function free() {
    const [seen, text] = waiting ?? [];
    waiting = null;
    if (seen !== undefined && text === to.html.value) show(seen, text);
    else settle();
  }

  /** The shown text, read: what the page says is about that one. */
  let shown: Source | null = null;
  function readShown(text: string): Source {
    if (text === to.html.value) return to.source();
    if (shown?.html !== text) shown = to.source().with(text);
    return shown;
  }
  /** The whole text with what was typed on the page. `at`: the element, or the last one that it became. */
  function withTyped({ at, parts, href }: OnPage): { text: string; at: number; plain: boolean } | null {
    const before = shownText.value;
    if (before === null) return null;
    const source = readShown(before);
    const all = source.type(at, parts);
    // The words count more than how they look.
    const change = all ?? source.type(at, withoutLook(parts));
    if (!change) return null;
    const text = apply(before, change.edits);
    const link = href === undefined ? null : to.source().with(text).setAttribute(at, 'href', href);
    return { text: link ? apply(text, link.edits) : text, at: change.at ?? at, plain: !all };
  }
  /** Puts what was typed on the page into the text. `goes`: somebody goes on typing. */
  function take(goes = false) {
    const typed = onPage.value;
    const goesOn = goes && writes.value;
    onPage.value = null;
    if (writes.value) frame.value?.send(goesOn ? { taken: true } : { stop: true });
    writes.value = goesOn;
    if (!goesOn) marks.value = null;
    if (typed) {
      const now = withTyped(typed);
      if (!now) {
        // It is still there for whoever goes on, and not saved.
        if (goesOn) onPage.value = typed;
        to.refuse('This text cannot be changed on the page. Change it in Code.');
      } else {
        const edits = difference(0, to.html.value, now.text);
        if (edits.length) to.change({ edits, at: now.at }, [now.at]);
        if (now.plain) to.refuse('The words are changed, but they cannot look like that here.');
      }
    }
    free();
  }
  function goOn() {
    if (!next || next.text !== shownText.value) return;
    const { at, how, text } = next;
    next = null;
    if (text === to.html.value) begin(at, how);
  }
  /** Begins to type in the element. */
  function begin(at: number, how: How = {}) {
    if (shownText.value !== to.html.value) {
      next = { at, how, text: to.html.value };
      return;
    }
    const typed = to.source().begins(at);
    if (!typed) return to.noText();
    if (to.chosen.value.length !== 1 || to.chosen.value[0].at !== typed.at) to.select([typed.at]);
    writes.value = true;
    frame.value?.send({ type: { ...typed, ...how } });
  }

  // ---- what the frame tells ----

  /** Before something else is done. Returns where the places of the text before are then. */
  const leaveAll = () =>
    after(() => {
      next = null;
      to.leaveField();
      take();
    });
  function selectAt(place: number, add: boolean) {
    const others = to.chosen.value.map((f) => f.at).filter((x) => x !== place);
    if (!add) to.select([place]);
    else if (others.length < to.chosen.value.length && others.length) to.select(others);
    else to.select([place, ...others]);
  }
  /** Selects an element by its place in the text. */
  function choose(at: number, add = false) {
    selectAt(leaveAll()(at), add);
  }
  /** Selects one more. When it is selected already, the way goes back and the last one is not any more. */
  function extend(at: number) {
    const place = leaveAll()(at);
    const [main, ...others] = to.chosen.value.map((f) => f.at);
    if (others.includes(place)) to.select([place, ...others.filter((x) => x !== place)]);
    else to.select([place, ...(main === undefined || main === place ? [] : [main]), ...others]);
  }

  const heard = {
    picked(at: number, add: boolean) {
      if (!isPlace(at)) return;
      leaveAll();
      selectAt(now(at), add);
    },
    type(at: number, x: number, y: number) {
      if (!isPlace(at)) return;
      take();
      begin(now(at), { x, y });
    },
    typing(typed: OnPage) {
      if (!writes.value || !isTyped(typed)) return;
      typedIn = true;
      onPage.value = typed;
    },
    writes(on: boolean) {
      if (!on) take();
    },
    marks: (said: Marks) => (marks.value = said),
    box: (where: Box | null) => (box.value = where),
    stands: (where: Stands | null) => (lastStands.value = where),
    busy(on: boolean) {
      dragged = on;
      if (on) return;
      block = null;
      free();
    },
    drop,
    sized(at: number, size: { width?: number; height?: number }) {
      if (!isPlace(at)) return;
      const place = now(at);
      const found = to.source().find(place);
      if (!found) return;
      const picture = found.tag === 'img';
      if (to.noun === 'attachment') return onPaper(place, found, size);
      const pixels = (n: unknown) => (typeof n === 'number' && n >= 1 && n < 10_000 ? { value: String(Math.round(n)), size: `${Math.round(n)}px` } : null);
      const [width, height] = [pixels(size.width), pixels(size.height)];
      const styles = {
        ...(width ? { width: width.size, 'max-width': '100%' } : {}),
        ...(picture ? { height: 'auto' } : height ? { height: height.size } : {}),
      };
      const acts: Act[] = [(s, x) => s.setStyles(x, styles)];
      // Mail programs that are old look at these. Without a height, a picture keeps its shape.
      if (width && ('width' in found.attributes || (to.noun === 'email' && picture))) acts.push(same((s, x) => s.setAttribute(x, 'width', width.value)));
      if ('height' in found.attributes) acts.push(same((s, x) => s.setAttribute(x, 'height', picture ? null : (height?.value ?? found.attributes.height))));
      const change = chain(to.source(), place, acts);
      if (change?.edits.length) to.change(change, [place]);
    },
    moved: carried,
  };
  /** The same for something on paper. */
  function onPaper(place: number, { tag, attributes }: Found, size: { width?: number; height?: number }) {
    const isCell = tag === 'td' || tag === 'th';
    const at = isCell ? widthOf(to.source(), place) : place;
    const long = (n: unknown) => (typeof n === 'number' && n >= 1 && n < 10_000 ? `${inUnit(n, 'mm')}mm` : null);
    const [width, height] = [long(size.width), long(size.height)];
    const styles = { ...(width ? { width } : {}), ...(tag === 'img' ? { height: null } : height && !isCell ? { height } : {}) };
    const acts: Act[] = [(s, x) => s.setStyles(x, styles)];
    if (tag === 'img') for (const name of ['width', 'height']) if (name in attributes) acts.push((s, x) => s.setAttribute(x, name, null));
    const change = chain(to.source(), at, acts);
    if (change?.edits.length) to.change(change, [isCell && change.at !== null && at < place ? place + change.edits.reduce((sum, e) => sum + e.insert.length - (e.to - e.from), 0) : place]);
  }
  /** Something free was moved, perhaps to another page. */
  function carried({ into, all }: Carried) {
    if (!isPlace(into) || !all.length || !all.every((x) => isPlace(x.at))) return;
    typedIn = true;
    const page = now(into);
    const steps = new Steps(to.source());
    let places: number[] = [];
    const next = (act: Act, at: number) => {
      const done = steps.next((s) => act(s, at));
      if (done) places = places.map(done.moved);
      return done?.at ?? null;
    };
    const from = all.map((x) => now(x.at));
    for (const [i, { left, top }] of all.entries()) {
      const isThere = to.source().find(from[i])?.path.some((p) => p.at === page);
      let at = next((s, x) => s.setStyles(x, { left: `${left}mm`, top: `${top}mm` }), steps.where(from[i]));
      if (at !== null && !isThere) at = next((s, x) => s.moveTo(x, { into: steps.where(page), before: null }), at);
      if (at === null) {
        to.refuse('It cannot stand there.');
        return settle();
      }
      places.push(at);
    }
    const edits = steps.edits();
    if (edits.length) to.change({ edits, at: places[0], from, all: places }, places);
    else settle();
  }

  // ---- to another place ----

  /** A block that is on its way to the page, or what to do with the place where it is let go of. */
  type Pulled = New | ((spot: Spot) => void);
  let block: Pulled | null = null;
  function drop(places: number[], spot: Spot) {
    if (!isSpot(spot) || !places.every(isPlace)) return;
    const what = block;
    if (typeof what === 'function' && !places.length) return what(here(spot));
    if (what && typeof what !== 'function' && !places.length) return void put(to.source().insertAt(here(spot), what), what);
    move(places.map(now), here(spot));
  }
  function move(places: number[], spot: Spot) {
    const change = several(to.source(), places, (s, at, _, where) =>
      s.moveTo(at, { into: spot.into === null ? null : where(spot.into), before: spot.before === null ? null : where(spot.before), ...(spot.beside === undefined ? {} : { beside: where(spot.beside) }) }),
    );
    if (!change) to.refuse('It cannot stand there.');
    else if (change.edits.length) to.change(change, change.all);
  }
  function put(change: Change | null, what: New) {
    if (!change || change.at === null) return to.refuse('It cannot stand there.');
    to.change(change, [change.at]);
    if (WRITTEN.includes(what)) begin(change.at, { all: true });
  }
  /** Adds a block behind the selected element. */
  function insert(what: New) {
    leaveAll();
    put(to.source().insert(to.chosen.value[0]?.at ?? -1, what), what);
  }
  /** Pulls the selected elements, or a new block of this kind, from beside the page. */
  function pull(what?: Pulled, tag = what === 'sheet' ? 'section' : 'div'): Pull {
    const tell = (x: number, y: number, done: boolean) => {
      const at = what ? undefined : pick.value;
      frame.value?.send({ over: { ...frame.value.onPage(x, y), ...(at ? { at: [...at] } : { tag }), done } });
    };
    return {
      over: (x, y) => {
        if (!dragged) leaveAll();
        dragged = true;
        tell(x, y, false);
      },
      drop: (x, y) => {
        block = what ?? null;
        // The page answers where that is.
        tell(x, y, true);
      },
      off: () => {
        frame.value?.send({ over: null });
        dragged = false;
        free();
      },
    };
  }

  return {
    frame, page, shownText, pick, box, marks, stands, writes, onPage, heard, show, take, choose, extend, insert, pull, hold, leaveAll,
    type: (at: number) => begin(leaveAll()(at)),
    /** Somebody is about to type, as soon as the page is there. */
    waits: () => next !== null,
    /** Moves elements by their places in the text. */
    move(places: number[], { into, before, beside }: Spot) {
      const at = leaveAll();
      move(places.map(at), { into: into === null ? null : at(into), before: before === null ? null : at(before), ...(beside === undefined ? {} : { beside: at(beside) }) });
    },
    /** A click beside the frame that is meant for the page. */
    click: (e: MouseEvent) => frame.value?.send({ click: { ...frame.value.onPage(e.clientX, e.clientY), add: e.shiftKey || e.ctrlKey || e.metaKey } }),
    /** The text changed: tells where a place in the text before is now. */
    moved(where: Move, gone: Move<boolean>, elements: Moved[]) {
      moves.push(where);
      watched.push(where);
      // An element that was moved is taken out of the text and put into it again.
      const now = { where: (at: number) => (gone(at) ? (followed(elements, at) ?? where(at)) : where(at)), gone: (at: number) => gone(at) && followed(elements, at) === null };
      for (const own of held) own.push(now);
      settle();
    },
    /** Nobody looks at it any more. */
    leave() {
      take();
      [box.value, next, waiting, typedIn] = [null, null, null, false];
    },
  };
}
