import type { Rule, Scenario, StageInOrder } from '@/api/types';
import { asks, ruleTest, ruleThen } from '@/util/scenario';

// The drawing of a scenario: its pages one below the other on the left, what their rules say beside
// them, and on the right one lane for each page that a rule leads to. All numbers are pixels.

/** Room for the boxes, and for the words beside them. */
const BOX = 340;
const WORDS = 300;
const LANES = BOX + WORDS + 16;
const LANE = 12;
/** Between two boxes. */
const GAP = 48;
/** Where a line arrives: beside the name in a box. */
const ARRIVES = 21;
/** The first rule beside a box, and how far apart they are. */
const FIRST_RULE = 50;
const RULE = 26;
const LINE = 22;

export type Way = { rule: Rule; number: number; text: string; leads: string; again: boolean; top: number };
export type Box = {
  key: string;
  kind: 'email' | 'page' | 'end';
  stage?: StageInOrder;
  title: string;
  about: string;
  lost: boolean;
  top: number;
  height: number;
  ways: Way[];
  /** Where "otherwise" stands, when rules come before it. */
  otherwise: number | null;
};
/** `rule` says which one it belongs to: the number of the page and of the rule. */
export type Line = { key: string; path: string; head: string; rule: string | null };
export type Drawing = { boxes: Box[]; lines: Line[]; width: number; height: number };

export const WORDS_AT = BOX + 14;
export const WORDS_WIDTH = WORDS - 20;
export const BOX_WIDTH = BOX;

const left = (x: number, y: number) => `M${x} ${y}l7 -4v8z`;
const down = (x: number, y: number) => `M${x} ${y}l-4 -7h8z`;

export function drawing(s: Scenario, aboutPage: (page: StageInOrder) => string): Drawing {
  const boxes: Box[] = [];
  const last = s.stages.length - 1;
  let y = 0;
  const add = (box: Omit<Box, 'top' | 'height' | 'otherwise'>) => {
    const rules = box.ways.length;
    const own = 20 + LINE * (box.about ? 2 : 1) + (box.lost ? LINE : 0);
    const height = Math.max(own, rules ? FIRST_RULE + (rules - 1) * RULE + 22 : 0);
    box.ways.forEach((w, i) => (w.top = y + FIRST_RULE + i * RULE));
    boxes.push({ ...box, top: y, height, otherwise: null });
    y += height + GAP;
  };
  add({ key: 'email', kind: 'email', title: 'Email', about: s.email ? s.email.subject || 'Without a subject' : 'There is none yet', lost: false, ways: [] });
  s.stages.forEach((stage, i) => {
    const ways = stage.rules.map((rule, number) => ({ rule, number, text: ruleTest(rule, stage), leads: ruleThen(rule, s.stages), again: rule.then.do === 'ask_again', top: 0 }));
    add({ key: stage.id, kind: 'page', stage, title: `${i + 1} ${stage.name}`, about: [asks(stage), aboutPage(stage)].filter(Boolean).join(' · ') || 'No fields', lost: !stage.reached, ways });
  });
  add({ key: 'end', kind: 'end', title: 'The end', about: s.redirect_url ? `People go to ${s.redirect_url}` : 'People stay on the last page', lost: false, ways: [] });

  const lines: Line[] = [];
  const middle = BOX / 2;
  boxes.slice(0, -1).forEach((box, i) => {
    const next = boxes[i + 1];
    // On the last page people stay, also when it has nothing to send.
    const on = box.kind === 'email' || box.stage!.leads_on || (i - 1 === last && !s.redirect_url);
    if (!on) return;
    lines.push({ key: `after ${box.key}`, path: `M${middle} ${box.top + box.height}V${next.top}`, head: down(middle, next.top), rule: null });
    if (box.ways.length) box.otherwise = box.top + box.height + (GAP - 20) / 2;
  });

  // Where each rule leads: the number of a box.
  const target = (from: number, rule: Rule) => {
    if (rule.then.do === 'finish') return s.redirect_url || from - 1 === last ? boxes.length - 1 : last + 1;
    const to = rule.then.do === 'go_to' ? rule.then.stage : null;
    return boxes.findIndex((b) => b.key === to);
  };
  const lanes = new Map<number, { from: number; to: number; x: number }>();
  const reach = (box: number, at: number) => {
    const y = boxes[box].top + ARRIVES;
    const lane = lanes.get(box) ?? { from: y, to: y, x: 0 };
    lanes.set(box, { ...lane, from: Math.min(lane.from, at), to: Math.max(lane.to, at) });
  };
  boxes.forEach((box, i) => box.ways.forEach((w) => target(i, w.rule) > 0 && !w.again && reach(target(i, w.rule), w.top)));
  // Lines to different pages never share a lane where both are drawn.
  const ends: number[] = [];
  for (const lane of [...lanes.values()].sort((a, b) => a.from - b.from)) {
    const free = ends.findIndex((end) => end + LANE < lane.from);
    const place = free < 0 ? ends.length : free;
    ends[place] = lane.to;
    lane.x = LANES + place * LANE;
  }
  boxes.forEach((box, i) =>
    box.ways.forEach((w) => {
      const [key, rule] = [`${box.key} ${w.number}`, `${box.key} ${w.number}`];
      if (w.again) {
        lines.push({ key, rule, path: `M${BOX} ${w.top - 5}h9v10h-9`, head: left(BOX, w.top + 5) });
        return;
      }
      const to = target(i, w.rule);
      if (to < 0) return; // its page is deleted
      const arrives = boxes[to].top + ARRIVES;
      lines.push({ key, rule, path: `M${BOX} ${w.top}H${lanes.get(to)!.x}V${arrives}H${BOX}`, head: left(BOX, arrives) });
    }),
  );
  return { boxes, lines, width: LANES + ends.length * LANE + 4, height: y - GAP };
}
