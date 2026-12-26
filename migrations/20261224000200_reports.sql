-- Reports of emails come from files and mailboxes, too, and not only from people who enter them.
ALTER TABLE reports
    -- How SIPHON knows.
    ADD COLUMN how text NOT NULL DEFAULT 'by_hand' CHECK (how IN ('by_hand', 'file', 'mailbox')),
    -- Who sent the report in, when that is known. Sealed.
    ADD COLUMN sent_by bytea,
    -- An operator said that this is wrong. It stays, so that no file or mailbox brings it back.
    ADD COLUMN taken_back boolean NOT NULL DEFAULT false;
ALTER TABLE reports ALTER COLUMN how DROP DEFAULT;
COMMENT ON COLUMN reports.entered_by_name IS
    'Sealed. Who entered it, or for a mailbox its address. Stays when the account is gone.';

-- Where a client collects suspicious emails. SIPHON looks for its own ones in there.
CREATE TABLE mailboxes (
    company_id    uuid        PRIMARY KEY REFERENCES companies (id) ON DELETE CASCADE,
    created       timestamptz NOT NULL DEFAULT now(),
    updated       timestamptz NOT NULL DEFAULT now(),
    address       text        NOT NULL,
    kind          text        NOT NULL CHECK (kind IN ('imap', 'microsoft')),
    -- Empty for Microsoft 365: the server's settings say where that is.
    host          text        NOT NULL,
    port          integer     NOT NULL,
    encryption    text        NOT NULL CHECK (encryption IN ('starttls', 'tls', 'none')),
    -- Sealed JSON: username and password, or tenant, app and secret.
    sign_in       bytea       NOT NULL,
    -- PEM; trusted besides the public authorities.
    authority     text,
    folder        text        NOT NULL,
    -- How far it was read. The numbers of emails are only right as long as the folder has this one.
    folder_number bigint,
    last_email    bigint      NOT NULL DEFAULT 0,
    -- An email that could not be fetched. It is left out if later ones can be.
    stuck_at      bigint,
    -- How many were, and when the last one was.
    left_out      bigint      NOT NULL DEFAULT 0,
    left_out_at   timestamptz,
    tried_at      timestamptz,
    read_at       timestamptz,
    -- Why it cannot be read. Sealed.
    problem       bytea,
    problem_since timestamptz,
    -- Whether operators got a notification about it.
    told          boolean     NOT NULL DEFAULT false,
    -- The server that is reading it, and until when the others wait for that one.
    turn          uuid,
    turn_until    timestamptz,
    CONSTRAINT mailboxes_host CHECK ((kind = 'microsoft') = (host = '')),
    CONSTRAINT mailboxes_problem CHECK ((problem IS NULL) = (problem_since IS NULL)),
    CONSTRAINT mailboxes_turn CHECK ((turn IS NULL) = (turn_until IS NULL))
);
