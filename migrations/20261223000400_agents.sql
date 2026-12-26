-- Agents, what they serve, and what they send back.

-- Made on first use and kept for good; the keys are sealed. They are part of a backup, so agents
-- and browsers still trust a restored server.
ALTER TABLE instance
    -- SIPHON's own certificate authority, and the key it answers HTTPS with.
    ADD COLUMN ca_key         bytea,
    ADD COLUMN ca_certificate text,
    ADD COLUMN tls_key        bytea,
    -- Signs everything agents get.
    ADD COLUMN signing_key    bytea;

-- Never deleted, because evidence refers to them: a removed agent only gets removed_at.
CREATE TABLE agents (
    id               uuid PRIMARY KEY,
    created          timestamptz NOT NULL DEFAULT now(),
    updated          timestamptz NOT NULL DEFAULT now(),
    name             text        NOT NULL,
    -- Only for the companies in agent_companies. A column of its own: when the last of them is
    -- deleted, the agent must not become one for everybody.
    limited          boolean     NOT NULL DEFAULT false,
    -- Name or address under which people reach it, as entered.
    public_address   text        NOT NULL DEFAULT '',
    -- SHA-256 of the code in the setup command, until it was used.
    enroll_code_hash bytea       UNIQUE,
    enroll_expires   timestamptz,
    -- Ed25519; NULL until the agent was set up.
    public_key       bytea,
    enrolled_at      timestamptz,
    removed_at       timestamptz,
    -- What it told about itself.
    last_seen        timestamptz,
    seen_address     text,
    version          text        NOT NULL DEFAULT '',
    clock_offset_ms  bigint      NOT NULL DEFAULT 0,
    report           jsonb       NOT NULL DEFAULT '{}',
    -- The last state it was sent; the counter rises when the content changes.
    state_counter    bigint      NOT NULL DEFAULT 0,
    state_hash       bytea,
    -- The state it follows.
    applied_epoch    bigint,
    applied_counter  bigint,
    -- The highest event number that is here.
    events_received  bigint      NOT NULL DEFAULT 0,
    CONSTRAINT agents_name_not_blank CHECK (length(btrim(name)) > 0),
    CONSTRAINT agents_enrolled CHECK ((public_key IS NULL) = (enrolled_at IS NULL))
);
CREATE UNIQUE INDEX agents_name_ci ON agents (lower(name)) WHERE removed_at IS NULL;

CREATE TABLE agent_companies (
    agent_id   uuid NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    company_id uuid NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    PRIMARY KEY (agent_id, company_id)
);
CREATE INDEX agent_companies_company ON agent_companies (company_id);

-- Where the pages of an engagement are served.
CREATE TABLE web_addresses (
    id            uuid PRIMARY KEY,
    created       timestamptz NOT NULL DEFAULT now(),
    updated       timestamptz NOT NULL DEFAULT now(),
    engagement_id uuid        NOT NULL REFERENCES engagements (id) ON DELETE CASCADE,
    agent_id      uuid        NOT NULL REFERENCES agents (id),
    host          text        NOT NULL,
    port          integer     NOT NULL CHECK (port BETWEEN 1 AND 65535),
    https         boolean     NOT NULL,
    certificate   text        NOT NULL CHECK (certificate IN ('none', 'local', 'own')),
    -- Of the link to the test page. Sealed.
    test_token    bytea       NOT NULL,
    CONSTRAINT web_addresses_certificate CHECK ((certificate = 'none') = NOT https),
    CONSTRAINT web_addresses_place UNIQUE (agent_id, host, port)
);
CREATE INDEX web_addresses_engagement ON web_addresses (engagement_id);

CREATE TABLE certificates (
    web_address_id uuid PRIMARY KEY REFERENCES web_addresses (id) ON DELETE CASCADE,
    updated        timestamptz NOT NULL DEFAULT now(),
    -- A local certificate: the agent's signing request. Its private key stays on the agent.
    csr            bytea,
    -- An uploaded certificate: its private key as PEM, sealed.
    private_key    bytea,
    -- PEM.
    chain          text,
    not_after      timestamptz,
    problem        text
);

-- Which agents may serve which engagements, as far as the server knows. Written before a state
-- that allows it is sent, removed when the agent reports a later one that does not.
CREATE TABLE agent_serves (
    agent_id      uuid   NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    engagement_id uuid   NOT NULL REFERENCES engagements (id) ON DELETE RESTRICT,
    -- The last state that allowed it.
    epoch         bigint NOT NULL,
    counter       bigint NOT NULL,
    PRIMARY KEY (agent_id, engagement_id)
);
CREATE INDEX agent_serves_engagement ON agent_serves (engagement_id);

-- What people did on the pages, as the agents reported it.
CREATE TABLE agent_events (
    -- Given by the agent; the same when it is sent twice.
    id            uuid PRIMARY KEY,
    agent_id      uuid        NOT NULL REFERENCES agents (id),
    number        bigint      NOT NULL,
    received      timestamptz NOT NULL DEFAULT now(),
    engagement_id uuid        NOT NULL REFERENCES engagements (id) ON DELETE CASCADE,
    campaign_id   uuid        NOT NULL,
    person_id     uuid        NOT NULL,
    stage_id      uuid        NOT NULL,
    test          boolean     NOT NULL,
    kind          text        NOT NULL CHECK (kind IN ('visited', 'submitted')),
    at            timestamptz NOT NULL,
    -- Sealed by the agent for the engagement's key.
    sealed        bytea       NOT NULL
);
CREATE INDEX agent_events_campaign ON agent_events (campaign_id, at);
CREATE INDEX agent_events_engagement ON agent_events (engagement_id);
CREATE INDEX agent_events_agent ON agent_events (agent_id, number);
