// Thin fetch wrapper for the SIPHON API: same-origin cookies, JSON bodies, API-style errors.

export class ApiError extends Error {
  status: number;
  data: unknown;
  constructor(status: number, data: unknown, message?: string) {
    super(message || `HTTP ${status}`);
    this.status = status;
    this.data = data;
  }
  /** `code` from `{detail, code}` bodies. */
  get code(): string | undefined {
    const d = this.data as { code?: unknown } | null;
    // A field named `code` (for example an MFA code) arrives as a list of messages, not an error code.
    return typeof d?.code === 'string' ? d.code : undefined;
  }
  /** The errors as readable lines. */
  get messages(): string[] {
    const d = this.data;
    if (!d) return [this.message];
    if (typeof d === 'string') return [d];
    if (Array.isArray(d)) return d.map(String);
    const out: string[] = [];
    for (const [k, v] of Object.entries(d as Record<string, unknown>)) {
      if (k === 'code' && typeof v === 'string') continue;
      if (k === 'problems' && Array.isArray(v)) {
        out.push(...(v as { line: number; text: string }[]).map((p) => (p.line ? `Line ${p.line}: ${p.text}` : p.text)));
        continue;
      }
      if (Array.isArray(v)) out.push(...v.map((x) => (k === 'detail' || k === 'non_field_errors' || k === 'code' ? String(x) : `${k}: ${x}`)));
      else if (typeof v === 'string') out.push(k === 'detail' ? v : `${k}: ${v}`);
      else if (v && typeof v === 'object') out.push(`${k}: ${JSON.stringify(v)}`);
    }
    return out.length ? out : [this.message];
  }
}

function cookie(name: string): string | undefined {
  return document.cookie
    .split(';')
    .map((c) => c.trim())
    .find((c) => c.startsWith(name + '='))
    ?.slice(name.length + 1);
}

let signedOut = () => {};
/** `then` is called when the server no longer knows who is there. */
export const whenSignedOut = (then: () => void) => (signedOut = then);
async function refused(res: Response): Promise<ApiError> {
  const error = new ApiError(res.status, await parse(res));
  if (error.code === 'not_authenticated') signedOut();
  return error;
}

export type Method = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';

async function parse(res: Response): Promise<unknown> {
  if (res.status === 204) return null;
  const ct = res.headers.get('content-type') || '';
  if (ct.includes('application/json')) return res.json();
  return res.text();
}

export async function api<T = unknown>(method: Method, path: string, body?: unknown, init: RequestInit = {}): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json', ...((init.headers as Record<string, string>) || {}) };
  let payload: BodyInit | undefined;
  if (body instanceof FormData) {
    payload = body;
    const token = cookie('siphon_csrf');
    if (token) headers['X-CSRFToken'] = token;
  } else if (body !== undefined) {
    headers['Content-Type'] = 'application/json';
    payload = JSON.stringify(body);
  }
  const res = await fetch(path, { ...init, method, headers, body: payload, credentials: 'same-origin' });
  if (!res.ok) throw await refused(res);
  return (await parse(res)) as T;
}

/** Sends one file as the field `file`. */
export function apiFile<T = unknown>(method: Method, path: string, file: File): Promise<T> {
  const form = new FormData();
  form.append('file', file);
  return api<T>(method, path, form);
}

export async function apiBlob(method: Method, path: string, body?: unknown): Promise<{ blob: Blob; filename: string | null }> {
  const headers: Record<string, string> = {};
  let payload: BodyInit | undefined;
  if (body !== undefined) {
    headers['Content-Type'] = 'application/json';
    payload = JSON.stringify(body);
  }
  const res = await fetch(path, { method, headers, body: payload, credentials: 'same-origin' });
  if (!res.ok) throw await refused(res);
  const cd = res.headers.get('content-disposition') || '';
  const m = /filename\*?=(?:UTF-8'')?"?([^";]+)/i.exec(cd);
  return { blob: await res.blob(), filename: m ? decodeURIComponent(m[1]) : null };
}

export function download(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export type Page<T> = { next: string | null; previous: string | null; results: T[] };

export function qs(params: Record<string, string | number | boolean | string[] | undefined | null>): string {
  const sp = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v === undefined || v === null || v === '') continue;
    if (Array.isArray(v)) v.forEach((x) => sp.append(k, x));
    else sp.set(k, String(v));
  }
  const s = sp.toString();
  return s ? `?${s}` : '';
}
