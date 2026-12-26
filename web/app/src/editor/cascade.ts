/** Which rules count for an element: asked of a document that nobody sees, that loads nothing and runs nothing. */
import { folderOf, moveAddresses } from './addresses';
import { alike, heavier, split, stateOf, weight, withState, type State } from './selectors';
import { onPhones, shows, sheetsOf, SMALL, targets, WIDE, type Files, type Scope, type Sheet, type Target, type When } from './sheets';
import { covers, inline, type Declaration, type Rule, type Without } from './styles';
import type { Found, Source } from './source';

type Part = { base: string; state: State | null; weight: [number, number, number] };
const parted = new WeakMap<Rule, Part[]>();
function partsOf(rule: Rule): Part[] {
  let parts = parted.get(rule);
  if (!parts) parted.set(rule, (parts = split(rule.selector).map((s) => ({ ...stateOf(s), weight: weight(s) }))));
  return parts;
}

// ---- values as a browser reads them ----

const COMPANY = /\{\{\s*company\.colour\s*\}\}/g;
/** Stands for the company's colour where a browser has to read a value. */
const STAND_IN = 'rgb(1, 35, 69)';
const written = (value: string) => value.replaceAll(STAND_IN, '{{company.colour}}');
const readable = (value: string) => value.replace(COMPANY, STAND_IN).replace(/\{\{[^{}]*\}\}/g, 'x');
type Said = Pick<Declaration, 'name' | 'value' | 'important'>;
const expanded = new Map<string, [string, string][]>();
/** What a declaration says about each thing: `padding: 1px 2px` is one about four sides. */
export function expand({ name, value }: Pick<Said, 'name' | 'value'>): [string, string][] {
  const key = `${name}:${value}`;
  let list = expanded.get(key);
  if (!list) {
    if (expanded.size > 20_000) expanded.clear();
    const { style } = document.createElement('i');
    style.setProperty(name, readable(value));
    list = [...style].map((long) => [long, written(style.getPropertyValue(long))]);
    expanded.set(key, list);
  }
  return list;
}
/** Declarations that come one after the other, as one style. */
export function together(list: Said[]): CSSStyleDeclaration {
  const { style } = document.createElement('i');
  for (const { name, value, important } of list) if (important || !style.getPropertyPriority(name)) style.setProperty(name, readable(value), important ? 'important' : '');
  return style;
}
/** `revert` stands where a block of one's own keeps the page out: nothing is said there. */
export const valueIn = (style: CSSStyleDeclaration, property: string) => written(style.getPropertyValue(property)).replace(/^revert$/, '');

/** What `background: red` sets back, and `font: 14px Arial`: said again, it would only be noise. */
const BESIDE: Record<string, string[]> = {
  'border-image': ['none', 'initial'], 'background-image': ['none', 'initial'], 'background-position': ['0% 0%', 'initial'], 'background-position-x': ['0%', 'initial'], 'background-position-y': ['0%', 'initial'], 'background-size': ['auto', 'initial'],
  'background-repeat': ['repeat', 'initial'], 'background-attachment': ['scroll', 'initial'], 'background-origin': ['padding-box', 'initial'], 'background-clip': ['border-box', 'initial'], 'background-color': ['transparent', 'rgba(0, 0, 0, 0)', 'initial'],
};
const OF_FONT = /^font-(variant|size-adjust|language-override|kerning|optical-sizing|feature-settings|variation-settings|stretch)/;
const hex = (value: string) => value.replace(/\brgb\((\d+), (\d+), (\d+)\)/g, (_, ...n: string[]) => `#${n.slice(0, 3).map((x) => Number(x).toString(16).padStart(2, '0')).join('')}`);
/** What a value for several things says without some of them. */
export const without: Without = (name, value, gone) => {
  const { style } = document.createElement('i');
  style.setProperty(name, readable(value));
  if (!style.length || [...style].some((long) => !style.getPropertyValue(long))) return null;
  for (const one of gone) style.removeProperty(one);
  const rest = inline(style.cssText).filter((d) => !BESIDE[d.name]?.includes(d.value) && !OF_FONT.test(d.name));
  return Object.fromEntries(rest.map((d) => [d.name, hex(written(d.value))]));
};

