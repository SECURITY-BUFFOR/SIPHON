-- Files that come with an email. What each of them has is written down in `emails.rs`.
ALTER TABLE scenario_emails ADD COLUMN attachments jsonb NOT NULL DEFAULT '[]';

-- `scanned`: the QR code in the email. The other two have the id of an attachment as their stage.
ALTER TABLE agent_events
    DROP CONSTRAINT agent_events_kind_check,
    ADD CONSTRAINT agent_events_kind_check CHECK (kind IN (
        'visited', 'submitted', 'refused', 'opened', 'active', 'asked_again', 'finished',
        'scanned', 'attachment_opened', 'attachment_followed'
    ));
