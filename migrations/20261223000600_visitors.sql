-- Who may see the pages of an engagement, and what everybody else gets.

-- How its program talks; NULL until its next greeting.
ALTER TABLE agents ADD COLUMN protocol integer;

-- What everybody gets at an address who has no valid link: "Not found", the first page of a
-- scenario, or an address somewhere else.
ALTER TABLE web_addresses
    ADD COLUMN neutral text NOT NULL DEFAULT 'not_found'
        CHECK (neutral IN ('not_found', 'page', 'redirect')),
    ADD COLUMN neutral_scenario_id uuid REFERENCES scenarios (id) ON DELETE SET NULL,
    ADD COLUMN neutral_url text,
    ADD CHECK (neutral <> 'redirect' OR neutral_url IS NOT NULL);
CREATE INDEX web_addresses_neutral_scenario ON web_addresses (neutral_scenario_id);

-- When its operators were last told that somebody was trying links out there.
ALTER TABLE web_addresses ADD COLUMN probed_at timestamptz;

-- From where people may open the pages; from everywhere when both are empty. One match is enough.
-- Not a part of the scope: the client signed for everybody in it.
ALTER TABLE engagements
    ADD COLUMN networks  text[] NOT NULL DEFAULT '{}',
    -- Two letters, as in ISO 3166.
    ADD COLUMN countries text[] NOT NULL DEFAULT '{}';

-- The rule with which an agent may serve an engagement, as far as the server knows; empty: everybody.
ALTER TABLE agent_serves ADD COLUMN rule text NOT NULL DEFAULT '';

-- `refused`: a valid link, but the visitor was not allowed.
ALTER TABLE agent_events
    DROP CONSTRAINT agent_events_kind_check,
    ADD CONSTRAINT agent_events_kind_check CHECK (kind IN ('visited', 'submitted', 'refused'));

-- Files that belong to no company, such as country data.
ALTER TABLE stored_files ALTER COLUMN company_id DROP NOT NULL;

-- Country data that an administrator uploaded, in place of the built-in one. One row at most.
CREATE TABLE country_data (
    only_one    boolean PRIMARY KEY DEFAULT true CHECK (only_one),
    file_id     uuid        NOT NULL UNIQUE REFERENCES stored_files (id),
    uploaded    timestamptz NOT NULL DEFAULT now(),
    uploaded_by uuid        REFERENCES users (id) ON DELETE SET NULL
);