// ---- which one counts ----

/** `inside`: the element itself says so. `order`: where the rule stands among all of them. */
export type Rank = { important: boolean; inside: boolean; layered: boolean; weight: number[]; order: number };
/** Less than zero when the old one counts more. */
export const more = (now: Rank, old: Rank) =>
  Number(now.important) - Number(old.important) || Number(now.inside) - Number(old.inside) || (now.important ? 1 : -1) * (Number(now.layered) - Number(old.layered)) || heavier(now.weight, old.weight) || now.order - old.order;

/** `by`: the rule; `null` when the element itself says so. `whole`: a value for several things that only the finished page can tell apart, such as `border: var(--line)`. */
export type Winner = { value: string; whole: { name: string; value: string } | null; by: Target | null; state: State; important: boolean };
/** What they say, as declarations. */
export function declared(winners: Iterable<[string, Winner]>): Said[] {
  const all = [...winners];
  const wholes = new Map(all.flatMap(([, { whole }]) => (whole ? [[whole.name, { ...whole, important: false }] as const] : [])));
  return [...wholes.values(), ...all.filter(([, w]) => !w.whole).map(([name, { value }]) => ({ name, value, important: false }))];
}
/** `rule`: one that is there, and not a class or a kind of elements. */
export type Kind = { scope: Scope; count: number; rule: boolean };
type Matched = { target: Target; parts: Part[]; order: number };
const LOOK = /^\.?look-\d+$/;
/** Nobody reads longer lists. */
const MOST = 20;

export class Looks {
  private doc: Document | null = null;
  private readonly sheets: Sheet[];
  private readonly targets: Target[];
  private readonly matched = new Map<number, Matched[]>();
  constructor(private readonly source: Source, files: Files) {
    this.sheets = sheetsOf(source, files).sheets;
    this.targets = this.sheets.flatMap((sheet) => sheet.rules.map((rule) => ({ sheet, rule })));
  }
  private read(): Document {
    return (this.doc ??= new DOMParser().parseFromString(this.source.marked(), 'text/html'));
  }
  count(selector: string): number {
    try {
      return this.read().querySelectorAll(selector).length;
    } catch {
      return 0;
    }
  }
  private styleOf = (at: number) => inline(this.source.find(at)?.attributes.style ?? '');
  /** Every rule that is about this element in some state. */
  private about(at: number): Matched[] {
    const known = this.matched.get(at);
    if (known) return known;
    const e = this.read().querySelector(`[data-look-at="${at}"]`);
    const is = ({ base, state }: Part) => {
      try {
        return state !== null && !!e?.matches(base);
      } catch {
        // No browser knows this selector.
        return false;
      }
    };
    const list = this.targets.map((target, order) => ({ target, parts: partsOf(target.rule).filter(is), order })).filter((m) => m.parts.length);
    this.matched.set(at, list);
    return list;
  }

