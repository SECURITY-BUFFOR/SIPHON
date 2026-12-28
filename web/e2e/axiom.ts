// Stands in for AXIOM: it has projects, designs, templates and findings, shows the pages of the
// plugin in a frame, and signs the requests that it passes on to SIPHON.
import { createHash, createHmac, randomBytes, randomUUID } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';
import { join, resolve } from 'node:path';
import type { FrameLocator, Page } from '@playwright/test';
import { api, password } from './helpers';

const PLUGIN = 'b6d1f0a4-7c1e-4e0f-9a53-2e8d3c5f7a10';
const FILES = resolve(__dirname, '../../crates/siphon-core/src/axiom/plugin/static');
const FONTS = resolve(__dirname, '../node_modules/@fontsource');
/** As AXIOM sends it with every page. */
const RULES =
  "default-src 'none'; img-src 'self' data:; font-src 'self' data:; worker-src 'self'; connect-src 'self' data:; frame-ancestors 'self'; form-action 'self'; frame-src 'self' blob:; style-src 'self' 'unsafe-inline'; script-src 'self'";
/** All tests share one SIPHON, and it knows one AXIOM. */
export const KEY = createHash('sha256').update(`axiom ${password}`).digest('hex');

export type Data = Record<string, unknown>;
export type Field = { id: string; type: string; label: string; default?: string; items?: Omit<Field, 'id' | 'label'>; properties?: Field[] };
export type Finding = { id: string; template: string | null; data: Data };
type Section = { id: string; label: string; fields: Field[] };
type Project = { id: string; name: string; project_type: string; language: string; readonly: boolean; findings: Finding[]; report: Data };
type Translation = { language: string; is_main: boolean; data: Data };
type Template = { id: string; tags: string[]; usage_count: number; translations: Translation[] };

const text = (id: string, label: string): Field => ({ id, type: 'markdown', label, default: `TODO: ${label}` });
const line = (id: string, label: string): Field => ({ id, type: 'string', label, default: `TODO: ${label}` });
const list = (id: string, label: string): Field => ({ id, type: 'list', label, items: { type: 'string' } });
/** The fields that a new design has. */
export const FIELDS: Field[] = [
  line('title', 'Title'),
  { id: 'cvss', type: 'cvss', label: 'CVSS', default: 'n/a' },
  text('summary', 'Summary'),
  text('description', 'Description'),
  text('impact', 'Impact'),
  text('recommendation', 'Recommendation'),
  line('short_recommendation', 'Short recommendation'),
  list('references', 'References'),
  list('affected_components', 'Affected components'),
];

export class Refusal extends Error {
  constructor(
    public status: number,
    public body: unknown,
  ) {
    super(JSON.stringify(body));
  }
}
const missing = () => new Refusal(404, { detail: 'Not found.', code: 'not_found' });

/** Whether AXIOM stores this value in this field. */
function fits(value: unknown, type: string, items?: { type: string }): boolean {
  if (value === null) return true;
  if (type === 'list') return Array.isArray(value) && value.every((v) => fits(v, items!.type));
  return typeof value === 'string';
}

/** AXIOM fills in every field that is missing. */
function shaped(value: unknown, field: Omit<Field, 'id' | 'label'>): unknown {
  if (Array.isArray(value)) return value.map((one) => shaped(one, field.items!));
  if (field.type !== 'object' || value === null) return value;
  return Object.fromEntries(field.properties!.map((f) => [f.id, shaped((value as Data)[f.id] ?? f.default ?? null, f)]));
}

export class Axiom {
  readonly projects = new Map<string, Project>();
  readonly designs = new Map<string, Field[]>();
  /** The report fields of a design. */
  readonly sections = new Map<string, Section[]>();
  readonly templates: Template[] = [];
  /** Everything that SIPHON answered. */
  readonly heard: string[] = [];
  /** Happens before a finding is created. */
  before: (project: Project) => void = () => {};
  /** Happens after one was created. When it fails, nobody hears that the finding is there. */
  after: () => void = () => {};
  signedIn = true;
  user = randomUUID();
  private server: Server;
  private token = randomBytes(16).toString('hex');

  private constructor(public siphon: string) {
    this.server = createServer((q, r) => void this.answer(q, r));
  }

  /** `admin` is an administrator of SIPHON in administrator mode. */
  static async start(admin: Page) {
    const axiom = new Axiom(process.env.SIPHON_E2E_URL!);
    await new Promise<void>((done) => axiom.server.listen(0, '127.0.0.1', done));
    // Saving it again would make SIPHON forget the calls that another test is waiting for.
    const { has_key } = await api(admin, 'GET', '/api/v1/utils/axiom');
    if (!has_key) await api(admin, 'PATCH', '/api/v1/utils/configuration', { AXIOM_PLUGIN_SECRET: KEY });
    return axiom;
  }
  async stop() {
    this.server.closeAllConnections();
    await new Promise((done) => this.server.close(done));
  }

