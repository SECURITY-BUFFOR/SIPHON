// The real agent program on machines of its own, for tests in which people open pages.
import { execFile, spawn, type ChildProcess } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { createServer, type AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import type { Page } from '@playwright/test';
import { api, enableAdmin, expect, login, newCompany, test as base, unique } from './helpers';

const program = process.env.E2E_AGENT || '';
const run = promisify(execFile);

/** A machine with the real agent program; its folder is a temporary one. */
export class Machine {
  private process: ChildProcess | null = null;
  constructor(private folder: string) {}

  /** What the administrator's command does at the end: makes this machine the agent. */
  async enroll(command: string) {
    const [, server, code] = /sh -s -- (\S+) (\S+)/.exec(command) ?? [];
    await run(program, ['--folder', this.folder, 'enroll', server, code]);
  }
  start() {
    this.process = spawn(program, ['--folder', this.folder, 'run'], { stdio: 'ignore' });
  }
  async stop() {
    const process = this.process;
    this.process = null;
    if (!process || process.exitCode !== null) return;
    const ended = new Promise((done) => process.once('exit', done));
    process.kill('SIGTERM');
    await ended;
  }
}

export const test = base.extend<{ machine: Machine }>({
  machine: async ({}, use) => {
    const folder = await mkdtemp(join(tmpdir(), 'siphon-agent-'));
    const machine = new Machine(folder);
    await use(machine);
    await machine.stop();
    await rm(folder, { recursive: true });
  },
});

export async function freePort(): Promise<number> {
  const server = createServer().listen(0);
  await new Promise((done) => server.once('listening', done));
  const { port } = server.address() as AddressInfo;
  await new Promise((done) => server.close(done));
  return port;
}

const pems = new Map<string, Promise<string>>();
/** A certificate for this name with its key, in one text. No browser knows who signed it. */
export function certificateFor(name: string): Promise<string> {
  const known = pems.get(name);
  if (known) return known;
  const made = run('openssl', ['req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:P-256', '-nodes', '-days', '90', '-subj', `/CN=${name}`, '-addext', `subjectAltName=DNS:${name}`, '-keyout', '-', '-out', '-']).then(({ stdout }) => stdout);
  pems.set(name, made);
  return made;
}
/** The same as a file for a form. */
export const pemFile = (name: string, text: string) => ({ name, mimeType: 'application/x-pem-file', buffer: Buffer.from(text) });

/** An address with its certificate, at a port that is free. */
export async function newAddress(page: Page, engagement: string, agent: string, host = 'localhost'): Promise<{ id: string }> {
  const addresses = `/api/v1${engagement}/addresses`;
  const { id } = await api(page, 'POST', addresses, { agent, host, port: await freePort() });
  const csrf = (await page.context().cookies()).find((c) => c.name === 'siphon_csrf')?.value ?? '';
  const res = await page.request.put(`${addresses}/${id}/certificate`, { headers: { 'X-CSRFToken': csrf }, multipart: { chain: pemFile('both.pem', await certificateFor(host)) } });
  expect(res.ok(), `${res.status()} ${await res.text()}`).toBeTruthy();
  return { id };
}

/** Sets the machine up as a new agent and starts it; `admin` must be in administrator mode. */
export async function newAgent(admin: Page, machine: Machine): Promise<{ id: string; name: string }> {
  const name = unique('Agent');
  const { agent, setup } = await api(admin, 'POST', '/api/v1/agents', { name });
  await machine.enroll(setup.command);
  machine.start();
  await expect.poll(async () => (await api(admin, 'GET', `/api/v1/agents/${agent.id}`)).online).toBe(true);
  return { id: agent.id, name };
}

/** An administrator, an agent that runs, and a company with an operator. */
export async function world(newPage: () => Promise<Page>, machine: Machine) {
  const admin = await newPage();
  await login(admin);
  await enableAdmin(admin);
  const [agent, company] = await Promise.all([newAgent(admin, machine), newCompany(admin, ['operator'])]);
  return { admin, agent, company };
}
