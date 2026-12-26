-- Scenarios: the pages that people walk through, one after the other.

CREATE TABLE scenarios (
    id           uuid PRIMARY KEY,
    company_id   uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    created      timestamptz NOT NULL DEFAULT now(),
    updated      timestamptz NOT NULL DEFAULT now(),
    name         text        NOT NULL,
    -- Where people go after the last page; they stay on it without one.
    redirect_url text
);
CREATE INDEX scenarios_company ON scenarios (company_id);

CREATE TABLE stages (
    id          uuid PRIMARY KEY,
    scenario_id uuid        NOT NULL REFERENCES scenarios (id) ON DELETE CASCADE,
    position    integer     NOT NULL,
    name        text        NOT NULL,
    -- The last part of its address.
    slug        text        NOT NULL,
    -- As somebody wrote it. Files are put in when it is used.
    html        text        NOT NULL,
    -- What the page asks a password for.
    service_id  uuid        REFERENCES services (id) ON DELETE SET NULL,
    -- What happens with each answer, and where it leads.
    fields      jsonb       NOT NULL DEFAULT '[]',
    rules       jsonb       NOT NULL DEFAULT '[]',
    -- What the last import changed.
    report      jsonb,
    -- Grows with every change, so nobody saves over the work of somebody else.
    version     integer     NOT NULL DEFAULT 1,
    updated     timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT stages_slug UNIQUE (scenario_id, slug),
    CONSTRAINT stages_position UNIQUE (scenario_id, position) DEFERRABLE INITIALLY IMMEDIATE
);
CREATE INDEX stages_service ON stages (service_id);

CREATE TABLE stage_files (
    id       uuid PRIMARY KEY,
    stage_id uuid NOT NULL REFERENCES stages (id) ON DELETE CASCADE,
    -- As the page writes it, such as img/logo.png.
    path     text NOT NULL,
    file_id  uuid NOT NULL UNIQUE REFERENCES stored_files (id) ON DELETE CASCADE,
    CONSTRAINT stage_files_path UNIQUE (stage_id, path)
);

-- What the test link of an address shows instead of the test page.
ALTER TABLE web_addresses
    ADD COLUMN test_scenario_id uuid REFERENCES scenarios (id) ON DELETE SET NULL;
CREATE INDEX web_addresses_scenario ON web_addresses (test_scenario_id);
