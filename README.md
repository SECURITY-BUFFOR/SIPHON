<p align="center"><a href="https://siphon.securitybuffor.com"><img src=".github/banner.png" alt="SIPHON: authorized phishing campaigns, from the first email to the report"></a></p>

<p align="center">
  <a href="https://siphon.securitybuffor.com">Website</a> ·
  <a href="https://siphon.securitybuffor.com/docs/">Documentation</a> ·
  <a href="https://siphon.securitybuffor.com/docs/setup/installation/">Installation</a> ·
  <a href="https://siphon.securitybuffor.com/docs/first-campaign/">Your first campaign</a>
</p>

SIPHON runs authorized phishing campaigns against a company's own staff and shows the company who gave away what. It is made
for security consultants and internal security teams. You host it yourself, and all data stays on your server.

> [!IMPORTANT]
> Use SIPHON only for tests that the company has approved in writing. It asks for the signed authorization, the allowed email
> domains and the dates, and sends nothing outside of them.

![Results of a campaign: how far people went and how fast](.github/results.png)

<p align="center"><sub>All people and numbers in the picture are invented.</sub></p>

## What it does

- **Scenarios.** An email and the pages behind its link, such as a questionnaire, a sign-in page and an explanation. Rules lead
  people on by what they answered, or by their department and position. A library keeps scenarios for all your clients.
- **Page editor.** Import a web page and change it by clicking on it, or in its HTML, styles and scripts.
- **Scope.** Domains, dates and the authorization are checked when a campaign starts and again right before each email. One button
  stops everything.
- **Review of passwords.** People type invented passwords. Reviewers decide which ones were real. If the client does not want
  passwords collected, only the first and last character and the length leave the browser.
- **Results.** Who opened, clicked, answered and reported, how fast, and by department. Excel and CSV files, with or without names.
- **Reports.** A plugin brings findings, numbers and the flow graph of each scenario into
  [AXIOM](https://github.com/SECURITY-BUFFOR/AXIOM). SIPHON hands it out [ready to unpack](https://siphon.securitybuffor.com/docs/axiom/import/),
  together with a [design for the report](https://axiom.securitybuffor.com/designs/#social-engineering).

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

## How it works

```
your team ──▶ SIPHON ──▶ mail server ──▶ staff
                 ▲                         │ link
                 └──────── agent ◀─────────┘
```

- **The server** has the web interface, holds all data and sends the emails. Only your team has to reach it.
- **An agent** serves the pages from another machine. It connects to the server by itself, hands over what people type, encrypted,
  and deletes it. `sudo siphon-agent uninstall` removes it from its machine.

It is written in Rust and Vue and keeps its data in PostgreSQL. Sensitive data is encrypted.

## Development

You need stable Rust, Node.js 22 and Docker.

```sh
scripts/dev.sh siphon user create --username admin --superuser    # the first account
scripts/dev.sh                                                    # https://localhost:8100
scripts/test.sh                                                   # formatting, clippy and all Rust tests
scripts/e2e.sh                                                    # the web app in a browser
scripts/install-test.sh                                           # installs, updates and restores in containers
```

[Development](https://siphon.securitybuffor.com/docs/development/) says where everything is.

## Licence

SIPHON is free software under the GNU Affero General Public License v3.0 or later, see [LICENSE](LICENSE). Data of countries:
[IP Geolocation by DB-IP](https://db-ip.com), CC BY 4.0.
