// The page "SIPHON" of a project: connect the account, choose campaigns, and import their findings and
// numbers into the project.
import { axiom, siphon } from './api.js';
import { count, el, preview } from './dom.js';
import { compose, isEmpty, templatesFor } from './findings.js';
import { isBlank, isSame, numbersFor } from './numbers.js';

const project = encodeURIComponent(new URLSearchParams(location.search).get('projectId') ?? '');
const page = document.getElementById('page');
/** More than these are too many for one finding. */
const CAMPAIGNS_MAX = 12;
const TAGS = ['clicked', 'service', 'codes', 'reuse', 'short', 'data', 'reporting'].map((tag) => `siphon:${tag}`);

const status = (text) => el('p', { class: 'ax-status', role: 'status' }, text);
const alert = (text) => el('p', { class: 'ax-status is-error', role: 'alert' }, text);
const day = (time) => new Date(time).toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric' });
const sameTitle = (title) => String(title ?? '').trim().replace(/\s+/g, ' ').toLowerCase();

/** Opens the page anew. A problem stays there until somebody tries again. */
async function begin() {
  page.replaceChildren(status('Loading…'));
  try {
    const [me, own] = await Promise.all([siphon('me'), axiom(`pentestprojects/${project}/`)]);
    if (!me.connected) return showConnect(me);
    const tags = TAGS.map((tag) => `&tag=${tag}`).join('');
    const known = { me, project: own };
    const [design, templates, engagements] = await Promise.all([
      axiom(`projecttypes/${own.project_type}/`),
      axiom(`findingtemplates/?ordering=-usage&page_size=1000${tags}`),
      siphon('engagements'),
      refresh(known),
    ]);
    showFindings(Object.assign(known, { fields: design.finding_fields, design: design.report_sections ?? [], templates: templates.results, engagements }));
  } catch (e) {
    page.replaceChildren(alert(e.message), el('p', {}, el('button', { type: 'button', class: 'ax-btn', onclick: begin }, 'Try again')));
  }
}

/** Reads again what the project has. */
async function readFindings(known) {
  known.findings = await axiom(`pentestprojects/${project}/findings/`);
}

async function readReport(known) {
  const sections = await axiom(`pentestprojects/${project}/sections/`);
  known.report = Object.assign({}, ...sections.map((s) => s.data));
}

/** The same, and which of that SIPHON knows. */
async function refresh(known) {
  const noted = siphon(`projects/${project}/findings`);
  [known.noted] = await Promise.all([noted, readFindings(known), readReport(known)]);
}

// ---- the account ----

function showConnect(me) {
  const security = /^https?:\/\//.test(me.address) ? new URL('/users/self/security', me.address).href : undefined;
  const code = el('input', { type: 'text', id: 'code', autocomplete: 'off', spellcheck: 'false', autocapitalize: 'none', placeholder: 'abcd-efgh-ijkl', 'aria-describedby': 'code-problem' });
  const problem = el('p', { class: 'ax-status is-error', id: 'code-problem', role: 'alert' });
  const button = el('button', { class: 'ax-btn ax-btn--primary' }, 'Connect');
  const connect = async (event) => {
    event.preventDefault();
    if (isEmpty(code.value)) return code.focus();
    button.disabled = true;
    problem.textContent = '';
    try {
      await siphon('connection', 'POST', { code: code.value });
      await begin();
    } catch (e) {
      problem.textContent = e.message;
      button.disabled = false;
      code.focus();
    }
  };
  page.replaceChildren(
    el(
      'section',
      { class: 'ax-card' },
      el('h2', {}, 'Connect your SIPHON account'),
      el('p', {}, 'You see here what you may see in SIPHON. Get a code there under Profile, Security, and type it in. It is valid for 10 minutes. You do this only once.'),
      security && el('p', {}, el('a', { href: security, target: '_blank', rel: 'noopener noreferrer' }, 'Open SIPHON')),
      el(
        'form',
        { onsubmit: connect },
        el('label', { class: 'ax-field code' }, el('span', {}, 'Code'), code),
        button,
        problem,
      ),
    ),
  );
}

