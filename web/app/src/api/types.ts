export type UserShort = {
  id: string;
  username: string;
  name: string;
  color: string;
  title_before: string | null;
  first_name: string | null;
  middle_name: string | null;
  last_name: string | null;
  title_after: string | null;
  is_active: boolean;
};

export type CompanyRole = 'manager' | 'operator' | 'reviewer' | 'viewer';

export type User = UserShort & {
  created: string;
  updated: string;
  last_login: string | null;
  email: string | null;
  phone: string | null;
  mobile: string | null;
  must_change_password: boolean;
  scope: string[];
  /** Administrator of the whole installation. */
  is_superuser: boolean;
  is_library_editor: boolean;
  /** May create companies. */
  is_manager: boolean;
  is_mfa_enabled: boolean;
  has_password: boolean;
  can_login_local: boolean;
  can_login_sso: boolean;
  /** Only for the signed-in user. */
  companies?: { id: string; name: string; roles: CompanyRole[] }[];
};

export type AuthProvider = { type: 'local' | 'oidc' | 'remoteuser'; id: string; name: string };

export type ApiSettings = {
  auth_providers: AuthProvider[];
  default_auth_provider: string | null;
  default_reauth_provider: string | null;
  features: { forgot_password: boolean; backup: boolean };
  /** Only for signed-in users. */
  instance_tags?: string[];
  /** Only for administrators: the newer version, if there is one. */
  update?: { version: string; running: string; command: string } | null;
};

export type MfaMethod = { id: string; method_type: 'totp' | 'fido2' | 'backup'; is_primary: boolean; name: string };

export type ApiToken = { id: string; created: string; name: string; expire_date: string | null; last_used: string | null; admin_permissions_enabled: boolean; token?: string };

export type LoginResponse = { status: 'success' | 'mfa-required' | 'password-change-required'; mfa?: MfaMethod[]; first_login?: boolean };

export type Company = {
  id: string;
  name: string;
  colour: string;
  support_address: string;
  time_zone: string;
  logo: string | null;
  /** Of the signed-in user. */
  roles: CompanyRole[];
};

export type CompanyMember = { user: UserShort & { is_mfa_enabled?: boolean }; roles: CompanyRole[] };

export type Service = { id: string; name: string; kind: string; username_pattern: string; min_password_length: number | null };

export type PeopleListShort = { id: string; created: string; updated: string; name: string; people: number };
export type PeopleList = PeopleListShort & { company: { id: string; name: string; roles: CompanyRole[] } };
export type Person = { id: string; email: string; first_name: string; last_name: string; department: string; position: string; extra: Record<string, string> };
export type PersonPart = 'email' | 'first_name' | 'last_name' | 'department' | 'position' | 'extra' | 'ignore';
export type PeopleImport = {
  columns: { name: string; part: PersonPart; example: string }[];
  added: number;
  updated: number;
  unchanged: number;
  /** On the list, but not in the file. */
  absent: number;
  removed: number;
  refused: { line: number; reason: string }[];
  refused_count: number;
};

export type Encryption = 'starttls' | 'tls' | 'none';
export type Sender = {
  id: string;
  created: string;
  updated: string;
  name: string;
  host: string;
  port: number;
  encryption: Encryption;
  username: string;
  has_password: boolean;
  /** The client's own authority, trusted for this mail server. */
  authority: { name: string; until: string } | null;
  from_name: string;
  from_address: string;
  per_minute: number;
  /** In every email. */
  headers: MailHeader[];
};

/** Where a company collects suspicious emails. */
export type Mailbox = {
  address: string;
  folder: string;
  authority: Sender['authority'];
  read_at: string | null;
  /** So many emails in it could not be read. */
  left_out: number;
  problem: { text: string; since: string } | null;
  /** So many people reported an email according to it. */
  found: number;
  /** Whether it is read at the moment: only while an engagement with a started campaign is running. */
  reads: boolean;
} & (
  | { kind: 'imap'; host: string; port: number; encryption: Encryption; username: string; has_password: true }
  | { kind: 'microsoft'; tenant: string; app: string; has_secret: true }
);
export type MailboxCheck = { ok: boolean; message: string; found: number; tests: number };

export type EngagementStateName = 'incomplete' | 'upcoming' | 'running' | 'ended' | 'stopped';
export type MissingPart = 'domains' | 'dates' | 'approver' | 'authorization' | 'emergency_contact';

export type MailHeader = { name: string; value: string };

