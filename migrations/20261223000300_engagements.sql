-- Engagements: what a client authorized, with the signed files that prove it.

CREATE TABLE engagements (
    id                     uuid PRIMARY KEY,
    -- An engagement is evidence: it must be deleted by itself before its company.
    company_id             uuid        NOT NULL REFERENCES companies (id) ON DELETE RESTRICT,
    created                timestamptz NOT NULL DEFAULT now(),
    updated                timestamptz NOT NULL DEFAULT now(),
    name                   text        NOT NULL,
    -- The scope. Domains in ASCII form; the last day is included.
    domains                text[]      NOT NULL DEFAULT '{}',
    starts_on              date,
    ends_on                date,
    -- The days begin and end in this zone. Taken over from the company, then part of the scope.
    time_zone              text        NOT NULL,
    scope_changed          timestamptz NOT NULL DEFAULT now(),
    -- The file that covers the scope as it is now.
    scope_authorization_id uuid,
    -- Sealed JSON.
    approver               bytea       NOT NULL,
    emergency_contact      bytea       NOT NULL,
    -- Sent as a header in every email, so the client can recognise the tests.
    mail_marker            text        NOT NULL UNIQUE,
    -- Submissions are sealed for this key pair; the private key is sealed again.
    public_key             bytea       NOT NULL,
    private_key            bytea       NOT NULL,
    -- The kill switch.
    stopped_at             timestamptz,
    stopped_by             uuid        REFERENCES users (id) ON DELETE SET NULL,
    stop_reason            bytea,
    CONSTRAINT engagements_dates CHECK (starts_on <= ends_on)
);
CREATE INDEX engagements_company ON engagements (company_id);
CREATE INDEX engagements_stopped_by ON engagements (stopped_by);

CREATE TABLE engagement_authorizations (
    id            uuid PRIMARY KEY,
    engagement_id uuid        NOT NULL REFERENCES engagements (id) ON DELETE CASCADE,
    file_id       uuid        NOT NULL UNIQUE REFERENCES stored_files (id),
    created       timestamptz NOT NULL DEFAULT now(),
    uploaded_by   uuid        REFERENCES users (id) ON DELETE SET NULL
);
CREATE INDEX engagement_authorizations_engagement ON engagement_authorizations (engagement_id);
ALTER TABLE engagements ADD CONSTRAINT engagements_scope_authorization
    FOREIGN KEY (scope_authorization_id) REFERENCES engagement_authorizations (id)
    DEFERRABLE INITIALLY IMMEDIATE;
