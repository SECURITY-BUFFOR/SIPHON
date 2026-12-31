-- Parts of attachments can be kept, too.

ALTER TABLE blocks
    DROP CONSTRAINT blocks_kind_check,
    ADD CONSTRAINT blocks_kind_check CHECK (kind IN ('page', 'email', 'file'));
