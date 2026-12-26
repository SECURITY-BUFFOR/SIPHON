-- What agents delivered, opened once, and what people typed.

ALTER TABLE agent_events
    -- When it was first looked into. Visits with a test link never are.
    ADD COLUMN opened_at timestamptz,
    -- From where, and with which program. Sealed JSON.
    ADD COLUMN details   bytea,
    -- Why it cannot be used: it is damaged, the key of its engagement cannot be read, it names
    -- somebody or something that does not exist, or it has more answers than any page asks for.
    ADD COLUMN problem   text CHECK (problem IN ('damaged', 'locked', 'unknown', 'too_much')),
    -- The agent never got this campaign.
    ADD COLUMN not_given boolean NOT NULL DEFAULT false,
    -- A visit that a program made, and by what it is known, or a link that was maybe passed on.
    ADD COLUMN mark      text CHECK (mark IN ('program', 'head', 'soon', 'pages', 'passed_on')),
    -- How far the clock of the agent was ahead when it delivered this.
    ADD COLUMN clock_offset_ms bigint NOT NULL DEFAULT 0;
UPDATE agent_events e SET clock_offset_ms = a.clock_offset_ms FROM agents a WHERE a.id = e.agent_id;
CREATE INDEX agent_events_person ON agent_events (campaign_id, person_id);
CREATE INDEX agent_events_to_open ON agent_events (received) WHERE opened_at IS NULL AND NOT test;
CREATE INDEX agent_events_problem ON agent_events (campaign_id) WHERE problem IS NOT NULL;

-- When an email left before `claimed_at`: it was tried again, or somebody sent it again.
ALTER TABLE participations ADD COLUMN left_before timestamptz[] NOT NULL DEFAULT '{}';

-- With which version of its pages the answers were read. Behind `version` they are read again.
ALTER TABLE campaigns ADD COLUMN read_version integer NOT NULL DEFAULT 1;

-- Which agents ever got a campaign. Unlike in agent_campaigns, nothing is taken away.
CREATE TABLE campaign_agents (
    campaign_id uuid        NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    agent_id    uuid        NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    since       timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (campaign_id, agent_id)
);
CREATE INDEX campaign_agents_agent ON campaign_agents (agent_id);
INSERT INTO campaign_agents (campaign_id, agent_id) SELECT campaign_id, agent_id FROM agent_campaigns;

-- One form that somebody sent.
CREATE TABLE submissions (
    -- The event with which it came. That keeps the original, as the agent sealed it.
    id               uuid PRIMARY KEY REFERENCES agent_events (id) ON DELETE CASCADE,
    participation_id uuid  NOT NULL REFERENCES participations (id) ON DELETE CASCADE,
    stage_id         uuid  NOT NULL,
    -- What the page asked a password for.
    service_id       uuid  REFERENCES services (id),
    -- When it was opened, not when it was typed: after the review was closed it is late.
    arrived          timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- Name, label and value of each field. Of a password only that there is one. Sealed JSON.
    answers          bytea NOT NULL
);
CREATE INDEX submissions_participation ON submissions (participation_id);
CREATE INDEX submissions_service ON submissions (service_id);

-- Apart from the answers, because only reviewers may open them.
CREATE TABLE submission_passwords (
    submission_id uuid    NOT NULL REFERENCES submissions (id) ON DELETE CASCADE,
    -- Which of the answers it is.
    position      integer NOT NULL,
    -- Random, but the same for equal passwords of one person.
    same          uuid    NOT NULL,
    -- How long it is, and which kinds of characters it has. Sealed JSON.
    looks         bytea   NOT NULL,
    -- Sealed.
    password      bytea   NOT NULL,
    PRIMARY KEY (submission_id, position)
);

-- Whether a password was real: once for each person and service, not for each attempt.
CREATE TABLE verdicts (
    id               uuid        PRIMARY KEY,
    participation_id uuid        NOT NULL REFERENCES participations (id) ON DELETE CASCADE,
    -- Empty when the page did not say what it asked for.
    service_id       uuid        REFERENCES services (id),
    verdict          text        NOT NULL CHECK (verdict IN ('real', 'not_real', 'unsure')),
    -- Sealed.
    note             bytea,
    decided_at       timestamptz NOT NULL,
    decided_by       uuid        REFERENCES users (id) ON DELETE SET NULL,
    -- Sealed. Stays when the account is gone.
    decided_by_name  bytea       NOT NULL,
    CONSTRAINT verdicts_once UNIQUE NULLS NOT DISTINCT (participation_id, service_id)
);
CREATE INDEX verdicts_service ON verdicts (service_id);
CREATE INDEX verdicts_decided_by ON verdicts (decided_by);

-- When the review of a campaign was closed and opened again. In the beginning it is open.
CREATE TABLE review_steps (
    id          bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    campaign_id uuid        NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    -- 'late': a password arrived after it was closed.
    step        text        NOT NULL CHECK (step IN ('closed', 'reopened', 'late')),
    at          timestamptz NOT NULL DEFAULT clock_timestamp(),
    by_id       uuid        REFERENCES users (id) ON DELETE SET NULL,
    -- Both sealed.
    by_name     bytea,
    reason      bytea,
    CONSTRAINT review_steps_who CHECK ((step = 'late') = (by_name IS NULL)),
    CONSTRAINT review_steps_reason CHECK ((step = 'reopened') = (reason IS NOT NULL))
);
CREATE INDEX review_steps_campaign ON review_steps (campaign_id, id);
CREATE INDEX review_steps_by ON review_steps (by_id);

-- Who told somebody about the email instead of falling for it. Entered by hand.
CREATE TABLE reports (
    participation_id uuid        PRIMARY KEY REFERENCES participations (id) ON DELETE CASCADE,
    at               timestamptz NOT NULL,
    entered_at       timestamptz NOT NULL DEFAULT now(),
    entered_by       uuid        REFERENCES users (id) ON DELETE SET NULL,
    -- Sealed. Stays when the account is gone.
    entered_by_name  bytea       NOT NULL
);
CREATE INDEX reports_entered_by ON reports (entered_by);
