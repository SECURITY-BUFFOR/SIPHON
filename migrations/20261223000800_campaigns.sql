-- Campaigns: a copy of a scenario, for the people of some lists, sent from one mail server and
-- served at one web address.

CREATE TABLE campaigns (
    id             uuid PRIMARY KEY,
    engagement_id  uuid        NOT NULL REFERENCES engagements (id) ON DELETE CASCADE,
    created        timestamptz NOT NULL DEFAULT now(),
    updated        timestamptz NOT NULL DEFAULT now(),
    name           text        NOT NULL,
    sender_id      uuid        REFERENCES senders (id) ON DELETE SET NULL,
    web_address_id uuid        REFERENCES web_addresses (id) ON DELETE SET NULL,
    -- People outside the domains of the engagement get nothing, instead of being in the way.
    leave_out      boolean     NOT NULL DEFAULT false,
    -- When emails go out, in the time zone of the engagement. Without a day: after the start.
    start_date     date,
    start_time     time        NOT NULL DEFAULT '09:00',
    -- Over how many days they are spread; 0 is as fast as the mail server may.
    days           integer     NOT NULL DEFAULT 1 CHECK (days BETWEEN 0 AND 60),
    -- Only from Monday to Friday between these.
    hours_from     time,
    hours_to       time,
    -- After the last page a link shows only that page.
    close_links    boolean     NOT NULL DEFAULT true,
    -- Emails load an invisible picture, which tells that they were opened.
    picture        boolean     NOT NULL DEFAULT true,
    -- Of the link with which operators try it out. Sealed.
    test_token     bytea       NOT NULL,
    -- When its email was last sent to an operator.
    tested_at      timestamptz,
    -- Counts what people got to see: grows with every change after the start.
    version        integer     NOT NULL DEFAULT 1,
    version_since  timestamptz,
    started_at     timestamptz,
    -- When the first email may go out.
    begins         timestamptz,
    paused_at      timestamptz,
    -- Somebody, the kill switch, a restored backup, or the mail server.
    paused_why     text        CHECK (paused_why IN ('operator', 'stopped', 'restored', 'sender')),
    -- What went wrong with sending. Sealed.
    paused_reason  bytea,
    ended_at       timestamptz,
    -- Where the links lead, as in https://portal.example.com. Stays when the address is deleted.
    link_origin    text,
    -- What became of the backup at the start.
    backup         text        CHECK (backup IN ('made', 'failed', 'off')),
    -- So many of the last emails were not taken, one after the other.
    failed_in_row  integer     NOT NULL DEFAULT 0,
    CONSTRAINT campaigns_hours CHECK (
        (hours_from IS NULL) = (hours_to IS NULL) AND (hours_from IS NULL OR hours_from < hours_to)
    ),
    CONSTRAINT campaigns_started CHECK (
        (started_at IS NULL) = (begins IS NULL)
        AND (started_at IS NULL) = (version_since IS NULL)
        AND (started_at IS NULL) = (link_origin IS NULL)
        AND (started_at IS NOT NULL OR (paused_at IS NULL AND ended_at IS NULL))
        AND (paused_at IS NULL) = (paused_why IS NULL)
        AND (paused_at IS NOT NULL OR paused_reason IS NULL)
    ),
    CONSTRAINT campaigns_sender CHECK (
        started_at IS NULL OR ended_at IS NOT NULL OR sender_id IS NOT NULL
    ),
    CONSTRAINT campaigns_address CHECK (
        started_at IS NULL OR ended_at IS NOT NULL OR web_address_id IS NOT NULL
    )
);
CREATE INDEX campaigns_engagement ON campaigns (engagement_id);
CREATE INDEX campaigns_sender_id ON campaigns (sender_id);
CREATE INDEX campaigns_web_address ON campaigns (web_address_id);

-- Whom a campaign is for, until it starts.
CREATE TABLE campaign_lists (
    campaign_id uuid NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    list_id     uuid NOT NULL REFERENCES people_lists (id) ON DELETE CASCADE,
    PRIMARY KEY (campaign_id, list_id)
);
CREATE INDEX campaign_lists_list ON campaign_lists (list_id);

