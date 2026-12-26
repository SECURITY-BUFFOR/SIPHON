/** What the files of a page and an email are. */
import type { StageFile } from '../api/types';

// Browsers save "app.js" as "app.js.download".
const ends = (path: string, ending: RegExp) => ending.test(path.replace(/\.download$/i, ''));
export const isStyles = (path: string) => ends(path, /\.css$/i);
export const isScript = (path: string) => ends(path, /\.m?js$/i);
export const isDrawing = (path: string) => ends(path, /\.svg$/i);
/** A picture that is no text. */
export const isPicture = ({ content_type }: StageFile) => content_type.startsWith('image/') && !content_type.startsWith('image/svg');
/** Fonts, films and sounds are nothing that somebody reads. */
export const mayBeText = (file: StageFile) => !isPicture(file) && !/^(font|audio|video)\//.test(file.content_type);

export type Language = 'html' | 'css' | 'js' | 'text';
export function languageOf(path: string): Language {
  if (isStyles(path)) return 'css';
  if (isScript(path) || ends(path, /\.(json|webmanifest|map)$/i)) return 'js';
  return isDrawing(path) || ends(path, /\.(html?|xml)$/i) ? 'html' : 'text';
}

/** The text of a file, or `null` when it is none. */
export async function textIn(path: string, blob: Blob): Promise<string | null> {
  if (isStyles(path)) return blob.text();
  try {
    const text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(await blob.arrayBuffer());
    return text.includes('\0') ? null : text;
  } catch {
    return null;
  }
}

export const nameIn = (path: string) => path.split('/').pop() || path;
/** By folder, those outside of one first. */
export function folders(files: StageFile[]): { folder: string; files: StageFile[] }[] {
  const all = new Map<string, StageFile[]>();
  for (const f of files) {
    const folder = f.path.slice(0, f.path.length - nameIn(f.path).length);
    all.set(folder, [...(all.get(folder) ?? []), f]);
  }
  const order = (a: string, b: string) => a.localeCompare(b, 'en', { numeric: true });
  return [...all].sort(([a], [b]) => order(a, b)).map(([folder, files]) => ({ folder, files: files.sort((a, b) => order(a.path, b.path)) }));
}

/** `at` and `line`: where its start tag begins. */
export type Written = { kind: 'styles' | 'script'; at: number; line: number };
/** Styles and scripts that stand in the text of a page itself. It is asked after each key, so it only looks for their tags. */
export function written(html: string): Written[] {
  const all: Written[] = [];
  const next = /<!--|<(style|script)(?=[\s/>])/gi;
  let [line, counted] = [1, 0];
  for (let m = next.exec(html); m; m = next.exec(html)) {
    if (!m[1]) {
      const end = html.indexOf('-->', next.lastIndex);
      if (end < 0) break;
      next.lastIndex = end;
      continue;
    }
    const open = html.indexOf('>', next.lastIndex);
    if (open < 0) break;
    const kind = m[1].toLowerCase() === 'style' ? 'styles' : 'script';
    const close = kind === 'styles' ? /<\/style/gi : /<\/script/gi;
    close.lastIndex = open;
    const end = close.exec(html)?.index ?? html.length;
    const elsewhere = kind === 'script' && /\ssrc\s*=/i.test(html.slice(next.lastIndex, open));
    if (!elsewhere && html.slice(open + 1, end).trim()) {
      line += html.slice(counted, m.index).split('\n').length - 1;
      counted = m.index;
      all.push({ kind, at: m.index, line });
    }
    next.lastIndex = end;
  }
  return all;
}
