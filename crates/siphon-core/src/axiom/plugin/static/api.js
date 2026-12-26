// Requests to AXIOM, and through AXIOM to SIPHON. AXIOM tells SIPHON who asks.

const plugin = location.pathname.split('/')[3];

/** What went wrong, in words for whoever uses the page. */
export class Problem extends Error {
  constructor(text, code = '') {
    super(text);
    this.code = code;
  }
}

/** The first sentence in an answer like `{"data": {"title": ["This is too long."]}}`. */
function sentence(said, name = '') {
  if (typeof said === 'string') return name ? `${name}: ${said}` : said;
  for (const [key, value] of Object.entries(said ?? {})) {
    const isNamed = !Array.isArray(said) && key !== 'data' && key !== 'code' && key !== 'non_field_errors';
    const found = sentence(value, isNamed ? key : name);
    if (found) return found;
  }
  return '';
}

async function ask(url, method, body) {
  const token = document.cookie.split('; ').find((c) => c.startsWith('csrftoken='));
  const headers = { 'X-CSRFToken': token?.split('=')[1] ?? '' };
  if (body) headers['Content-Type'] = 'application/json';
  const request = { method, headers, credentials: 'same-origin', body: body && JSON.stringify(body) };
  const answer = await fetch(url, request).catch(() => {
    throw new Problem('AXIOM cannot be reached. Check your connection and try again.');
  });
  const said = await answer.json().catch(() => null);
  if (answer.ok) return said;
  if (said?.code === 'not_authenticated') throw new Problem('You are signed out of AXIOM. Sign in again in another tab, then try again.');
  const text = typeof said?.detail === 'string' ? said.detail : sentence(said);
  throw Object.assign(new Problem(text || `The request failed (${answer.status}).`, said?.code), { status: answer.status });
}

export const axiom = (path, method = 'GET', body = undefined) => ask(`/api/v1/${path}`, method, body);

export async function siphon(path, method = 'GET', body = undefined) {
  try {
    return await ask(`/api/plugins/${plugin}/api/${path}`, method, body);
  } catch (e) {
    if (e.status === 502 || e.status === 504) throw new Problem('SIPHON cannot be reached. Try again in a moment.');
    if (e.status === 404 && path === 'me') throw new Problem('SIPHON is not set up for this AXIOM yet. An administrator of SIPHON does that under Administration, AXIOM.');
    if (e.status === 404) throw new Problem('SIPHON does not have this any more, or you may not see it there. Load the page again.');
    throw e;
  }
}
