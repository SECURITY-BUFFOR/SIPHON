-- Operators write what everybody gets who has no valid link: their own "Not found", or an answer
-- with its status, headers and content.
ALTER TABLE web_addresses
    DROP CONSTRAINT web_addresses_neutral_check,
    ADD CONSTRAINT web_addresses_neutral_check
        CHECK (neutral IN ('not_found', 'page', 'redirect', 'answer')),
    -- Only of an answer.
    ADD COLUMN neutral_status integer CHECK (neutral_status BETWEEN 200 AND 599),
    -- `[{"name", "value"}]`, also only of an answer.
    ADD COLUMN neutral_headers jsonb NOT NULL DEFAULT '[]',
    -- Of an answer, or of "Not found"; NULL there: the usual page.
    ADD COLUMN neutral_content text,
    ADD CONSTRAINT web_addresses_answer CHECK
        (neutral <> 'answer' OR (neutral_status IS NOT NULL AND neutral_content IS NOT NULL));