export type Engagement = {
  id: string;
  company: { id: string; name: string; roles: CompanyRole[] };
  name: string;
  state: EngagementStateName;
  missing: MissingPart[];
  domains: string[];
  /** Days, both included, in `time_zone`. */
  starts_on: string | null;
  ends_on: string | null;
  time_zone: string;
  scope_changed: string;
  approver: { name: string; role: string; contact: string };
  emergency_contact: { name: string; contact: string };
  stopped_at: string | null;
  stopped_by: UserShort | null;
  stop_reason: string | null;
  /** Every email of it carries this, unless it was taken off. */
  mark: MailHeader | null;
  /** Not to be served any more, but these did not say yet that they stopped. */
  unconfirmed_agents: { id: string; name: string; online: boolean; last_seen: string | null }[];
  /** From where people can open the pages; from everywhere when nothing is named. */
  visitors: { networks: string[]; countries: string[] };
};

/** What tells where addresses belong to. */
export type CountryData = {
  /** Of the countries in it. */
  codes: string[];
  type: string | null;
  built: string | null;
  /** `null` for the built-in data. */
  uploaded: string | null;
  problem: string | null;
};

/** As administrators see it. */
export type Agent = {
  id: string;
  created: string;
  name: string;
  /** Only for `companies`. */
  limited: boolean;
  companies: { id: string; name: string }[];
  public_address: string;
  seen_address: string | null;
  setup_expires: string | null;
  enrolled_at: string | null;
  online: boolean;
  last_seen: string | null;
  version: string;
  outdated: boolean;
  /** Too old to be told what to serve. */
  serves_nothing: boolean;
  /** Its clock minus the server's. */
  clock_offset_ms: number | null;
  ports: { port: number; problem: string | null }[];
  problems: string[];
  stopped_here: boolean;
  /** Results that SIPHON does not have yet, as far as the agent said. */
  held: number;
};

export type AgentSetup = { command: string; expires: string; certificate: 'trusted' | 'pinned' | 'unknown' };

/** As operators see it. */
export type AgentShort = { id: string; name: string; address: string; online: boolean };

export type NeutralKind = 'not_found' | 'page' | 'redirect' | 'answer';
export type WebAddress = {
  id: string;
  agent: AgentShort & { removed: boolean };
  host: string;
  port: number;
  https: boolean;
  url: string;
  certificate: { kind: 'none' | 'local' | 'own'; status: 'none' | 'waiting' | 'ready' | 'failed'; not_after: string | null; problem: string | null };
  /** What its test link shows instead of the test page. */
  test_scenario: { id: string; name: string } | null;
  /** What everybody gets who has no valid link: "Not found", the first page of a scenario, another website, or an answer with this status. `own`: an operator wrote its text. */
  neutral: { kind: NeutralKind; scenario: { id: string; name: string } | null; url: string | null; status: number | null; own: boolean };
  /** Links that nobody was given, as its agent counted them since it was started; `probed`: when somebody was last trying them out. */
  wrong_links: { count: number; since: string; probed: string | null } | null;
  /** What keeps it from working, as its agent said. */
  problem: string | null;
};

export type Authorization = { id: string; created: string; uploaded_by: UserShort | null; name: string; size: number; sha256: string; covers_scope: boolean };

/** What is stored of an answer. `masked_password`: only its first and last character and its length. */
export type Handling = 'keep' | 'record_only' | 'username' | 'password' | 'masked_password' | 'one_time_code';
export type StageField = { name: string; label: string; handling: Handling };
export type RuleTest = { is: 'empty' | 'not_empty' } | { is: 'equals' | 'contains' | 'matches'; value: string } | { is: 'one_of'; value: string[] };
export type RuleThen = { do: 'go_to'; stage: string } | { do: 'ask_again'; message: string } | { do: 'finish' };
/** What the lists of people say about somebody. */
export type Known = 'department' | 'position';
export type Rule = ({ field: string } | { person: Known }) & { test: RuleTest; then: RuleThen };
/** How many people have it. */
export type Group = { name: string; people: number };

