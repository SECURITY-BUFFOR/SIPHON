-- Accounts that create companies, and the people who look after one.
ALTER TABLE users ADD COLUMN is_manager boolean NOT NULL DEFAULT false;
ALTER TABLE company_members DROP CONSTRAINT company_members_role_check;
ALTER TABLE company_members ADD CONSTRAINT company_members_role_check
    CHECK (role IN ('manager', 'operator', 'reviewer', 'viewer'));
