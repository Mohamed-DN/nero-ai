-- =============================================================================
-- NERO AI v0.10.0 — Durable Harness State in PostgreSQL 19.0
-- Persists Standard-mode append-only sessions, /goal runs & checkpoints, and
-- native cron schedules across restarts.
--
-- Privacy Invariant:
--   Ghost (`secret_readonly`) and Blackbox (`detached`) sessions & /goal runs
--   MUST NEVER insert or update any row in these tables.
-- =============================================================================

BEGIN;

-- 1. Append-Only Harness Sessions (Standard mode only; Fork + Compaction + ShareGPT)
CREATE TABLE IF NOT EXISTS tasks.harness_sessions (
    id                  text PRIMARY KEY,
    title               text NOT NULL,
    profile             text NOT NULL DEFAULT 'general',
    parent_session_id   text REFERENCES tasks.harness_sessions(id) ON DELETE SET NULL,
    forked_at_seq       bigint,
    compacted_summary   text,
    compacted_up_to_seq bigint NOT NULL DEFAULT 0,
    events              jsonb NOT NULL DEFAULT '[]'::jsonb,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_harness_sessions_updated
    ON tasks.harness_sessions (updated_at DESC);

-- 2. Non-Stop /goal Runs & Resumable Checkpoints (Standard mode only)
CREATE TABLE IF NOT EXISTS tasks.goal_runs (
    id                  text PRIMARY KEY,
    objective           text NOT NULL,
    profile             text NOT NULL DEFAULT 'general',
    memory_mode         text NOT NULL DEFAULT 'standard'
                            CHECK (memory_mode = 'standard'),
    enable_tools        boolean NOT NULL DEFAULT true,
    status              text NOT NULL DEFAULT 'running',
    max_iterations      integer NOT NULL DEFAULT 8 CHECK (max_iterations BETWEEN 1 AND 100),
    current_iteration   integer NOT NULL DEFAULT 0 CHECK (current_iteration >= 0),
    criteria            jsonb NOT NULL DEFAULT '[]'::jsonb,
    checkpoints         jsonb NOT NULL DEFAULT '[]'::jsonb,
    final_summary       text,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_goal_runs_updated
    ON tasks.goal_runs (updated_at DESC);

-- 3. Native Rust Cron Scheduler Jobs
CREATE TABLE IF NOT EXISTS tasks.scheduled_jobs (
    id                  text PRIMARY KEY,
    name                text NOT NULL,
    cron_expr           text NOT NULL,
    profile             text NOT NULL DEFAULT 'general',
    prompt              text NOT NULL,
    target_skill        text,
    enabled             boolean NOT NULL DEFAULT false,
    run_count           bigint NOT NULL DEFAULT 0 CHECK (run_count >= 0),
    last_run_at         timestamptz,
    last_status         text NOT NULL DEFAULT 'paused',
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now()
);

-- Least-privilege grants for nero_runtime (preserving NOBYPASSRLS & read-only security.grants)
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nero_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON tasks.harness_sessions TO nero_runtime;
        GRANT SELECT, INSERT, UPDATE, DELETE ON tasks.goal_runs TO nero_runtime;
        GRANT SELECT, INSERT, UPDATE, DELETE ON tasks.scheduled_jobs TO nero_runtime;
    END IF;
END
$$;

COMMIT;