-- One person in one campaign. Exists from the start on.
CREATE TABLE participations (
    id          uuid PRIMARY KEY,
    campaign_id uuid        NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    person_id   uuid        NOT NULL REFERENCES people (id),
    created     timestamptz NOT NULL DEFAULT now(),
    -- What was known of the person at the start. Sealed JSON.
    data        bytea       NOT NULL,
    -- 'unclear': the mail server had the email, but never said whether it takes it.
    sending     text        NOT NULL DEFAULT 'planned'
                CHECK (sending IN ('planned', 'on_its_way', 'sent', 'refused', 'unclear')),
    -- When the email is due. Without it there is no time left for it in the engagement.
    planned_at  timestamptz,
    -- How often the mail server asked to come back later.
    tries       integer     NOT NULL DEFAULT 0,
    -- When it last began to leave. Whoever sends it knows by this that it is still theirs.
    claimed_at  timestamptz,
    -- When it was clear what became of it.
    settled_at  timestamptz,
    -- The address it was sent from.
    sent_from   text,
    -- Why it did not go out. Sealed.
    problem     bytea,
    CONSTRAINT participations_person UNIQUE (campaign_id, person_id),
    CONSTRAINT participations_claimed CHECK (sending <> 'on_its_way' OR claimed_at IS NOT NULL),
    CONSTRAINT participations_sent CHECK (sending <> 'sent' OR (settled_at IS NOT NULL AND sent_from IS NOT NULL))
);
CREATE INDEX participations_person_id ON participations (person_id);
CREATE INDEX participations_planned ON participations (campaign_id, planned_at)
    WHERE sending = 'planned';
CREATE INDEX participations_on_its_way ON participations (claimed_at) WHERE sending = 'on_its_way';

-- For all campaigns of a mail server together.
ALTER TABLE senders
    -- Nothing leaves before: neither faster than it may, nor right after it could not be reached.
    ADD COLUMN next_at timestamptz NOT NULL DEFAULT now(),
    -- How often it could not be reached, one after the other.
    ADD COLUMN failures integer NOT NULL DEFAULT 0;

-- Which campaigns an agent serves with everybody in them, and since which state.
CREATE TABLE agent_campaigns (
    agent_id    uuid   NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    campaign_id uuid   NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    epoch       bigint NOT NULL,
    counter     bigint NOT NULL,
    PRIMARY KEY (agent_id, campaign_id)
);
CREATE INDEX agent_campaigns_campaign ON agent_campaigns (campaign_id);

-- The copy that a campaign works on. Scenarios of the library have none.
ALTER TABLE scenarios
    ADD COLUMN campaign_id uuid UNIQUE REFERENCES campaigns (id) ON DELETE CASCADE;

-- What people got to see before it was changed.
CREATE TABLE campaign_versions (
    id          uuid PRIMARY KEY,
    campaign_id uuid        NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    number      integer     NOT NULL,
    since       timestamptz NOT NULL,
    until       timestamptz NOT NULL,
    -- Address at the end, email and pages with the ids of their files.
    content     jsonb       NOT NULL,
    CONSTRAINT campaign_versions_number UNIQUE (campaign_id, number)
);

-- Keeps the files of versions, also when a page does not have them any more.
CREATE TABLE campaign_version_files (
    version_id uuid NOT NULL REFERENCES campaign_versions (id) ON DELETE CASCADE,
    file_id    uuid NOT NULL REFERENCES stored_files (id),
    PRIMARY KEY (version_id, file_id)
);
CREATE INDEX campaign_version_files_file ON campaign_version_files (file_id);

ALTER TABLE agent_events
    DROP CONSTRAINT agent_events_kind_check,
    ADD CONSTRAINT agent_events_kind_check CHECK (kind IN (
        'visited', 'submitted', 'refused', 'opened', 'active', 'asked_again', 'finished'
    ));
