-- Operators choose the headers of emails.

-- `[{"name", "value"}]`, in every email of the sender.
ALTER TABLE senders ADD COLUMN headers jsonb NOT NULL DEFAULT '[]';

-- `{"name", "value"}`, by which the client recognises the emails of an engagement. Two can have the
-- same one, and one can have none.
ALTER TABLE engagements ADD COLUMN mark jsonb;
UPDATE engagements SET mark = jsonb_build_object('name', 'X-Engagement', 'value', mail_marker);
ALTER TABLE engagements DROP COLUMN mail_marker;
-- Emails that left before a change carry these. People can still report them.
ALTER TABLE engagements ADD COLUMN earlier_marks jsonb NOT NULL DEFAULT '[]';