async function disconnect(event) {
  event.target.disabled = true;
  try {
    await siphon('connection', 'DELETE');
    await begin();
  } catch (e) {
    page.prepend(alert(e.message));
    event.target.disabled = false;
  }
}

// ---- campaigns ----

function showFindings(known) {
  const { me, project: own, engagements, noted } = known;
  const account = el(
    'p',
    { class: 'account ax-muted' },
    `Connected as ${me.username}`,
    el('button', { type: 'button', class: 'link', onclick: disconnect }, 'Disconnect'),
  );
  const finished = own.readonly && el('p', { class: 'hint' }, 'This project is finished. Reopen it in AXIOM to add findings.');
  if (!engagements.length) {
    const nothing = 'SIPHON has no campaign with results for you. You see campaigns that have started, of companies in which you have a role.';
    return page.replaceChildren(account, el('p', { class: 'ax-card' }, nothing));
  }

  const review = el('div', {});
  const campaigns = el('div', {});
  const list = el('select', { id: 'engagement' }, el('option', { value: '', disabled: true, selected: true }, 'Choose an engagement'));
  const companies = new Map();
  for (const e of engagements) {
    if (!companies.has(e.company.id)) companies.set(e.company.id, el('optgroup', { label: e.company.name }));
    companies.get(e.company.id).append(el('option', { value: e.id }, e.name));
  }
  list.append(...companies.values());
  const chosen = () => engagements.find((e) => e.id === list.value);
  const show = () => {
    campaigns.replaceChildren(chosen() ? campaignList(chosen(), known, review) : '');
  };
  list.addEventListener('change', show);
  // The one that this project is about already, or the only one there is. The newest is the first.
  const last = noted.map((n) => n.engagement).find((id) => engagements.some((e) => e.id === id));
  list.value = last ?? (engagements.length === 1 ? engagements[0].id : '');

  const choice = el('section', { class: 'ax-card' }, el('h2', {}, '1. Choose campaigns'), el('label', { class: 'ax-field' }, el('span', {}, 'Engagement'), list), campaigns);
  page.replaceChildren(...[account, finished, choice, review].filter(Boolean));
  show();
}

function campaignList(engagement, known, review) {
  // Only the answer to the last question counts.
  let asked = 0;
  const load = async () => {
    const mine = ++asked;
    const ids = boxes.filter((box) => box.checked).map((box) => box.value);
    if (!ids.length) return review.replaceChildren(el('p', { class: 'ax-status' }, 'Choose at least one campaign.'));
    review.replaceChildren(status('Loading…'));
    let shown;
    try {
      const [offer] = await Promise.all([siphon(`engagements/${engagement.id}/findings?campaigns=${ids.join(',')}&language=${encodeURIComponent(known.project.language ?? '')}`), refresh(known)]);
      shown = new Review(engagement, offer, known).node;
    } catch (e) {
      if (e.code === 'axiom-not-connected') return begin();
      shown = alert(e.message);
    }
    if (mine === asked) review.replaceChildren(shown);
  };
  const boxes = engagement.campaigns.map((c, n) => {
    const box = el('input', { type: 'checkbox', value: c.id, onchange: load });
    box.checked = n < CAMPAIGNS_MAX;
    return box;
  });
  const lines = engagement.campaigns.map((c, n) => {
    const when = `${day(c.started_at)}${c.ended_at ? '' : ', still running'}`;
    return el('label', { class: 'ax-check' }, boxes[n], el('span', {}, c.name, ' ', el('span', { class: 'ax-muted' }, when)));
  });
  void load();
  return el('fieldset', {}, el('legend', {}, 'Campaigns'), lines);
}

// ---- findings ----

