# Changelog

What changes for the people who use SIPHON and run its server. Versions follow
[semantic versioning](https://semver.org/). `deploy/update.sh` installs a new one, see
[Updates](https://siphon.securitybuffor.com/docs/setup/updates/).

## [Unreleased]

## [0.12.0] - 2027-01-01

**Update your agents, too**, before the first campaign with a QR code or an attachment: older ones cannot tell who scanned or
opened it, so such a campaign does not start with them. See
[Update an agent](https://siphon.securitybuffor.com/docs/agents/updates/).

### Added
- QR codes in emails. The block **QR code** or `{{ qrcode }}` shows everybody a code with their own link, beside a normal link or
  in place of it.
- Attachments that tell whether somebody opened them: Word, Excel, PowerPoint, PDF, web pages, SVG drawings and calendar
  invitations. Everybody gets a file of their own, with their name, their link or a QR code in it.
- An editor for attachments, with sheets of paper in the middle. The link, the QR code, pictures and boxes stand in the text or
  are dragged anywhere on the page, to the millimetre. Fonts, colours, borders, tables, columns, several pages, paper size and
  margins can be set. It begins with a letter, an invoice, a notice with a QR code, a voucher or an almost empty page. You can
  also bring a file that you made yourself.
- Who scanned a code and who opened or used an attachment stands in the results, in Excel and CSV files, and in AXIOM, with a
  finding of its own. Files that mail servers and security programs open are left out.
- **About**, at the bottom of the navigation, leads to the documentation and to who made SIPHON.
- SIPHON says before the start when a rule about networks or countries would keep out phones that scan a QR code.

### Changed
- The report design for AXIOM has fields for QR codes and attachments. Download the design and the plugin again to use them.
- Whoever gets a new password from an administrator chooses another one when they sign in.
- A setting that cannot be used, and encryption keys without one that new data can be encrypted with, stop the start with a
  message. Until now they were ignored. `siphon check` shows it, too.

### Fixed
- In saved files, "Opened the email" no longer says that it happened on the website at the end.
- A stop reaches agents at once, also while they are loading large pages and pictures, and long transfers no longer end their
  connection.
- Uploads work behind a proxy that says the name in `X-Forwarded-Host`.
- Addresses of clients are read from `X-Forwarded-For` also when the proxy adds a port.
- A stop also holds on an agent whose disk is slow or that is still working on something else.
- Over a slow line, a large page or picture may take two minutes to reach an agent. Before, it was cut after one and began
  again.
- When new pages cannot be fetched yet, an agent goes on with the ones it has, also after a restart.
- A form that somebody sends after the end of a campaign that closes its links is no longer kept.
- An agent whose disk is full no longer sends the same results again and again, and a result that it cannot read no longer holds
  up all others. Problems with either are shown at the agent.
- Damaged or late pages are always fetched again.
- Agents answer over IPv4 also on machines that keep IPv4 and IPv6 apart.
- Backups can be restored also when a password review was closed or reopened before.
- A campaign no longer waits until the next restart when the database was away just as the backup at its start was ready.
- Settings are saved all together or not at all, and only with their entry in the audit log. With several servers, each also learns
  about changes that were made while its connection to Redis was down.
- When a session ends while a page is open, SIPHON says so and leads back in. What was typed there and not saved stays.
- What an administrator changed last about a user is saved, also when they leave the page at once or take a change back while it is
  being saved. The form for the next new user begins empty.
- Pressing Enter twice no longer makes two lists, engagements, agents or library entries, or two backups.
- When something cannot be removed or read, SIPHON says so: before, the question just stayed open, and ways to sign in that could
  not be read were shown as "None".
- The page editor also asks about text that is still being typed when somebody leaves with the keys of the browser.
- Opening a web address with HTTP on port 443, or HTTPS on port 80, no longer changes its port.
- The audit log always shows what the filter says.
- Administrator mode is on after somebody confirmed who they are by single sign-on, and they come back to the page where they were.
- Backup codes can be typed on phones.
- The settings for the usual sign-in provider work: people are sent straight to it, except after they signed out.
- A server that does not answer is no longer taken for being signed out.
- Right passwords no longer count towards the tries that an account has.
- The alert about a new version and `deploy/update.sh` name the command that installs it, also for installations from an image.
  Before, the script said "Updated" and changed nothing.
- An update also brings the files in `deploy` of the new version, may take ten minutes for the database, leaves the settings alone
  when an image does not exist, and says how to go back when it fails.
- The installer refuses a port that is taken and a name with a port, goes on after an installation that was interrupted, says how
  to put a second SIPHON beside the first one, and installs from the archive of a release.
- `ALLOWED_HOSTS` with a port no longer stops uploads, and the password of the database may have any character.
- When somebody cannot be signed out, SIPHON says so. When the database cannot be reached, it no longer says that nobody is
  signed in.

### Security
- Sessions that ended stay ended, also when another request of theirs was still running.
- Single sign-on confirms an identity only if the provider asked for it again. If the provider does not say so, or a proxy signs
  people in, SIPHON asks for the password, or for the second factor. Accounts that have neither here can still confirm it this
  way.
- From one address, or one IPv6 network, 200 wrong passwords can be tried in 15 minutes over all accounts, and 20 forgotten
  passwords reset in an hour. Many tries at once no longer hold up everything else on the server.
- Links on other websites that start single sign-on no longer sign people out.
- The link for a forgotten password goes only to the address of the account, never to the one that was typed. It ends when that
  address changes, and gives no new tries for the second factor.
- A sign-in that was begun with the old password cannot be finished after the password was changed.
- The code that registered an authenticator app does not sign in once more.
- Identities of a provider that differ in letters which the database takes for the same are different people.
- Names of any length that somebody types at the sign-in no longer fill the audit log.
- Updates also renew the system libraries in the image, such as OpenSSL, PostgreSQL 16 and the proxy. Until now they stayed as on
  the day of the installation. Every release is checked for libraries with known holes.
- Behind a proxy with HTTPS, SIPHON sends HSTS: browsers stay with HTTPS for its name.
- git ignores copies of `app.env` and `.env`, and the container of the database cannot get more rights.
- Backup codes are no second factor of their own any more. They can be made once an authenticator app or a security key is there,
  and reviewers who have only codes add one of these. New codes replace the old ones only when they are stored.
- When the identity provider says that an email address is not verified, nobody is signed in with it.
- SIPHON asks for the password of a sender or of the mailbox for reported emails again also when the port or the certificate of the
  authority changes. The same goes for the secret of a Microsoft 365 app and the certificate.
- A new API token is shown once, however its window was closed, and SIPHON says when the browser did not copy it.
- Whoever stops deleting a company, an engagement or an agent has to type its name again the next time.
- A small reported email that unpacks to something huge no longer keeps the mailbox busy.
- Agents cut off visitors who send endless headers, delete the keys of web addresses that were removed, and keep nothing of
  their old server when they are set up for another one.

## [0.11.0] - 2026-12-30

### Added
- Tags for scenarios, in the library and in each company: common ones such as Awareness or Phishing, and any others you type.
  Both lists can be filtered by them. Tags go along into copies, campaigns and files, and SIPHON looks in them for the name of
  the client before a scenario leaves a company.
- A search in the scenarios of a company.
- Images for amd64 and arm64 at `ghcr.io/security-buffor/siphon`, and `siphon-agent` for agents in containers.

## [0.10.0] - 2026-12-30

**Update your agents, too**, best before the next large campaign: what holds out a rush is in the agent. See
[Update an agent](https://siphon.securitybuffor.com/docs/agents/updates/).

### Added
- Managers. Accounts with this permission create companies and see only those where they have a role. The role Manager in a
  company is for its settings and for who works on it.
- An example file for the import of people. Lists can be saved as CSV and imported again.

### Changed
- Administrator mode is switched in the bar at the top.

### Fixed
- Agents hold out when thousands of people come at once. Before, many of them waited for a long time or got no page.
- Connections on which nobody asks for anything no longer keep others out.
- A whole office behind one address no longer runs into the limit for a single address.
- Scanners no longer fill the agent's log.

## [0.9.2] - 2026-12-30

### Added
- Administrators see an alert when a new version is out, with the command for the update. SIPHON asks GitHub once a day and sends
  nothing about the server; `UPDATE_CHECK=false` in `deploy/app.env` switches it off.
- Under an address that is not set up, the HTTPS proxy shows a page that says so. Before, browsers showed a connection error.

### Fixed
- `deploy/update.sh` restarts the proxy, too. Before, it kept its old files.

## [0.9.1] - 2026-12-29

### Changed
- Rules about departments and positions have a list with a filter, made for thousands of them.
- Only scenarios of a company have such rules. Copies for the library come without them, and SIPHON lists them before it saves.

## [0.9.0] - 2026-12-28

Campaigns with rules about departments or positions need agents of this version or newer.

### Added
- Rules can ask for the department or position of a person.
- The plugin for AXIOM brings the scenarios of a campaign, too. The design for the report draws their flow graph and has places for
  screenshots.
- A design in English for reports about campaigns, on the page **AXIOM**.
- Operators can remove a signed authorization that was uploaded by mistake. A campaign that is under way keeps its last one.
- The installer checks Docker before it asks anything, and offers to install Docker's own packages.

### Changed
- The plugin for AXIOM is ready to run as downloaded: unpack it, name it in AXIOM's `app.env` and restart.

## [0.8.0] - 2026-12-26

First public version: authorized phishing campaigns, from the first email to the report.

[Unreleased]: https://github.com/SECURITY-BUFFOR/SIPHON/compare/v0.12.0...main
[0.12.0]: https://github.com/SECURITY-BUFFOR/SIPHON/releases/tag/v0.12.0
[0.11.0]: https://github.com/SECURITY-BUFFOR/SIPHON/releases/tag/v0.11.0
[0.10.0]: https://github.com/SECURITY-BUFFOR/SIPHON/commit/ec55554
[0.9.2]: https://github.com/SECURITY-BUFFOR/SIPHON/commit/1f27aea
[0.9.1]: https://github.com/SECURITY-BUFFOR/SIPHON/commit/b8ebb82
[0.9.0]: https://github.com/SECURITY-BUFFOR/SIPHON/commit/eafa198
[0.8.0]: https://github.com/SECURITY-BUFFOR/SIPHON/commit/2826881
