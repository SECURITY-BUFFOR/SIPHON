// The words of a finding: those of a template in AXIOM or those of SIPHON, in the fields that the
// design of the project has.

/** The fields that SIPHON fills, in the order in which they are read. */
const OWN = [
  { id: 'title', label: 'Title', type: 'string' },
  { id: 'summary', label: 'Summary', type: 'markdown' },
  { id: 'description', label: 'Description', type: 'markdown' },
  { id: 'impact', label: 'Impact', type: 'markdown' },
  { id: 'recommendation', label: 'Recommendation', type: 'markdown' },
  { id: 'short_recommendation', label: 'Recommendation', type: 'string' },
  { id: 'affected_components', label: 'Affected components', type: 'list', items: { type: 'string' } },
  { id: 'references', label: 'References', type: 'list', items: { type: 'string' } },
];

export const isEmpty = (value) => value == null || (Array.isArray(value) ? value.every(isEmpty) : typeof value === 'string' && !value.trim());

/**
 * Puts the values in for `%name%`, each once. `left` are those that stay in the text: SIPHON does not
 * know them here, or they are a table in a field of one line.
 */
export function fill(data, values, fields) {
  const left = new Set();
  const put = (text, isMarkdown) =>
    text.replace(/%([a-z_]+)%/g, (whole, name) => {
      const value = Object.hasOwn(values, name) ? values[name][isMarkdown ? 'markdown' : 'text'] : null;
      if (value === null) left.add(whole);
      return value ?? whole;
    });
  const each = (value, field) => {
    if (typeof value === 'string') return put(value, field?.type === 'markdown');
    if (Array.isArray(value)) return value.map((v) => each(v, field?.items));
    return value && typeof value === 'object' ? all(value, field?.properties ?? []) : value;
  };
  const all = (object, fields) => Object.fromEntries(Object.entries(object).map(([id, value]) => [id, each(value, fields.find((f) => f.id === id))]));
  return { data: all(data, [...fields, ...OWN]), left: [...left] };
}

/** A name in Markdown, also at the beginning of a line. */
export const escaped = (text) =>
  text
    .replace(/[\\`*_<>[\]|{$~]|&(?=#?\w+;)/g, '\\$&')
    .replace(/^[#+=-]/, '\\$&')
    .replace(/^(\d+)([.)])/, '$1\\$2');
const isAddress = (text) => /^https?:\/\/[^\s<>]+$/.test(text);
const bullets = (items) => items.map((item) => `- ${isAddress(item) ? `<${item}>` : escaped(item)}`).join('\n');

/** The value as this field takes it; `undefined` when it does not fit in there. */
function suited(value, own, field) {
  const isLine = own.type === 'string';
  if (Array.isArray(value)) {
    if (field.type === 'markdown') return bullets(value);
    if (field.type === 'string') return value.join(', ');
    if (field.type !== 'list') return undefined;
    return { string: value, markdown: value.map(escaped) }[field.items?.type];
  }
  if (field.type === 'markdown') return value;
  if (field.type === 'string') return isLine || !value.includes('\n') ? value : undefined;
  return field.type === 'list' && field.items?.type === 'string' && isLine ? [value] : undefined;
}

/**
 * The same in the fields of a design. What has no field there goes under a heading in the
 * description. `lost` are the names of those for which there is no room at all.
 */
export function fit(data, fields) {
  const isOwn = (id) => OWN.some((own) => own.id === id);
  const fitting = Object.fromEntries(Object.entries(data).filter(([id]) => !isOwn(id) && fields.some((f) => f.id === id)));
  const apart = [];
  for (const own of OWN) {
    const value = data[own.id];
    if (value === undefined) continue;
    const field = fields.find((f) => f.id === own.id);
    const isIn = field && (isEmpty(value) ? null : suited(value, own, field));
    if (isIn !== undefined) fitting[own.id] = isEmpty(value) ? value : isIn;
    // The short one says nothing that the long one does not.
    else if (!isEmpty(value) && !(own.id === 'short_recommendation' && !isEmpty(data.recommendation))) apart.push(own);
  }
  if (!apart.length) return { data: fitting, lost: [] };

  const texts = fields.filter((f) => f.type === 'markdown');
  const place = texts.find((f) => f.id === 'description') ?? texts.find((f) => !isOwn(f.id));
  if (!place) return { data: fitting, lost: apart.map((own) => own.label) };
  const block = (own) => {
    const text = Array.isArray(data[own.id]) ? bullets(data[own.id]) : data[own.id];
    return own.id === 'description' ? text : `**${own.label}**\n\n${text}`;
  };
  const first = apart.filter((own) => own.id === 'description').concat(apart.filter((own) => own.id !== 'description'));
  fitting[place.id] = [fitting[place.id], ...first.map(block)].filter((text) => !isEmpty(text)).join('\n\n');
  return { data: fitting, lost: [] };
}

/** The templates with this tag, those in the language of the project first. */
export function templatesFor(templates, tag, language) {
  const found = templates
    .filter((t) => t.tags.includes(tag))
    .map((t) => {
      const main = t.translations.find((tr) => tr.is_main);
      const fits = t.translations.find((tr) => tr.language === language);
      const data = { ...main?.data, ...fits?.data };
      return { id: t.id, title: data.title, language: (fits ?? main)?.language, data };
    });
  return [...found.filter((t) => t.language === language), ...found.filter((t) => t.language !== language)];
}

/** A finding as AXIOM would get it, with a template or without. */
export function compose(finding, template, fields) {
  if (!template) return { ...fit(finding.data, fields), left: [] };
  const { data, left } = fill(template.data, finding.values, fields);
  if (isEmpty(data.title)) data.title = finding.data.title;
  if (isEmpty(data.affected_components)) data.affected_components = finding.data.affected_components;
  return { ...fit(data, fields), left };
}
