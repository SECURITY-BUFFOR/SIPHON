import type { Agent } from '@/api/types';
import { dateTime } from '@/util/format';

/** What somebody has to do about an agent, with the command for its machine if there is one. */
export type Problem = { text: string; command?: string };

const CLOCK_MAX = 60_000;

export function stateOf(a: Agent): string {
  if (!a.enrolled_at) return 'Not set up';
  if (a.online) return 'Online';
  return a.last_seen ? `Offline since ${dateTime(a.last_seen)}` : 'Not started';
}

/** Only while the agent is online: what it said before may be over. */
export function problemsOf(a: Agent): Problem[] {
  if (!a.online) return [];
  const found: Problem[] = [];
  if (a.stopped_here) found.push({ text: 'It was stopped on its machine and serves nothing. To go on, run there:', command: 'sudo siphon-agent resume' });
  for (const { problem } of a.ports) if (problem) found.push({ text: problem });
  for (const text of a.problems) found.push({ text });
  const offset = a.clock_offset_ms ?? 0;
  if (Math.abs(offset) > CLOCK_MAX) {
    const minutes = Math.round(Math.abs(offset) / 60_000);
    found.push({ text: `Its clock is ${minutes} ${minutes === 1 ? 'minute' : 'minutes'} ${offset > 0 ? 'ahead' : 'behind'}. Set the clock of that machine.` });
  }
  return found;
}
