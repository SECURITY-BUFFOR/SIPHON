import { ref, watch, type Ref } from 'vue';
import { api } from '@/api/client';
import type { OwnBlock, StageFile } from '@/api/types';
import type { useDesign } from '@/composables/design';
import type { Pull } from '@/composables/pull';
import { kept, used, type Goal } from '@/editor/kept';
import type { Files, Restyled } from '@/editor/sheets';
import type { Found, Source, Spot } from '@/editor/source';
import { useToastStore } from '@/stores/toast';
import type { Noun } from '@/util/element';

/** Fields in which somebody types, and questions that somebody answers. */
const TYPING = 'input:not([type=checkbox], [type=radio], [type=range], [type=color], [inputmode=none], [readonly]), textarea';
const QUESTION = '.v-overlay--active [role="dialog"]';
const LOOK_AGAIN = 200;
/** So many elements behind a place are remembered, in case that the first ones go. */
const BEHIND = 50;

/** What the server calls them. */
export const KIND: Record<Noun, string> = { page: 'page', email: 'email', attachment: 'file' };

/** Blocks that somebody keeps: those of the company and those of the library. */
export function useBlocks(to: {
  scenarioUrl: string;
  /** The page, or the email. */
  url: string;
  noun: Noun;
  html: Ref<string>;
  /** The text as it is now, read. */
  source: () => Source;
  chosen: Ref<Found[]>;
  canChange: Ref<boolean>;
  /** Somebody works in the text itself. */
  inCode: () => boolean;
  design: ReturnType<typeof useDesign>;
  /** The texts of all files with styles that the page needs, as they are now. `whole`: it fails when one is missing. */
  styles: (whole?: boolean) => Promise<Files>;
  /** Brings what is selected up to date. */
  select: () => void;
  /** Without places, the cursors stay where they are in the text. */
  change: (change: Restyled, places?: number[]) => void;
  files: (files: StageFile[]) => void;
}) {
  const toast = useToastStore();
  const { design } = to;
  type Held = ReturnType<typeof design.hold>;
  const list = ref<OwnBlock[]>([]);
  /** Those that are on their way to the page. */
  const coming = ref<string[]>([]);
  let gone = false;

  async function load() {
    try {
      list.value = await api<OwnBlock[]>('GET', `${to.scenarioUrl}/blocks?for=${KIND[to.noun]}`);
    } catch (e) {
      toast.error(e);
    }
  }
  watch(to.canChange, (can) => (can ? void load() : (list.value = [])), { immediate: true });

  const busy = () => design.writes.value || !!document.activeElement?.matches(TYPING) || !!document.querySelector(QUESTION);
  /** Whoever types goes on until they are done with it. */
  async function quiet() {
    while (!gone && busy()) await new Promise((done) => setTimeout(done, LOOK_AGAIN));
  }
  const places = () => to.chosen.value.map((f) => f.at);

  /** `selected`: what was selected when somebody asked for it. `behind`: what stands behind its place. */
  type Order = { block: OwnBlock; goal: Goal; held: Held; selected: number[]; behind: number[] };
  const orders: Order[] = [];
  /** Where it goes by now. `null`: that place is gone. */
  function goalOf({ goal, held, behind }: Order): Goal | null {
    const isGone = (at?: number | null) => at != null && at >= 0 && held.gone(at);
    const now = (at: number | null) => (at === null || at < 0 ? at : held.now(at));
    if ('after' in goal) return isGone(goal.after) ? null : { after: now(goal.after)! };
    const { into, beside } = goal.spot;
    if (isGone(into) || isGone(beside)) return null;
    const before = behind.find((at) => !isGone(at)) ?? null;
    return { spot: { into: now(into), before: now(before), ...(beside === undefined ? {} : { beside: held.now(beside) }) } };
  }
  /** Copies its pictures to the page and puts it there, wherever that place is by then. */
  async function bring(order: Order) {
    const { block } = order;
    const { html, files } = await api<{ html: string; files: StageFile[] }>('POST', `${to.url}/blocks/${block.id}/use`, {});
    if (gone) return;
    to.files(files);
    let styles: Files;
    do {
      await quiet();
      styles = await to.styles();
      if (gone) return;
    } while (busy());
    to.select();
    const goal = goalOf(order);
    const done = goal && used(to.source(), styles, html, goal, to.noun !== 'page');
    if (!done) return toast.push(goal && 'after' in goal ? 'This block cannot stand behind what is selected. Select something else, or drag it to its place.' : 'It cannot stand there.');
    const next = orders.filter((o) => {
      const other = o === order ? null : goalOf(o);
      return other && 'after' in other && 'after' in goal && other.after === goal.after;
    });
    const same = places().join() === order.selected.map(order.held.now).join();
    const moved = (place: number) => place + done.edits.filter((e) => e.to <= place).reduce((sum, e) => sum + e.insert.length - (e.to - e.from), 0);
    // Somebody who went on with something else keeps that.
    if (to.inCode()) to.change(done);
    else to.change(done, same ? done.all : places().map(moved));
    // Those that somebody clicked after this one come behind it.
    for (const o of next) {
      o.held.end();
      Object.assign(o, { goal: { after: done.at! }, held: design.hold(), selected: same ? done.all : [] });
    }
  }
  let last: Promise<void> = Promise.resolve();
  function put(block: OwnBlock, goal: Goal) {
    const behind: number[] = [];
    let at = 'spot' in goal ? goal.spot.before : null;
    for (; at !== null && behind.length < BEHIND; at = to.source().find(at)?.after ?? null) behind.push(at);
    const order: Order = { block, goal, held: design.hold(), selected: places(), behind };
    orders.push(order);
    coming.value = [...coming.value, block.id];
    // One after the other, in the order in which somebody asked for them.
    last = last.then(() => bring(order)).catch((e) => {
      if (!gone) toast.error(e);
    }).finally(() => {
      order.held.end();
      orders.splice(orders.indexOf(order), 1);
      coming.value = coming.value.filter((id, i, all) => i !== all.indexOf(block.id));
    });
  }

  /** What becomes a block as soon as it has a name. */
  let marked: { at: number; held: Held } | null = null;
  function unmark() {
    marked?.held.end();
    marked = null;
  }
  return {
    list, coming, load, unmark,
    /** Puts it behind what is selected. */
    use(block: OwnBlock) {
      design.leaveAll();
      to.select();
      put(block, { after: places()[0] ?? -1 });
    },
    pull: (block: OwnBlock): Pull => design.pull((spot: Spot) => put(block, { spot }), block.tag),
    /** Remembers the selected element until somebody gave it a name. */
    mark() {
      unmark();
      const [at] = places();
      if (at !== undefined) marked = { at, held: design.hold() };
    },
    /** That element as a block. */
    async take(): Promise<ReturnType<typeof kept>> {
      const styles = await to.styles(true);
      if (!marked || marked.held.gone(marked.at)) return null;
      const at = marked.held.now(marked.at);
      if (to.noun !== 'attachment') return kept(to.html.value, styles, at);
      // There, everything says itself how it looks.
      const html = to.source().textOf(at);
      return html === null ? null : { html, lost: [] };
    },
    leave: () => void (gone = true),
  };
}
