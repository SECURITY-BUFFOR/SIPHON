# Fields and placeholders for AXIOM

Written by the test `the_reference_has_every_field_and_placeholder` with `SIPHON_UPDATE_REFERENCE=1`. After a change, change
the tables in the documentation, too: `content/docs/axiom/numbers.md` and `texts.md` in SIPHON-website.

## Fields

### siphon_people

| Field in it | Type | |
|---|---|---|
| `sent` | number | People who were sent an email |
| `clicked` | number | People who opened the link |
| `scanned` | number | People who scanned a QR code. Empty if there was none |
| `attachment` | number | People who opened an attachment. Empty if there was none |
| `answered` | number | People who sent a form without a password |
| `codes` | number | People who gave a one-time code |
| `gave` | number | People who gave a password |
| `real` | number | People whose password was real |
| `unsure` | number | People of whom reviewers could not find out whether their password was real |
| `to_decide` | number | Passwords that no reviewer has decided on yet |
| `reported` | number | People who reported an email. Empty if nobody knows |

### siphon_campaigns

| Field in it | Type | |
|---|---|---|
| `name` | string | Name of the campaign |
| `started` | date | Its first day |
| `ended` | date | Its last day. Empty while it is running |
| `sent` | number | People who were sent an email |
| `clicked` | number | People who opened the link |
| `scanned` | number | People who scanned a QR code. Empty if there was none |
| `attachment` | number | People who opened an attachment. Empty if there was none |
| `answered` | number | People who sent a form without a password |
| `codes` | number | People who gave a one-time code |
| `gave` | number | People who gave a password |
| `real` | number | People whose password was real |
| `reported` | number | People who reported an email. Empty if nobody knows |
| `first_password` | string | Time from the first email to the first password |
| `first_report` | string | Time from the first email to the first report |
| `before_report` | number | People who gave a password before the first report |

### siphon_services

| Field in it | Type | |
|---|---|---|
| `name` | string | Name of the service |
| `gave` | number | People who gave a password |
| `real` | number | People whose password was real |

### siphon_departments

| Field in it | Type | |
|---|---|---|
| `name` | string | Name of the department |
| `sent` | number | People who were sent an email |
| `clicked` | number | People who opened the link |
| `gave` | number | People who gave a password |

### siphon_scenarios

| Field in it | Type | |
|---|---|---|
| `name` | string | Names of the campaigns that went like this |
| `sender` | string | Name and address from which the email came |
| `subject` | string | Subject of the email. What was different for each person stands in brackets |
| `attachments` | string | Names of the files that came with the email |
| `address` | string | Web address of the pages |
| `email_screenshot` | markdown | Place for a picture of the email. An import leaves it as it is |
| `pages` | list | The pages that people could get to, in their order |
| `pages.name` | string | Name of the page |
| `pages.asks` | string | What it asks for, in a few words |
| `pages.fields` | list | Its fields |
| `pages.fields.label` | string | Name of the field |
| `pages.fields.kept` | string | What SIPHON stored of it |
| `pages.ways` | list | Its rules, in their order |
| `pages.ways.rule` | string | When the rule fits |
| `pages.ways.to` | number | Number of the page that follows then. 0: the same page asks again. One more than there are pages: the end |
| `pages.goes_on` | boolean | Whether the next page, or the end, follows when no rule fits |
| `pages.screenshot` | markdown | Place for a picture of the page. An import leaves it as it is |
| `end` | string | Where people were at the end |

## Placeholders

| Placeholder | | Only in |
|---|---|---|
| `%company%` | Name of the company |  |
| `%engagement%` | Name of the engagement |  |
| `%campaigns%` | Names of the campaigns, each with its first day |  |
| `%people%` | How many people the finding is about |  |
| `%of%` | Of how many people that is |  |
| `%share%` | The same in percent |  |
| `%sent%` | People who were sent an email |  |
| `%clicked%` | People who opened the link |  |
| `%gave%` | People who gave a password. In a finding about a service, for that service |  |
| `%real%` | People whose password was real. In a finding about a service, for that service |  |
| `%unsure%` | People of whom reviewers could not find out whether their password was real |  |
| `%to_decide%` | Passwords that no reviewer has decided on yet |  |
| `%reported%` | People who reported an email, if that is known |  |
| `%table%` | The numbers of the finding as a table |  |
| `%departments%` | The numbers by department as a table. Small departments are put together |  |
| `%attachments%` | Names of the files that came with the emails | `siphon:attachment` |
| `%service%` | Name of the service | `siphon:service` |
| `%services%` | Names of the services with the same password | `siphon:reuse` |
| `%questions%` | What the forms asked | `siphon:data` |
| `%first_password%` | Time from the first email to the first password | `siphon:reporting` |
| `%first_report%` | Time from the first email to the first report | `siphon:reporting` |
| `%before_report%` | People who gave a password before the first report | `siphon:reporting` |
