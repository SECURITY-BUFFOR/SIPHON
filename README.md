<p align="center"><a href="https://siphon.securitybuffor.com"><img src=".github/banner.png" alt="SIPHON: authorized phishing campaigns, from the first email to the report"></a></p>

<p align="center">
  <a href="https://siphon.securitybuffor.com">Website</a> ·
  <a href="https://siphon.securitybuffor.com/docs/">Documentation</a> ·
  <a href="https://siphon.securitybuffor.com/docs/setup/installation/">Installation</a> ·
  <a href="https://siphon.securitybuffor.com/docs/first-campaign/">Your first campaign</a>
</p>

<p align="center"><a href="https://github.com/SECURITY-BUFFOR/SIPHON/actions/workflows/ci.yml"><img src="https://github.com/SECURITY-BUFFOR/SIPHON/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a></p>

SIPHON runs authorized phishing campaigns against a company's own staff and shows the company who gave away what. It is made
for security consultants and internal security teams. You host it yourself, and all data stays on your server.

> [!IMPORTANT]
> Use SIPHON only for tests that the company has approved in writing. It asks for the signed authorization, the allowed email
> domains and the dates, and sends nothing outside of them.

![Results of a campaign: how far people went and how fast](.github/results.png)

<p align="center"><sub>All people, companies and numbers in the pictures are invented.</sub></p>

## What it does

### Prepare

