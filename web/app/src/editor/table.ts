/** Rows and columns of a table. */
import { inQuotes } from './html';
import { Steps } from './several';
import { apply, type Change, type Source } from './source';

export type Cell = { at: number; tag: string; style: string; span: number };
/** Where something stands in its table. `cell` is null for a whole row or the table itself. */
export type InTable = { at: number; rows: { at: number; head: number | null; cells: Cell[] }[]; row: number | null; cell: number | null };

/** The table around this element. */
export function tableAt(source: Source, at: number): InTable | null {
  const path = source.find(at)?.path ?? [];
  const own = [...path].reverse().find((x) => x.tag === 'table');
  if (!own) return null;
  const rows = source.rows(own.at);
  const row = rows.findIndex((r) => path.some((x) => x.at === r.at));
  const cell = row < 0 ? -1 : rows[row].cells.findIndex((c) => path.some((x) => x.at === c.at));
  return { at: own.at, rows, row: row < 0 ? null : row, cell: cell < 0 ? null : cell };
}
const written = ({ tag, style }: Pick<Cell, 'tag' | 'style'>, text: string, more = '') => `<${tag}${more}${style ? ` style="${inQuotes(style)}"` : ''}>${text}</${tag}>`;
/** In which column a cell begins. */
const columnOf = (cells: Cell[], number: number) => cells.slice(0, number).reduce((sum, c) => sum + c.span, 0);
/** The cell that stands in a column. */
const inColumn = (cells: Cell[], column: number) => cells.find((c, i) => columnOf(cells, i) <= column && column < columnOf(cells, i) + c.span);

/** A cell stays selected, so that somebody can go on from there. A row or column that is gone gives way to the next one. */
function select(source: Source, change: Change | null, at: number, row: number, cell: number | null): Change | null {
  if (!change) return null;
  const rows = source.with(apply(source.html, change.edits)).rows(at);
  const own = rows[Math.min(row, rows.length - 1)];
  if (!own) return change;
  return { ...change, at: cell === null ? own.at : (own.cells[Math.min(cell, own.cells.length - 1)]?.at ?? own.at) };
}

/** One more row like this one. The first one is a heading, and those below it are not. */
export function addRow(source: Source, { at, rows, row, cell }: InTable): Change | null {
  const own = rows[row ?? rows.length - 1];
  if (!own) return null;
  const below = rows[rows.indexOf(own) + 1];
  const names = own.cells.every((c) => c.tag === 'th');
  const like = (names && below) || own;
  const cells = like.cells.map((c) => written(names && like === own ? { ...c, tag: 'td' } : c, 'Text', c.span > 1 ? ` colspan="${c.span}"` : ''));
  const text = `<tr>${cells.join('')}</tr>`;
  const last = names && own.head !== null && below?.head !== own.head;
  return select(source, last ? behindHead(source, own.head!, below?.at, text) : source.paste(own.at, 'tr', text), at, rows.indexOf(own) + 1, cell);
}
/** What is below the names stands behind the head of the table and not in it. `next`: the row that is there now. */
function behindHead(source: Source, head: number, next: number | undefined, text: string): Change | null {
  if (next === undefined) return source.paste(head, 'tbody', `<tbody>${text}</tbody>`);
  const line = /\n[ \t]*$/.exec(source.html.slice(0, next))?.[0] ?? '';
  return { edits: [{ from: next, to: next, insert: text + line }], at: next };
}
/** One more column behind the one of this cell. */
export function addColumn(source: Source, { at, rows, row, cell }: InTable): Change | null {
  const own = rows[row ?? 0]?.cells;
  if (!own?.length) return null;
  const column = columnOf(own, cell ?? own.length - 1) + own[cell ?? own.length - 1].span - 1;
  const steps = new Steps(source);
  for (const { cells } of rows) {
    const beside = inColumn(cells, column) ?? cells.at(-1);
    if (!beside) continue;
    const goesOn = columnOf(cells, cells.indexOf(beside)) + beside.span - 1 > column;
    const next = (s: Source) => (goesOn ? s.setAttribute(steps.where(beside.at), 'colspan', String(beside.span + 1)) : s.paste(steps.where(beside.at), beside.tag, written(withoutWidth(beside), 'Text')));
    if (!steps.next(next)) return null;
  }
  return select(source, { edits: steps.edits(), at }, at, row ?? 0, (cell ?? own.length - 1) + 1);
}
const withoutWidth = (c: Cell) => ({ ...c, style: c.style.replace(/(^|;)\s*width\s*:[^;]*/i, '$1').replace(/^[;\s]+/, '').trim() });

/** Takes a row away. The last one goes with its table. */
export function removeRow(source: Source, { at, rows, row, cell }: InTable): Change | null {
  if (row === null) return null;
  return rows.length > 1 ? select(source, source.remove(rows[row].at), at, row, cell) : source.remove(at);
}
export function removeColumn(source: Source, { at, rows, row, cell }: InTable): Change | null {
  if (row === null || cell === null) return null;
  const column = columnOf(rows[row].cells, cell);
  const steps = new Steps(source);
  if (rows.every(({ cells }) => cells.length < 2)) return source.remove(at);
  for (const { cells } of rows) {
    const own = inColumn(cells, column);
    if (!own) continue;
    const next = (s: Source) => (own.span > 1 ? s.setAttribute(steps.where(own.at), 'colspan', own.span > 2 ? String(own.span - 1) : null) : s.remove(steps.where(own.at)));
    if (!steps.next(next)) return null;
  }
  return select(source, { edits: steps.edits(), at }, at, row, cell);
}
/** Whether the first row says what stands in the columns. */
export const hasHead = ({ rows }: InTable) => !!rows[0]?.cells.length && rows[0].cells.every((c) => c.tag === 'th');
export function setHead(source: Source, { at, rows, row, cell }: InTable, on: boolean): Change | null {
  const steps = new Steps(source);
  for (const c of rows[0]?.cells ?? []) if (!steps.next((s) => s.turnInto(steps.where(c.at), on ? 'th' : 'td'))) return null;
  const change = { edits: steps.edits(), at };
  return row === null ? change : select(source, change, at, row, cell);
}
/** The cell that says how wide a column is: the first one that does, or the uppermost. Whoever pulls at a cell over several columns pulls at the last of them. */
export function widthOf(source: Source, at: number): number {
  const table = tableAt(source, at);
  if (!table || table.row === null || table.cell === null) return at;
  const { cells } = table.rows[table.row];
  const column = columnOf(cells, table.cell) + cells[table.cell].span - 1;
  const all = table.rows.map(({ cells }) => inColumn(cells, column)).filter((c) => c?.span === 1);
  return (all.find((c) => /(^|;)\s*width\s*:/i.test(c!.style)) ?? all[0])?.at ?? at;
}