/** A page of a scenario, without its text. */
export type StageShort = { id: string; name: string; slug: string; service: string | null; /** What it imitates as long as no service is chosen. */ service_kind: string | null; version: number; updated: string; fields: StageField[]; rules: Rule[]; /** Whether there is a report about its import. */ imported: boolean };
/** A page in its scenario: whether somebody can get there, and on without a rule. */
export type StageInOrder = StageShort & { reached: boolean; leads_on: boolean };
/** A part of a page or an email that somebody kept. */
export type OwnBlock = { id: string; name: string; /** The kind of its element. */ tag: string; library: boolean; can_change: boolean };
export type StageFile = { id: string; path: string; content_type: string; size: number };
/** `line` 0 is the whole page; `rule` counts from 0. */
export type PageProblem = { line: number; text: string; rule?: number | null; part?: EmailProblem['part']; attachment?: string | null };
export type Inspection = {
  inputs: (StageField & { kind: string; line: number })[];
  problems: PageProblem[];
  has_form: boolean;
  /** What browsers would load from other servers. */
  elsewhere: string[];
  files: string[];
};
export type ImportReport = { changed: string[]; missing: string[]; elsewhere: string[]; scripts: ({ code: string } | { address: string })[] };
export type Stage = StageShort & { scenario: string; html: string; report: ImportReport | null; inspection: Inspection; files: StageFile[] };

export type EmailShort = { id: string; subject: string; version: number; updated: string; imported: boolean };
/** The email of a scenario. An empty `text` is made from the HTML. */
export type Email = EmailShort & { scenario: string; html: string; text: string; attachments: Attachment[]; report: ImportReport | null; files: StageFile[] };
export type AttachmentKind = 'docx' | 'xlsx' | 'pptx' | 'pdf' | 'html' | 'svg' | 'ics' | 'own';
/** A file that comes with an email. Everybody gets one of their own. `file`: the path of one that somebody made themselves. */
export type Attachment = {
  id: string;
  kind: AttachmentKind;
  name: string;
  /** What stands in a file that is designed here. */
  html: string;
  paper: Paper;
  /** Of an invitation: its title, its text and what its link is called. */
  title: string;
  text: string;
  button: string;
  /** Whether it has a QR code with the link. */
  qrcode: boolean;
  file: string;
  /** Of an invitation: so many working days after the email, at this time, for so many minutes. */
  days: number;
  time: string;
  minutes: number;
};
/** What all pages of an attachment have in common. The margin is in millimetres, and the text in points. */
export type Paper = { size: 'a4' | 'a5' | 'letter' | 'wide' | 'slide'; sideways: boolean; margin: number; colour: string; font: 'arial' | 'calibri' | 'times' | 'courier'; text: number; ink: string };
/** An attachment as the server sees it while somebody designs it. Without `html` nobody can read it. */
export type AttachmentSeen = { html: string | null; problems: EmailProblem[]; tells: Tells; colour: string };
/** What SIPHON sees of an attachment. */
export type Tells = { opened: boolean; link: boolean; code: boolean };
export type EmailLink = { line: number; text: string; address: string };
/** `attachment`: the id of the one that it is about. */
export type EmailProblem = { part: 'subject' | 'html' | 'text' | 'attachment'; line: number; text: string; attachment?: string | null };
/** An email as the server sees it while somebody writes it. */
export type EmailSeen = { html: string | null; links: EmailLink[]; plain: string; problems: EmailProblem[]; tells: Record<string, Tells>; missing: string[]; elsewhere: string[]; colour: string };

export type Scenario = {
  id: string;
  /** `null` in the library. */
  company: { id: string; name: string; roles: CompanyRole[] } | null;
  /** Only in the library. */
  library: { can_change: boolean } | null;
  created: string;
  updated: string;
  name: string;
  description: string;
  /** Two letters, or empty. */
  language: string;
  tags: string[];
  /** Where people go after the last page; they stay on it without one. */
  redirect_url: string | null;
  /** Whose copy it is; other scenarios have none. */
  campaign: { id: string; name: string; state: CampaignStateName; engagement: { id: string; name: string } } | null;
  email: EmailShort | null;
  stages: StageInOrder[];
  missing: { stage: string | null; about: 'email' | 'page' | 'problems' | 'form' | 'service'; text: string }[];
};
/** As a list shows it. `asks` are the kinds of service whose passwords it asks for. */
export type ScenarioShort = { id: string; created: string; updated: string; name: string; description: string; language: string; tags: string[]; asks: string[]; pages: string[]; missing: number; /** How many fields its first page has, if there is one. */ fields_first: number | null };
/** Where a scenario names its company. Without a `stage` it is the email or the scenario itself. */
export type Mention = {
  stage: string | null;
  part: 'name' | 'tag' | 'end' | 'subject' | 'page' | 'text' | 'style' | 'address' | 'field' | 'rule' | 'file' | 'attachment';
  path: string | null;
  what: string;
  count: number;
  replaceable: boolean;
};
/** `seen` says which state of the scenario this is; `unread` are files that SIPHON cannot read, such as pictures. */
export type Mentions = { seen: string; mentions: Mention[]; unread: { stage: string | null; path: string | null; count: number }[] };
/** `page` is null for the email, for an address elsewhere and for a deleted page. `attachment` is the file with which it happened. */
export type TestEvent = {
  kind: 'opened' | 'visited' | 'submitted' | 'active' | 'asked_again' | 'finished' | 'refused' | 'scanned' | 'attachment_opened' | 'attachment_followed';
  page: string | null;
  attachment: string | null;
  deleted: boolean;
  at: string;
};

