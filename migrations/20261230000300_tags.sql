-- What people sort scenarios by, such as "Awareness".

ALTER TABLE scenarios ADD COLUMN tags text[] NOT NULL DEFAULT '{}';
