-- =============================================================================
-- NERO AI: other monitoring systems read by Sentinel, in PostgreSQL 19
-- Checkmk sites, Checkmk agents and Oracle Enterprise Manager.
--
-- A system stores the NAME of its secret (credential_ref), never the secret.
--
-- Rollback (drops the list; its alerts stay until they are removed):
--   BEGIN; DROP TABLE sentinel.monitors; COMMIT;
-- =============================================================================

BEGIN;

CREATE TABLE IF NOT EXISTS sentinel.monitors (
    name            text PRIMARY KEY CHECK (name ~ '^[A-Za-z0-9._-]{1,63}$'),
    config          jsonb NOT NULL CHECK (config->>'name' = name),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nero_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON sentinel.monitors TO nero_runtime;
    END IF;
END
$$;

COMMIT;