- **[Scenarios](https://siphon.securitybuffor.com/docs/scenarios/pages/).** An email and the pages behind its link, such as a
  questionnaire, a sign-in page and an explanation. Rules lead people on by what they answered, or by their department and position.
- **[QR codes and attachments](https://siphon.securitybuffor.com/docs/scenarios/attachments/).** Everybody gets a code or a file of
  their own: Word, Excel, PowerPoint, PDF, web page, drawing or calendar invitation. Design them on their pages, or bring your own.
  SIPHON shows who scanned or opened one. The files only load a picture or open a link, and those with macros are refused.
- **[Page editor](https://siphon.securitybuffor.com/docs/scenarios/editor/).** Import a saved web page or email and change it by
  clicking on it, or in its HTML, styles and scripts. Keep parts of it as blocks for other pages.
- **[Library](https://siphon.securitybuffor.com/docs/scenarios/library/).** Keep good scenarios for all your clients, and find
  them by tags such as Awareness or Phishing. Before one leaves a company, SIPHON lists where it still names the client.
- **[People](https://siphon.securitybuffor.com/docs/campaigns/people/).** Lists by hand or from CSV files. Every column can be used
  in emails and on pages.

![The page editor: the page in the middle, blocks on the left, and its fields on the right with the box "Do not collect passwords"](.github/editor.png)

### Send

- **[Scope](https://siphon.securitybuffor.com/docs/campaigns/engagements/).** Domains, dates and the signed authorization are
  checked when a campaign starts and again right before each email. One button stops everything.
- **[Campaigns](https://siphon.securitybuffor.com/docs/campaigns/campaigns/).** Emails go out over several days and in random order,
  on request only in working hours. SIPHON says what is missing before the start and sends you a test.
- **[Headers](https://siphon.securitybuffor.com/docs/campaigns/senders/#headers).** Emails carry a header by which the client
  recognises the test. You can change it, take it off, and add others.
- **[Visitors](https://siphon.securitybuffor.com/docs/campaigns/visitors/).** Choose from which networks and countries the pages
  open, and what everybody without a link sees: "Not found", a page of your own, another website or any answer you write.

### Passwords

- **[Without collecting them](https://siphon.securitybuffor.com/docs/scenarios/fields/#without-collecting-passwords).** Tick one box,
  and whole passwords never reach your server. A script on the page, which you can read and change, shortens them before they are
  sent: of `Summer2024!` only `S***!***11` leaves the browser, the first and last character and the length. If a browser runs no
  scripts, the agent shortens the password before it stores or passes on anything.
- **[Real or not](https://siphon.securitybuffor.com/docs/results/passwords/).** People type invented passwords, too. If the client
  agrees to collect them, reviewers decide which ones were real, so the report counts the ones that matter.
- **Only for reviewers.** They need a second factor to open a password, and the audit log keeps who opened whose. Everybody else gets
  only the first and last character and the length.

### Results

- **[How far and how fast](https://siphon.securitybuffor.com/docs/results/results/).** Who opened, clicked, scanned, answered and
  gave a password, how soon after the email, and by department. Links that mail servers and security programs open are left out.
- **[Reported emails](https://siphon.securitybuffor.com/docs/results/reports/).** SIPHON finds them in the
  [mailbox of the client](https://siphon.securitybuffor.com/docs/campaigns/reported-emails/), over IMAP or at Microsoft 365, and
  shows how fast the first warning came. You can also enter them from `.eml`, `.msg` and CSV files, or by hand.
- **[Comparison](https://siphon.securitybuffor.com/docs/results/compare/).** Several campaigns of a company side by side.
- **[Files](https://siphon.securitybuffor.com/docs/results/save/).** Excel and CSV with every answer, by person or without names.
- **[Report](https://siphon.securitybuffor.com/docs/axiom/import/).** A plugin brings findings in English or Polish, the numbers and
  the flow graph of each scenario into [AXIOM](https://github.com/SECURITY-BUFFOR/AXIOM). SIPHON hands out the plugin and a
  [design for the report](https://axiom.securitybuffor.com/designs/#social-engineering).

### Accounts and data

- **Sign-in.** With a password, or single sign-on through your own provider with OpenID Connect. Second factors are authenticator
  apps, security keys and backup codes.
- **[Roles](https://siphon.securitybuffor.com/docs/setup/users/).** Managers create companies and choose who works on them,
  operators run campaigns, reviewers see passwords, viewers see results. A client's own staff can have accounts that see only
  their company.
- **Audit log.** Who did what and when. Its entries are chained, so a changed or missing one is noticed.
- **Encryption.** People, answers, passwords and uploaded files are encrypted on the server. The agent encrypts what people type,
  and only the server can read it.
- **[Backups](https://siphon.securitybuffor.com/docs/setup/backups/).** An encrypted one every night, and one more when a campaign
  starts. SIPHON never deletes evidence by itself.

## Install

You need a Linux server with 2 CPU cores and 4 GB of memory, and Docker 25 or newer with its Compose and buildx plugins. The
script checks Docker first and offers to install it: Debian and Ubuntu often have an older one.

```sh
git clone https://github.com/SECURITY-BUFFOR/SIPHON.git siphon && cd siphon
deploy/install.sh --proxy
```

It asks for the name under which people open SIPHON and for the first administrator, builds the image and starts everything,
with an HTTPS proxy in front. The
[installation guide](https://siphon.securitybuffor.com/docs/setup/installation/) explains certificates, your own reverse proxy,
updates and backups.

Administrators see an alert when a new version is out, with the command that installs it. It makes a backup first.
[CHANGELOG.md](CHANGELOG.md) says what is new.

## How it works

```
your team ──▶ SIPHON ──▶ mail server ──▶ staff
                 ▲                         │ link
                 └──────── agent ◀─────────┘
```

- **The server** has the web interface, holds all data and sends the emails. Only your team has to reach it.
- **An agent** serves the pages from another machine. It connects to the server by itself, hands over what people type, encrypted,
  and deletes it. If the connection breaks, it goes on and delivers later. It installs no service and never starts by itself, and
  `sudo siphon-agent uninstall` removes it from its machine.

It is written in Rust and Vue and keeps its data in PostgreSQL.

## Development

You need stable Rust, Node.js 22 and Docker.

```sh
scripts/dev.sh siphon user create --username admin --superuser    # the first account
scripts/dev.sh                                                    # https://localhost:8100
scripts/test.sh                                                   # formatting, clippy and all Rust tests
scripts/e2e.sh                                                    # the web app in a browser
scripts/install-test.sh                                           # installs, updates and restores in containers
```

[Development](https://siphon.securitybuffor.com/docs/development/) says where everything is, and
[CONTRIBUTING.md](CONTRIBUTING.md) how to report problems and suggest changes.

Found a vulnerability? Please report it privately, as [SECURITY.md](SECURITY.md) says.

## Licence

SIPHON is free software under the GNU Affero General Public License v3.0 or later, see [LICENSE](LICENSE).
Copyright (c) 2025–2026 SECURITY-BUFFOR (and contributors, see [AUTHORS](AUTHORS) / file headers).

- **Trademarks:** **SIPHON**, **AXIOM**, **SECURITY-BUFFOR**, and related logos are trademarks of their respective owners. The AGPL-3.0-or-later licence does not grant rights to use these names or logos in a way that implies endorsement or affiliation with modified versions.
- **Modifications & attribution:** Modified copies and network services must preserve existing copyright and licence notices, mark modified files, and keep attribution in accordance with AGPL-3.0-or-later.
- **Third-party data:** Country/IP geolocation data uses [IP Geolocation by DB-IP](https://db-ip.com) (CC BY 4.0).
- **Third-party fonts:** Attachments use [Liberation](https://github.com/liberationfonts/liberation-fonts) and [Carlito](https://github.com/googlefonts/carlito) (SIL Open Font License 1.1).
