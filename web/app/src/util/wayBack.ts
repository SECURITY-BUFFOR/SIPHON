// Where somebody wanted to go before they had to sign in.

/** A path on this server; anything else leads to the first page. */
export const safePath = (to: unknown) => (typeof to === 'string' && /^\/(?![/\\])/.test(to) ? to : '/');

const KEY = 'after-sso';
/** Single sign-on leaves this page, so the way back waits in this tab. */
export const keepWayBack = (to: string) => sessionStorage.setItem(KEY, to);
export function takeWayBack(): string {
  const to = safePath(sessionStorage.getItem(KEY));
  sessionStorage.removeItem(KEY);
  return to;
}
