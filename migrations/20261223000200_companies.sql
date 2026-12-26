-- Companies (the clients), who may do what in them, their services, and uploaded files.

CREATE TABLE companies (
    id              uuid PRIMARY KEY,
    created         timestamptz NOT NULL DEFAULT now(),
    updated         timestamptz NOT NULL DEFAULT now(),
    name            text        NOT NULL,
    colour          text        NOT NULL,
    support_address text        NOT NULL,
    -- Name from the IANA time zone database, such as Europe/Warsaw.
    time_zone       text        NOT NULL,
    logo_file_id    uuid,
    CONSTRAINT companies_name_not_blank CHECK (length(btrim(name)) > 0)
);
CREATE UNIQUE INDEX companies_name_ci ON companies (lower(name));

-- Files in the encrypted storage. `name` is sealed.
CREATE TABLE stored_files (
    id           uuid PRIMARY KEY,
    created      timestamptz NOT NULL DEFAULT now(),
    uploaded_by  uuid        REFERENCES users (id) ON DELETE SET NULL,
    company_id   uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    name         bytea       NOT NULL,
    content_type text        NOT NULL,
    size         bigint      NOT NULL,
    sha256       bytea       NOT NULL,
    storage_key  text        NOT NULL UNIQUE
);
CREATE INDEX stored_files_company ON stored_files (company_id);
ALTER TABLE companies ADD CONSTRAINT companies_logo
    FOREIGN KEY (logo_file_id) REFERENCES stored_files (id) ON DELETE SET NULL
    DEFERRABLE INITIALLY IMMEDIATE;

CREATE TABLE company_members (
    company_id uuid NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    user_id    uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role       text NOT NULL CHECK (role IN ('operator', 'reviewer', 'viewer')),
    PRIMARY KEY (company_id, user_id, role)
);
CREATE INDEX company_members_user ON company_members (user_id);

-- What a stage can imitate.
CREATE TABLE services (
    id                  uuid PRIMARY KEY,
    company_id          uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    created             timestamptz NOT NULL DEFAULT now(),
    updated             timestamptz NOT NULL DEFAULT now(),
    name                text        NOT NULL,
    kind                text        NOT NULL,
    -- What a username looks like, with placeholders such as {f}{last}; empty when not known.
    username_pattern    text        NOT NULL,
    min_password_length integer
);
CREATE INDEX services_company ON services (company_id);
