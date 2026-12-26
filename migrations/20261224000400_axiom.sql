-- The plugin for AXIOM: which of its users may ask for which account here, and what they made.

-- Codes that somebody types in AXIOM to connect their account: one for each account.
CREATE TABLE axiom_codes (
    user_id uuid        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    -- Only a keyed hash of it.
    code    text        NOT NULL UNIQUE,
    until   timestamptz NOT NULL
);

CREATE TABLE axiom_connections (
    -- The user in AXIOM: one account here for each, but perhaps several with the same.
    axiom_user uuid        PRIMARY KEY,
    username   text        NOT NULL,
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    since      timestamptz NOT NULL DEFAULT now(),
    last_used  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX axiom_connections_user ON axiom_connections (user_id);

-- Findings in projects of AXIOM that were made of the results of an engagement.
CREATE TABLE axiom_findings (
    -- Both as AXIOM knows them.
    project       uuid        NOT NULL,
    finding       uuid        NOT NULL,
    engagement_id uuid        NOT NULL REFERENCES engagements (id) ON DELETE CASCADE,
    -- What it says: 'clicked', 'service:…' and so on.
    key           text        NOT NULL,
    created       timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project, finding)
);
CREATE INDEX axiom_findings_engagement ON axiom_findings (engagement_id);

-- How the last requests of AXIOM went, for whoever sets it up. There is only one row.
CREATE TABLE axiom_state (
    only_one   boolean     PRIMARY KEY DEFAULT true CHECK (only_one),
    -- The last one that was in order, to the minute.
    last_call  timestamptz,
    -- Why the last one was refused, until one is in order again.
    problem    text,
    problem_at timestamptz
);

-- When all of the mailbox for reports was read for this campaign for the last time. Without it
-- nobody knows whether people reported the email, unless somebody entered it.
ALTER TABLE campaigns ADD COLUMN reports_read timestamptz;