class Review {
  constructor(engagement, offer, known) {
    this.engagement = engagement;
    this.known = known;
    this.isBusy = false;
    this.rows = offer.findings.map((finding) => new Row(finding, engagement, known, () => this.update()));
    const parts = numbersFor(offer.report, known.design);
    this.numbers = parts.length ? new Numbers(parts, offer.report.siphon_people, known, () => this.update()) : null;
    this.result = el('div', { class: 'result' });
    this.button = el('button', { type: 'button', class: 'ax-btn ax-btn--primary', onclick: () => this.import() });
    const { to_decide } = offer;
    const wait = to_decide === 1 ? '1 password still waits for a decision' : `${to_decide} passwords still wait for a decision`;
    const all = [this.numbers, ...this.rows].filter(Boolean);
    this.node = el(
      'section',
      { class: 'ax-card' },
      el('h2', {}, '2. Choose what to import'),
      to_decide > 0 && el('p', { class: 'hint' }, `${wait}. Decide in SIPHON first if the numbers are to be final.`),
      all.length > 0 && el('ul', { class: 'findings' }, all.map((row) => row.node)),
      offer.notes.map((note) => el('p', { class: 'ax-muted note' }, note)),
      this.rows.length > 0 && el('p', { class: 'ax-muted note' }, 'SIPHON gives no rating. It comes from your template, or you set it in AXIOM.'),
      !this.numbers && el('p', { class: 'ax-muted note' }, 'The design of this project has no fields for the numbers of campaigns, so only findings are imported.'),
      all.length > 0 && el('div', { class: 'footer' }, this.result, this.button),
    );
    this.update();
  }

  get chosen() {
    return this.rows.filter((row) => row.box.checked);
  }

  update() {
    const what = named(this.chosen.length, this.numbers?.box.checked);
    this.button.textContent = what ? `Import ${what}` : 'Import';
    this.button.disabled = !what || this.isBusy || this.known.project.readonly;
    this.numbers?.enable(!this.isBusy);
    for (const row of this.rows) row.enable(!this.isBusy);
    // Another choice would take this one away before it is done.
    for (const choice of page.querySelectorAll('#engagement, fieldset input, .account button')) choice.disabled = this.isBusy;
  }

  /** AXIOM may have created a finding although its answer never came. */
  async lookFor(rows) {
    await readFindings(this.known);
    for (const row of rows) row.lookFor();
  }

  async import() {
    const what = [this.chosen.length, this.numbers?.box.checked];
    this.isBusy = true;
    this.update();
    try {
      if (this.numbers?.box.checked) {
        this.result.replaceChildren(status('Importing the numbers…'));
        await this.numbers.import();
      }
      if (what[0]) await this.create(what);
      else this.done(what);
    } catch (e) {
      this.result.replaceChildren(alert(`The numbers were not imported: ${e.message}`));
    } finally {
      this.isBusy = false;
      this.update();
    }
  }

  done([n, hasNumbers]) {
    const text = `${named(n, hasNumbers).replace(/^t/, 'T')} ${n === 1 && !hasNumbers ? 'is' : 'are'} in the project now. `;
    const link = el('a', { href: `/projects/${project}/reporting`, target: '_top' }, 'Open the report');
    this.result.replaceChildren(el('p', { class: 'ax-status is-ok', role: 'status' }, text, link));
  }

  /** One after the other. What is there stays there, and trying again goes on where it stopped. */
  async create(what) {
    const rows = this.chosen;
    for (const row of rows) row.isDone = false;
    let row = rows[0];
    try {
      if (rows.some((r) => r.tried)) await this.lookFor(rows);
      for (const [n, next] of rows.entries()) {
        row = next;
        this.result.replaceChildren(status(`Importing finding ${n + 1} of ${rows.length}…`));
        await row.create();
      }
      this.done(what);
    } catch (e) {
      const isSure = await this.lookFor(rows).then(() => true, () => !row.tried);
      const there = rows.filter((r) => r.isDone || r.made).length;
      const missing = isSure ? `"${row.title}" was not created` : `It is not known whether "${row.title}" was created`;
      const what = row.made ? `SIPHON has not noted "${row.title}" yet` : missing;
      this.result.replaceChildren(alert(`${there} of ${are(rows.length, there)} in the project. ${what}: ${e.message} Nothing is created twice when you try again.`));
    }
  }
}

