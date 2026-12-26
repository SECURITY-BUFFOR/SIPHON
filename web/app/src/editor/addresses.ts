/** Addresses in pages and styles, read like the server reads them (`pages/address.rs`). */

/** The file that is meant by an address in a file in `folder`; `null` when it is none of the page. */
export function fileAt(address: string, folder = ''): string | null {
  const text = address.trim().replace(/[\n\r\t]/g, '').replace(/\\/g, '/');
  if (text.includes('{{') || /^[a-z][a-z0-9+.-]*:/i.test(text) || text.startsWith('//')) return null;
  let path = text.split(/[?#]/)[0];
  if (!path) return null;
  try {
    path = decodeURIComponent(path);
  } catch {
    // Then it is meant as it is written.
  }
  const parts: string[] = [];
  for (const part of [...(path.startsWith('/') ? [] : folder.split('/')), ...path.split('/')]) {
    if (part === '..') parts.pop();
    else if (part && part !== '.') parts.push(part);
  }
  return parts.join('/') || null;
}
export const folderOf = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf('/')));

/** How a file in `folder` names this one. */
export function addressIn(path: string, folder = ''): string {
  const [to, from] = [path.split('/'), folder.split('/').filter(Boolean)];
  let same = 0;
  while (same < from.length && same < to.length - 1 && from[same] === to[same]) same++;
  const way = [...from.slice(same).map(() => '..'), ...to.slice(same)].join('/');
  return encodeURI(way).replace(/[?#']/g, (c) => `%${c.charCodeAt(0).toString(16)}`);
}
/** The same value of a style for a file in another folder. */
export function moveAddresses(value: string, from: string, to: string): string {
  if (from === to || !/url\(/i.test(value)) return value;
  return value.replace(/url\(\s*("[^"]*"|'[^']*'|[^)"']*)\s*\)/gi, (all, address: string) => {
    const path = fileAt(address.replace(/^["']|["']$/g, ''), from);
    return path ? `url(${addressIn(path, to).replace(/[()]/g, (c) => `%${c.charCodeAt(0).toString(16)}`)})` : all;
  });
}