  get url() {
    return `http://127.0.0.1:${(this.server.address() as AddressInfo).port}`;
  }
  project(more: Partial<Project> = {}, fields = FIELDS, sections: Section[] = []): Project {
    const design = randomUUID();
    this.designs.set(design, fields);
    this.sections.set(design, sections);
    const project = { id: randomUUID(), name: 'Acme 2026', project_type: design, language: 'en-US', readonly: false, findings: [], report: {}, ...more };
    this.projects.set(project.id, project);
    return project;
  }
  template(tag: string, usage_count: number, ...translations: [string, Data][]) {
    const all = translations.map(([language, data], n) => ({ language, is_main: n === 0, data }));
    const template = { id: randomUUID(), tags: ['awareness', tag], usage_count, translations: all };
    this.templates.push(template);
    return template;
  }

  /** The tab of the plugin in a project. */
  async open(page: Page, project: Project): Promise<FrameLocator> {
    await page.context().addCookies([{ name: 'csrftoken', value: this.token, url: this.url }]);
    await page.goto(`${this.url}/projects/${project.id}/plugins/${PLUGIN}/`);
    return page.frameLocator('iframe');
  }
  /** Its page alone, without AXIOM around it. */
  alone = (project: Project) => `${this.url}/static/plugins/${PLUGIN}/index.html?projectId=${project.id}`;

  private async answer(q: IncomingMessage, r: ServerResponse) {
    const url = new URL(q.url!, this.url);
    const send = (status: number, type: string, body: string | Buffer) =>
      r.writeHead(status, { 'content-type': type, 'content-security-policy': RULES, 'cache-control': 'no-store' }).end(body);
    try {
      const chunks: Buffer[] = [];
      for await (const chunk of q) chunks.push(chunk);
      const body = Buffer.concat(chunks);
      const api = `/api/plugins/${PLUGIN}/api/`;
      if (url.pathname.startsWith(api)) {
        this.allowed(q);
        const { status, said } = await this.pass(q, decodeURIComponent(url.pathname.slice(api.length - 1)), url.search.slice(1), body);
        return send(status, 'application/json', said);
      }
      if (url.pathname.startsWith('/api/v1/')) {
        this.allowed(q);
        const said = this.own(q.method!, url.pathname.replace(/\/$/, '').split('/').slice(3), url.searchParams, body.length ? JSON.parse(body.toString()) : {});
        return send(q.method === 'POST' ? 201 : 200, 'application/json', JSON.stringify(said));
      }
      const [type, content] = await this.file(url.pathname);
      send(200, type, content);
    } catch (e) {
      if (!(e instanceof Refusal)) console.error('AXIOM', q.method, q.url, e);
      const { status, body } = e instanceof Refusal ? e : { status: 500, body: { detail: String(e) } };
      send(status, 'application/json', JSON.stringify(body));
    }
  }

  private allowed(q: IncomingMessage) {
    if (!this.signedIn) throw new Refusal(401, { detail: 'Authentication credentials were not provided.', code: 'not_authenticated' });
    if (q.method !== 'GET' && q.headers['x-csrftoken'] !== this.token) throw new Refusal(403, { detail: 'CSRF Failed.', code: 'permission_denied' });
  }

  private own(method: string, [kind, id, part, last]: string[], query: URLSearchParams, body: Data): unknown {
    if (kind === 'projecttypes') {
      const finding_fields = this.designs.get(id);
      if (!finding_fields) throw missing();
      return { id, name: 'Standard', finding_fields, report_sections: this.sections.get(id) };
    }
    if (kind === 'findingtemplates') {
      const tags = query.getAll('tag');
      const results = this.templates.filter((t) => t.tags.some((tag) => tags.includes(tag)));
      if (query.get('ordering') === '-usage') results.sort((a, b) => b.usage_count - a.usage_count);
      return { next: null, previous: null, results: results.slice(0, Number(query.get('page_size') ?? 100)) };
    }
    const project = this.projects.get(id);
    if (kind !== 'pentestprojects' || !project) throw missing();
    if (!part) return { ...project, findings: `${this.url}/api/v1/pentestprojects/${id}/findings/` };
    if (part === 'sections') return this.section(method, project, last, body);
    if (part !== 'findings') throw missing();
    if (method === 'GET') return project.findings;
    this.before(project);
    if (project.readonly) throw new Refusal(403, { detail: 'The project is finished (read-only). Reopen it to change its content.', code: 'project_readonly' });
    const template = last === 'fromtemplate' ? this.templates.find((t) => t.id === body.template) : undefined;
    if (last === 'fromtemplate' && !template) throw new Refusal(400, { template: ['Unknown template.'] });
    // Of what it gets, AXIOM keeps the fields of the design, and fills the empty ones itself.
    const data: Data = {};
    const main = template?.translations.find((t) => t.is_main)?.data;
    const language = body.template_language ?? project.language;
    const given = { ...main, ...template?.translations.find((t) => t.language === language)?.data, ...(body.data as Data) };
    for (const field of this.designs.get(project.project_type)!) {
      const value = given[field.id] ?? null;
      if (!fits(value, field.type, field.items)) throw new Refusal(400, { data: { [field.id]: ['This value does not fit.'] } });
      data[field.id] = value ?? field.default ?? null;
    }
    const finding = { id: randomUUID(), template: template?.id ?? null, data };
    if (template) template.usage_count += 1;
    project.findings.push(finding);
    this.after();
    return finding;
  }