export type CampaignStateName = 'draft' | 'waiting' | 'running' | 'paused' | 'ended';
/** Something that a campaign needs before it can start. Without `required` it is a recommendation. */
export type CampaignCheck = {
  kind: 'engagement' | 'schedule' | 'people' | 'domains' | 'values' | 'email' | 'page' | 'problems' | 'form' | 'service' | 'address' | 'https' | 'agent' | 'certificate' | 'visitors' | 'open' | 'sender' | 'test_email' | 'qrcode';
  ready: boolean;
  required: boolean;
  text: string;
  /** The page that it is about. */
  stage: string | null;
};
export type Campaign = {
  id: string;
  company: { id: string; name: string; roles: CompanyRole[] };
  engagement: { id: string; name: string; state: EngagementStateName };
  created: string;
  updated: string;
  name: string;
  state: CampaignStateName;
  /** Its own copy. */
  scenario: { id: string; pages: number; email: boolean };
  lists: { id: string; name: string; people: number }[];
  /** Whether people stay out whose address the engagement does not cover. */
  leave_out: boolean;
  sender: { id: string; name: string; from_address: string } | null;
  address: { id: string; url: string; agent: string } | null;
  schedule: { date: string | null; time: string; days: number; hours: { from: string; to: string } | null; time_zone: string };
  close_links: boolean;
  picture: boolean;
  started_at: string | null;
  begins: string | null;
  paused: { since: string; why: 'operator' | 'stopped' | 'restored' | 'sender'; reason: string | null } | null;
  /** Why nobody can open its pages. */
  problem: string | null;
  ended_at: string | null;
  /** How many take part. */
  people: number | null;
  sending: { planned: number; on_its_way: number; sent: number; refused: number; unclear: number; next: string | null; last: string | null; /** Why the next one does not go out now. */ waits: string | null; /** No reports are counted from the mailbox since then. */ mailbox_fails_since: string | null; /** So many emails in the mailbox could not be read. */ mailbox_left_out: number } | null;
  link_origin: string | null;
  backup: 'made' | 'failed' | 'off' | null;
  version: number;
  version_since: string | null;
  /** Only for a draft that is looked at by itself. */
  checks?: CampaignCheck[];
};
export type CampaignVersion = { number: number; since: string; until: string };
export type Verdict = 'real' | 'not_real' | 'unsure';
/** That somebody typed a password. The password itself is asked for by itself. */
export type Attempt = {
  submission: string;
  position: number;
  at: string;
  label: string;
  username: string | null;
  /** All that was collected of the password, when the page leaves passwords out. */
  masked: string | null;
  hints: { fits_person: boolean | null; length: number; kinds: { lower: boolean; upper: boolean; digits: boolean; others: boolean } | null; typed_again: boolean; used_elsewhere: boolean; too_short: boolean };
  /** It came after the verdict, or after the review was closed. */
  new: boolean;
};
/** What one person typed for one service. */
export type ReviewEntry = {
  participation: string;
  person: { email: string; first_name: string; last_name: string; department: string; position: string };
  service: { id: string; name: string | null } | null;
  verdict: { verdict: Verdict; note: string; at: string; by: string } | null;
  to_decide: boolean;
  different: number;
  attempts: Attempt[];
};
export type Review = {
  state: 'open' | 'closed';
  steps: { step: 'closed' | 'reopened' | 'late'; at: string; by: string | null; reason: string | null }[];
  total: number;
  to_decide: number;
  /** When a second factor was checked, as long as that is recent enough to see a password. */
  second_factor: { at: string; until: string } | null;
  entries: ReviewEntry[];
};
/** How many people of a campaign did what. */
export type Compared = { sent: number; clicked: number; password: number; real: number; reported: number };
export type StartedCampaign = { id: string; name: string; engagement: { id: string; name: string }; started_at: string };
/** Campaigns of a company side by side, the first one first. */
export type Comparison = {
  /** All that have started, the newest first. */
  available: StartedCampaign[];
  /** `label`: the name, and the day when another one has the same name. `first_report`: seconds after the first email. */
  campaigns: (StartedCampaign & Compared & { label: string; first_report: number | null; to_decide: number })[];
  /** `null` for a campaign that sent this department nothing. */
  departments: { name: string | null; campaigns: (Compared | null)[] }[];
  /** Who gave a password in more than one of them, and in how many of them they got an email. */
  again: {
    total: number;
    people: { email: string; first_name: string; last_name: string; department: string; of: number; campaigns: { id: string; label: string; participation: string }[] }[];
  };
};

