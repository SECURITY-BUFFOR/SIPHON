# Security policy

## Report a vulnerability

Please report it privately: open **Security → [Report a vulnerability](https://github.com/SECURITY-BUFFOR/SIPHON/security/advisories/new)**
in this repository. Do not open a public issue.

Include

- the version (`docker compose exec siphon siphon --version` in the folder `deploy`) and whether it is about the server, an agent or
  the installation;
- the steps to reproduce it, best on a new installation with invented data;
- what an attacker gains.

Leave out names, emails and passwords of real people, also in screenshots and logs.

We confirm receipt within three working days, then agree with you on a fix and a date for making it public. If you like, we name
you in the release.

## Supported versions

The latest version gets security fixes. `deploy/update.sh` installs it. Agents have to be
[updated](https://siphon.securitybuffor.com/docs/agents/updates/), too.

## What we want to hear about

Everything that lets somebody

- read or change people, answers, passwords or files without the role for it, or see another company;
- reach the server through an agent, or take over an agent;
- send emails outside of the engagement: without a signed authorization, to other domains or on other dates;
- change the audit log without a trace, or find passwords where SIPHON says that it does not collect them.

Test only installations of your own.

## Misuse

SIPHON is for tests that a company has approved in writing. An email or a page that somebody made with it is not a vulnerability.
If you got one at work, report it to your IT or security team as any other suspicious email.
