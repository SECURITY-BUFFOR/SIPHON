-- Scenarios for all companies, beside those of a single one.

ALTER TABLE scenarios
    ALTER COLUMN company_id DROP NOT NULL,
    ADD COLUMN in_library boolean NOT NULL DEFAULT false,
    ADD COLUMN description text NOT NULL DEFAULT '',
    -- Two letters, such as "en"; empty when nobody said.
    ADD COLUMN language text NOT NULL DEFAULT '',
    -- A scenario that lost its company by mistake must not be seen by others.
    ADD CONSTRAINT scenarios_place CHECK (in_library = (company_id IS NULL)),
    ADD CONSTRAINT scenarios_copy CHECK (campaign_id IS NULL OR NOT in_library);
CREATE INDEX scenarios_library ON scenarios (lower(name)) WHERE in_library;

-- What a page imitates as long as nobody chose a service of a company for it.
ALTER TABLE stages ADD COLUMN service_kind text;

-- Whether the library got what it begins with.
ALTER TABLE instance ADD COLUMN library_begun boolean NOT NULL DEFAULT false;
