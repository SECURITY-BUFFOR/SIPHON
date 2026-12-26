// What the forms for mail servers have in common.
import type { Encryption } from '@/api/types';

export const ENCRYPTIONS: Record<Encryption, string> = { starttls: 'STARTTLS', tls: 'TLS from the start', none: 'None' };
export const ENCRYPTION_ITEMS = Object.entries(ENCRYPTIONS).map(([value, title]) => ({ value, title }));

/** A small file as the server takes it in a field. */
export async function base64(file: File) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  return btoa(Array.from(bytes, (b) => String.fromCharCode(b)).join(''));
}
