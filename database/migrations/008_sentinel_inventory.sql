-- =============================================================================
-- NERO AI: Sentinel inventory in PostgreSQL 19
-- Registered database targets and the history of their checks.
--
-- A target stores the NAME of its secret (credential_ref), never the secret.
--
-- Rollback (drops the inventory and its history):
--   BEGIN; DROP SCHEMA sentinel CASCADE; COMMIT;
-- =============================================================================

BEGIN;

CREATE SCHEMA IF NOT EXISTS sentinel;

CREATE TABLE IF NOT EXISTS sentinel.targets (
    name            text PRIMARY KEY CHECK (name ~ '^[A-Za-z0-9._-]{1,63}$'),
    config          jsonb NOT NULL CHECK (config->>'name' = name),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS sentinel.observations (
    target_name     text NOT NULL REFERENCES sentinel.targets(name) ON DELETE CASCADE,
    observed_at     timestamptz NOT NULL,
    state           text NOT NULL CHECK (state IN ('unknown', 'online', 'offline')),
    reading         jsonb NOT NULL,
    PRIMARY KEY (target_name, observed_at)
);

-- Retention deletes by age across all targets.
CREATE INDEX IF NOT EXISTS idx_sentinel_observations_observed_at
    ON sentinel.observations USING brin (observed_at);

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nero_runtime') THEN
        GRANT USAGE ON SCHEMA sentinel TO nero_runtime;
        GRANT SELECT, INSERT, UPDATE, DELETE ON sentinel.targets TO nero_runtime;
        GRANT SELECT, INSERT, DELETE ON sentinel.observations TO nero_runtime;
    END IF;
END
$$;

COMMIT;
