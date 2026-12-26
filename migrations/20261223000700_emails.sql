-- People who get emails, the lists they are on, and from where emails are sent.

-- Finds a person again by the address, which is encrypted.
ALTER TABLE instance ADD COLUMN people_key bytea;

CREATE TABLE people (
    id         uuid PRIMARY KEY,
    company_id uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    created    timestamptz NOT NULL DEFAULT now(),
    updated    timestamptz NOT NULL DEFAULT now(),
    -- Differs between companies for the same address.
    email_hash bytea       NOT NULL,
    -- Sealed JSON.
    data       bytea       NOT NULL,
    CONSTRAINT people_email UNIQUE (company_id, email_hash)
);

CREATE TABLE people_lists (
    id         uuid PRIMARY KEY,
    company_id uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    created    timestamptz NOT NULL DEFAULT now(),
    updated    timestamptz NOT NULL DEFAULT now(),
    name       text        NOT NULL
);
CREATE INDEX people_lists_company ON people_lists (company_id);

CREATE TABLE people_list_members (
    list_id   uuid NOT NULL REFERENCES people_lists (id) ON DELETE CASCADE,
    person_id uuid NOT NULL REFERENCES people (id) ON DELETE CASCADE,
    PRIMARY KEY (list_id, person_id)
);
CREATE INDEX people_list_members_person ON people_list_members (person_id);

-- Mail servers from which the campaigns of a company are sent.
CREATE TABLE senders (
    id           uuid PRIMARY KEY,
    company_id   uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    created      timestamptz NOT NULL DEFAULT now(),
    updated      timestamptz NOT NULL DEFAULT now(),
    name         text        NOT NULL,
    host         text        NOT NULL,
    port         integer     NOT NULL,
    encryption   text        NOT NULL CHECK (encryption IN ('starttls', 'tls', 'none')),
    -- Sealed JSON: username and password. Some servers need none.
    sign_in      bytea,
    -- PEM; trusted besides the public authorities.
    authority    text,
    from_name    text        NOT NULL,
    from_address text        NOT NULL,
    per_minute   integer     NOT NULL CHECK (per_minute > 0)
);
CREATE INDEX senders_company ON senders (company_id);

-- With what a scenario begins.
CREATE TABLE scenario_emails (
    id          uuid PRIMARY KEY,
    scenario_id uuid        NOT NULL UNIQUE REFERENCES scenarios (id) ON DELETE CASCADE,
    updated     timestamptz NOT NULL DEFAULT now(),
    version     integer     NOT NULL DEFAULT 1,
    subject     text        NOT NULL,
    html        text        NOT NULL,
    -- Empty when it is made from the HTML.
    text        text        NOT NULL DEFAULT '',
    -- What the last import changed.
    report      jsonb
);

CREATE TABLE email_files (
    id       uuid PRIMARY KEY,
    email_id uuid NOT NULL REFERENCES scenario_emails (id) ON DELETE CASCADE,
    -- As the email refers to it, such as `img/logo.png`.
    path     text NOT NULL,
    file_id  uuid NOT NULL UNIQUE REFERENCES stored_files (id) ON DELETE CASCADE,
    CONSTRAINT email_files_path UNIQUE (email_id, path)
);
