-- Parts of pages and emails that somebody keeps to use them again.

CREATE TABLE blocks (
    id         uuid PRIMARY KEY,
    created    timestamptz NOT NULL DEFAULT now(),
    created_by uuid        REFERENCES users (id) ON DELETE SET NULL,
    -- NULL: it is in the library.
    company_id uuid        REFERENCES companies (id) ON DELETE CASCADE,
    kind       text        NOT NULL CHECK (kind IN ('page', 'email')),
    name       text        NOT NULL,
    -- The kind of its element, such as div or li.
    tag        text        NOT NULL,
    -- One element, and in front of it a <style> with rules for its names.
    html       text        NOT NULL
);
CREATE UNIQUE INDEX blocks_name ON blocks (company_id, kind, lower(name)) NULLS NOT DISTINCT;

CREATE TABLE block_files (
    id       uuid PRIMARY KEY,
    block_id uuid NOT NULL REFERENCES blocks (id) ON DELETE CASCADE,
    path     text NOT NULL,
    file_id  uuid NOT NULL UNIQUE REFERENCES stored_files (id) ON DELETE CASCADE,
    CONSTRAINT block_files_path UNIQUE (block_id, path)
);