  /** What counts for the element in this state, for each thing that is said about it. */
  winners(at: number, { state, phone }: When): Map<string, Winner> {
    const width = phone ? SMALL : WIDE;
    const ranks = new Map<string, Rank>();
    const winners = new Map<string, Winner>();
    const say = (list: Declaration[], rank: Omit<Rank, 'important'>, by: Target | null, state: State, folder: string) => {
      for (const d of list) {
        for (const [name, value] of expand(d)) {
          const now = { ...rank, important: d.important };
          const old = ranks.get(name);
          if (old && more(now, old) < 0) continue;
          ranks.set(name, now);
          const whole = value ? null : { name: d.name, value: moveAddresses(d.value, folder, '') };
          winners.set(name, { value: moveAddresses(value, folder, ''), whole, by, state, important: d.important });
        }
      }
    };
    for (const { target, parts, order } of this.about(at)) {
      if (!shows(target.sheet, target.rule, width)) continue;
      const own = parts.filter((p) => p.state === 'normal' || p.state === state).sort((a, b) => heavier(a.weight, b.weight)).at(-1);
      if (own) say(target.rule.list, { inside: false, layered: target.rule.layered || target.sheet.layered, weight: own.weight, order }, target, own.state!, folderOf(target.sheet.path ?? ''));
    }
    say(this.styleOf(at), { inside: true, layered: false, weight: [0, 0, 0], order: 0 }, null, 'normal', '');
    return winners;
  }

  /** The declarations with which this look is given now, and the rules in which they stand (`null`: in the element). */
  said(at: number, scope: Scope, when: When): { list: Said[]; by: Target[] | null } {
    if (scope.selector === null && when.state === 'normal' && !when.phone) return { list: this.styleOf(at), by: null };
    const looks = scope.selector === null ? this.source.classes(at).filter((c) => LOOK.test(c)).map((c) => ({ selector: `.${c}`, media: null })) : [scope];
    const by = looks.flatMap((s) => targets(this.sheets, s, when));
    return { by, list: by.flatMap(({ rule, sheet }) => rule.list.map((d) => ({ ...d, value: moveAddresses(d.value, folderOf(sheet.path ?? ''), '') }))) };
  }
  /** What counts more than the value that is given here, if anything does. */
  beats(at: number, scope: Scope, when: When, property: string): Winner | null {
    const { list, by } = this.said(at, scope, when);
    const own = list.filter((d) => d.name === property || covers(d.name, property) || covers(property, d.name));
    if (!own.length) return null;
    const winners = this.winners(at, when);
    const about = [...new Set(own.flatMap((d) => expand(d).map(([name]) => name)))].filter((name) => name === property || covers(property, name) || own.some((d) => d.name === property));
    for (const name of about) {
      const now = winners.get(name);
      if (now && (now.by === null ? by !== null : !by?.some((t) => t.rule === now.by!.rule))) return now;
    }
    return null;
  }

  /** What a rule is about, if a look can be given to that and then stands in this rule. */
  kindOf({ rule, sheet }: Target): Scope | null {
    const parts = partsOf(rule);
    const [{ state }] = parts;
    const selector = parts.map((p) => p.base).join(', ');
    if (state === null || parts.some((p) => p.state !== state) || selector.length > 200 || !alike(withState(selector, state), rule.selector)) return null;
    if (onPhones(sheet, rule)) return { selector, media: null };
    if (!shows(sheet, rule, WIDE)) return null;
    return { selector, media: shows(sheet, rule, SMALL) ? null : rule.media };
  }
  /** What a look can be given to: classes, the kind of the elements, and what the rules that are there are about. */
  kinds(chosen: Found[]): Kind[] {
    const list: Kind[] = [];
    const add = (selector: string, media: string | null, rule: boolean) => {
      if (!list.some((k) => k.scope.media === media && alike(k.scope.selector!, selector))) list.push({ scope: { selector, media }, count: this.count(selector), rule });
    };
    const [first, ...others] = chosen;
    if (!first) return list;
    for (const name of this.source.classes(first.at)) if (!LOOK.test(name) && others.every((f) => this.source.classes(f.at).includes(name))) add(`.${CSS.escape(name)}`, null, false);
    if (others.every((f) => f.tag === first.tag)) add(first.tag, null, false);
    for (const { target } of [...this.about(first.at)].reverse()) {
      const scope = this.kindOf(target);
      if (scope && !LOOK.test(scope.selector!) && others.every((f) => this.about(f.at).some((m) => m.target === target))) add(scope.selector!, scope.media, true);
      if (list.length >= MOST) break;
    }
    return list;
  }
}