/** "2 findings and the numbers" */
const named = (n, hasNumbers) => [n > 0 && count(n, 'finding'), hasNumbers && 'the numbers'].filter(Boolean).join(' and ');

/** The numbers of the campaigns, for the fields that the design has. */
class Numbers {
  constructor(parts, people, known, changed) {
    this.parts = parts;
    this.known = known;
    const id = 'numbers-of-campaigns';
    this.box = el('input', { type: 'checkbox', 'aria-labelledby': id, onchange: changed });
    this.chip = el('span', { class: 'chip', hidden: true });
    this.warning = el('div', { class: 'warnings' });
    const { sent, clicked, gave, real } = people;
    const line = `${sent} ${sent === 1 ? 'person was' : 'people were'} sent an email, ${clicked} opened the link, ${gave} gave a password, ${real} of them a real one`;
    this.node = el(
      'li',
      {},
      el('label', { class: 'pick' }, this.box),
      el('div', {}, el('span', { class: 'title', id }, 'Numbers of the campaigns'), this.chip, el('p', { class: 'line' }, line), this.warning),
    );
    this.show();
    this.box.checked = this.chip.hidden;
  }

  /** What the report has already, compared with these. */
  show() {
    const all = this.parts.flatMap(({ data }) => Object.entries(data));
    const isThere = all.every(([id, value]) => isSame(value, this.known.report[id]));
    const isOther = !isThere && all.some(([id]) => !isBlank(this.known.report[id]));
    this.chip.textContent = 'In the project';
    this.chip.hidden = !isThere;
    this.warning.replaceChildren(...(isOther ? [el('p', {}, 'The report has other numbers. These would replace them.')] : []));
  }

  enable(isOn) {
    this.box.disabled = !isOn;
  }

  /** Fields that are not among these stay as they are. */
  async import() {
    for (const { id, data } of this.parts) {
      const section = await axiom(`pentestprojects/${project}/sections/${encodeURIComponent(id)}/`, 'PATCH', { data });
      Object.assign(this.known.report, section.data);
    }
    this.show();
    this.box.checked = false;
  }
}

const are = (n, there = n) => `${count(n, 'finding')} ${there === 1 ? 'is' : 'are'}`;

class Row {
  constructor(finding, engagement, known, changed) {
    this.finding = finding;
    this.engagement = engagement;
    this.known = known;
    this.templates = templatesFor(known.templates, finding.tag, known.project.language);
    this.template = this.templates[0];
    /** The id of the finding in AXIOM, once it is there. */
    this.made = null;
    /** The title that was sent to AXIOM, and which findings the project had before. */
    this.tried = null;
    /** Whether SIPHON knows of it, too. */
    this.isDone = false;

    const id = `finding-${finding.key.replace(':', '-')}`;
    this.box = el('input', { type: 'checkbox', 'aria-labelledby': id, onchange: changed });
    this.name = el('span', { class: 'title', id });
    this.chip = el('span', { class: 'chip', hidden: true });
    this.warnings = el('div', { class: 'warnings' });
    this.text = el('div', { class: 'text' });
    this.node = el(
      'li',
      {},
      el('label', { class: 'pick' }, this.box),
      el('div', {}, this.name, this.chip, el('p', { class: 'line' }, finding.line), this.templates.length > 0 && this.choice(), this.warnings, el('details', {}, el('summary', {}, 'Read the text'), this.text)),
    );
    this.show();

    const isThere = new Set(known.findings.map((f) => f.id));
    const isNoted = known.noted.some((n) => n.key === finding.key && n.engagement === engagement.id && isThere.has(n.finding));
    const isTyped = known.findings.some((f) => sameTitle(f.data?.title) === sameTitle(this.title));
    if (isNoted) this.mark('In the project');
    else if (isTyped) this.mark('The project has one with this title');
    this.box.checked = finding.chosen && !isNoted && !isTyped;
  }