/** How far people went, in numbers. */
export type Results = {
  people: number;
  steps: { key: string; title: string; people: number }[];
  to_decide: number;
  finished: number;
  reported: number;
  passed_on: number;
  not_let_in: number;
  /** `null` when there was no QR code. */
  scanned: number | null;
  opened_a_file: number;
  /** `followed`: they used its link or its QR code. Without an `id` it is one that is gone. */
  attachments: { id: string | null; name: string; opened: number; followed: number }[];
  automatic: { visits: number; pictures: number; files: number };
  /** `sent` is empty for a page without a form. */
  pages: { id: string; name: string; opened: number; sent: number | null }[];
  departments: { name: string | null; people: number; clicked: number; password: number; real: number; reported: number }[];
  services: { id: string | null; name: string | null; password: number; real: number; not_real: number; unsure: number; to_decide: number }[];
  problems: { problem: string; count: number; text: string }[];
  not_given: number;
};
type Line = Record<'clicked' | 'password' | 'reported', number[]>;
/** How fast people were. Times are in seconds, and lines count the people so far. */
export type Pace = {
  /** These count from the first email of the campaign. */
  first_click: number | null;
  first_password: number | null;
  first_report: number | null;
  before_first_report: { clicked: number; password: number } | null;
  /** After their own email. */
  half_of_clicks: number | null;
  after_email: ({ seconds: number[] } & Line) | null;
  /** People who did something, but nobody knows how long after their email. */
  without_time: number;
  /** The first point is at `from`, each other one `step` seconds later. */
  days: ({ from: string; step: number } & Line) | null;
};
/** A question of a page that offers answers. */
export type Question = {
  stage: { id: string; name: string };
  label: string;
  /** People who sent a form with this question. */
  answers: number;
  choices: { text: string; people: number }[];
  /** They sent something that the page did not offer. */
  other: number;
  empty: number;
};
export type PasswordVerdict = Verdict | 'to_decide';
export type Participant = {
  id: string;
  email: string;
  first_name: string;
  last_name: string;
  department: string;
  position: string;
  /** For people. */
  reached: string;
  verdict: PasswordVerdict | null;
  reported: string | null;
  last: string | null;
};
export type TimelineLine = {
  at: string;
  kind: string;
  text: string;
  detail?: string | null;
  ip?: string;
  country?: string | null;
  program?: string;
  mark?: string | null;
  automatic: boolean;
};
export type Participation = {
  id: string;
  campaign: { id: string; name: string };
  engagement: { id: string; name: string };
  company: { id: string; name: string; roles: CompanyRole[] };
  person: Participant;
  timeline: TimelineLine[];
  /** There is more of it, by programs. */
  timeline_is_cut: boolean;
  given: { at: string; stage: { id: string; name: string }; answers: { label: string; handling: string; value: string | null; given: boolean }[] }[];
  passwords: { service: { id: string; name: string | null } | null; attempts: number; verdict: PasswordVerdict }[];
  /** `by`: who entered it, or the mailbox. `sent_by`: who sent the report in, if that is known. */
  reported: { at: string; how: 'by_hand' | 'file' | 'mailbox'; by: string; sent_by: string | null } | null;
};
/** What files say about who reported the email. */
export type ReportsFound = {
  /** `at` is missing when the files do not say when. */
  found: { id: string; email: string; first_name: string; last_name: string; at: string | null; sent_by: string | null; known: 'reported' | 'taken_back' | null }[];
  unknown: { file: string; why: string }[];
  unknown_total: number;
};
/** Somebody whose email did not simply go out. */
export type SendingProblem = { id: string; email: string; first_name: string; last_name: string; sending: 'planned' | 'refused' | 'unclear'; at: string | null; tries: number; reason: string | null };

/** How far the plugin for AXIOM is set up. */
export type AxiomSetup = {
  /** Where the plugin asks; null when nobody told SIPHON its own address. */
  url: string | null;
  has_key: boolean;
  /** The key is set in app.env. */
  read_only: boolean;
  last_call: string | null;
  problem: string | null;
  problem_at: string | null;
};
export type AxiomConnections = {
  available: boolean;
  /** `id` is the one of the user in AXIOM. */
  connections: { id: string; username: string; since: string; last_used: string }[];
};