  /** All sections of a report, or one with other values. Fields that are not sent stay as they are. */
  private section(method: string, project: Project, id: string | undefined, body: Data): unknown {
    const shown = ({ id, label, fields }: Section) => ({ id, label, fields: fields.map((f) => f.id), data: Object.fromEntries(fields.map((f) => [f.id, project.report[f.id] ?? null])) });
    const all = this.sections.get(project.project_type)!;
    if (method === 'GET' && !id) return all.map(shown);
    const section = all.find((s) => s.id === id);
    if (method !== 'PATCH' || !section) throw missing();
    if (project.readonly) throw new Refusal(403, { detail: 'The project is finished (read-only). Reopen it to change its content.', code: 'project_readonly' });
    for (const [name, value] of Object.entries(body.data as Data)) {
      const field = section.fields.find((f) => f.id === name);
      if (!field) throw new Error(`${name} is not in ${id}`);
      project.report[name] = shaped(value, field);
    }
    return shown(section);
  }

  /** As `sidecar.rs` in AXIOM does it. */
  private async pass(q: IncomingMessage, path: string, query: string, body: Buffer) {
    const user = Buffer.from(JSON.stringify({ id: this.user, username: 'k.nowak', name: 'Kamil Nowak', is_superuser: false })).toString('base64');
    const at = String(Math.floor(Date.now() / 1000));
    const id = randomUUID();
    const digest = createHash('sha256').update(body).digest('hex');
    const signed = ['v2', at, id, q.method, path, query, digest, user].join('\n');
    const address = `${this.siphon}/api/axiom${path.split('/').map(encodeURIComponent).join('/')}${query && `?${query}`}`;
    const answer = await fetch(address, {
      method: q.method,
      redirect: 'manual',
      body: q.method === 'GET' ? undefined : new Uint8Array(body),
      headers: {
        'content-type': q.headers['content-type'] ?? '',
        'x-axiom-plugin': PLUGIN,
        'x-axiom-timestamp': at,
        'x-axiom-request-id': id,
        'x-axiom-user': user,
        'x-axiom-signature-v2': createHmac('sha256', KEY).update(signed).digest('hex'),
      },
    }).catch(() => {
      throw new Refusal(502, { detail: 'Plugin unavailable' });
    });
    const said = await answer.text();
    this.heard.push(said);
    return { status: answer.status, said: Buffer.from(said) };
  }

  private async file(path: string): Promise<[string, string | Buffer]> {
    const types: Record<string, string> = { html: 'text/html; charset=utf-8', js: 'text/javascript', css: 'text/css', woff2: 'font/woff2' };
    const type = types[path.split('.').pop()!];
    const own = `/static/plugins/${PLUGIN}/`;
    if (path.startsWith(own)) return [type, await readFile(join(FILES, path.slice(own.length))).catch(() => Promise.reject(missing()))];
    if (path === '/static/plugin-ui/plugin-ui.css') return [type, await readFile(join(__dirname, 'axiom.css'))];
    if (path === '/static/fonts/ibm-vga-9x16.woff2') return [type, await readFile(join(__dirname, '../app/public/fonts/ibm-vga-9x16.woff2'))];
    const font = /^\/static\/plugin-ui\/fonts\/(ibm-plex-(?:sans|mono))-(.+\.woff2)$/.exec(path);
    if (font) return [type, await readFile(join(FONTS, font[1], 'files', `${font[1]}-${font[2]}`))];
    if (path === '/favicon.ico') return ['image/x-icon', ''];
    if (path === '/around.js') return [types.js, AROUND];
    if (/^\/projects\/[^/]+\/plugins\//.test(path)) {
      return [types.html, '<!doctype html><html lang="en"><title>AXIOM</title><link rel="icon" href="data:,"><body><nav></nav><script type="module" src="/around.js"></script></body></html>'];
    }
    throw missing();
  }
}

/** What AXIOM does with the program of a plugin: it opens the page that belongs to the address. */
const AROUND = `
  import setUp from '/static/plugins/${PLUGIN}/plugin.js';
  const params = { projectId: location.pathname.split('/')[2] };
  setUp({
    plugin: { id: '${PLUGIN}', name: 'siphon' },
    pluginHelpers: {
      iframeComponent: (spec) => (typeof spec === 'function' ? spec({ route: { params } }) : spec),
      addRoute({ scope, route, menu }) {
        if (scope !== 'project') throw new Error('not in a project');
        document.querySelector('nav').textContent = menu.title;
        const frame = document.createElement('iframe');
        frame.style.cssText = 'border: 0; width: 100%; height: 90vh';
        frame.src = '/static/plugins/${PLUGIN}/' + route.component().src;
        frame.onload = () => frame.contentDocument.documentElement.setAttribute('data-theme', 'light');
        document.body.append(frame);
      },
    },
  });
`;