  choice() {
    const list = el(
      'select',
      {},
      this.templates.map((t) => el('option', { value: t.id }, `Template: ${t.title}${t.language === this.known.project.language ? '' : ` (${t.language})`}`)),
      el('option', { value: '' }, 'SIPHON'),
    );
    list.addEventListener('change', () => {
      this.template = this.templates.find((t) => t.id === list.value);
      this.show();
    });
    this.list = list;
    return el('label', { class: 'choice' }, el('span', {}, 'Text'), list);
  }

  mark(text) {
    this.chip.textContent = text;
    this.chip.hidden = false;
  }

  enable(isOn) {
    this.box.disabled = !isOn;
    if (this.list) this.list.disabled = !isOn;
  }

  show() {
    const { fields } = this.known;
    const { data, left, lost } = compose(this.finding, this.template, fields);
    this.data = data;
    this.title = data.title;
    this.name.textContent = data.title;
    const warnings = left.map((name) => {
      const why = name.slice(1, -1) in this.finding.values ? 'it is too long for a field of one line' : 'SIPHON does not know it here';
      return `"${name}" stays in the text, because ${why}.`;
    });
    if (lost.length) warnings.push(`The design of this project has no field for: ${lost.join(', ')}.`);
    const open = fields.filter((f) => ['string', 'markdown'].includes(f.type) && isEmpty(data[f.id]) && !isEmpty(f.default));
    if (open.length) warnings.push(`This text has nothing for: ${open.map((f) => f.label).join(', ')}. AXIOM puts in what the design says there.`);
    this.warnings.replaceChildren(...warnings.map((text) => el('p', {}, text)));
    const parts = fields.filter((f) => f.id !== 'title' && !isEmpty(data[f.id]));
    this.text.replaceChildren(...parts.flatMap((f) => [el('h3', {}, f.label), ...shown(data[f.id], f)]));
  }

  is(made) {
    this.made = made;
    this.tried = null;
    this.mark('In the project');
  }

  lookFor() {
    if (!this.tried) return;
    const { title, before } = this.tried;
    const found = this.known.findings.find((f) => !before.has(f.id) && sameTitle(f.data?.title) === sameTitle(title));
    if (found) this.is(found.id);
  }

  /** Creates the finding in AXIOM and tells SIPHON. Each of the two happens once. */
  async create() {
    const { template, data } = this;
    if (!this.made) {
      this.tried = { title: this.title, before: new Set(this.known.findings.map((f) => f.id)) };
      const findings = `pentestprojects/${project}/findings/`;
      const made = template
        ? await axiom(`${findings}fromtemplate/`, 'POST', { template: template.id, template_language: template.language, data })
        : await axiom(findings, 'POST', { data });
      this.known.findings.push(made);
      this.is(made.id);
    }
    const { engagement, finding, known } = this;
    await siphon(`projects/${project}/findings`, 'POST', { engagement: engagement.id, key: finding.key, finding: this.made, project: known.project.name.slice(0, 500) });
    // From here on it would be another one.
    this.made = null;
    this.box.checked = false;
    this.isDone = true;
  }
}

function shown(value, field) {
  if (Array.isArray(value)) return [el('ul', {}, value.map((v) => el('li', {}, field?.items?.type === 'object' ? shown(v, field.items) : String(v))))];
  if (value && typeof value === 'object') {
    const parts = (field?.properties ?? []).filter((f) => !isEmpty(value[f.id]));
    return parts.flatMap((f) => [el('p', {}, el('strong', {}, f.label)), ...shown(value[f.id], f)]);
  }
  return field?.type === 'markdown' ? preview(value) : [el('p', {}, String(value))];
}

void begin();
