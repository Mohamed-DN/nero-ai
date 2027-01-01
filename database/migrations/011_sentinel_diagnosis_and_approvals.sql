-- =============================================================================
-- NERO AI: diagnoses of alerts, and requests that wait for the operator, in PostgreSQL 19
--
-- Repair notes use knowledge.documents and knowledge.chunks as they are (uri 'note:<name>').
-- security.approvals was made for a workflow engine that NERO does not use: the workflow
-- becomes optional, and the request itself is kept, so that what runs is what was approved.
--
-- Rollback (drops the diagnoses; requests without a workflow are removed):
--   BEGIN; DROP TABLE sentinel.diagnoses;
--   DELETE FROM security.approvals WHERE temporal_workflow_id IS NULL;
--   ALTER TABLE security.approvals DROP COLUMN arguments, DROP COLUMN tainted,
--     DROP COLUMN outcome, ALTER COLUMN temporal_workflow_id SET NOT NULL;
--   DELETE FROM knowledge.documents WHERE uri LIKE 'note:%'; COMMIT;
-- =============================================================================

BEGIN;

CREATE TABLE IF NOT EXISTS sentinel.diagnoses (
    id              text PRIMARY KEY,
    alert_id        text NOT NULL REFERENCES sentinel.alerts (id) ON DELETE CASCADE,
    made_at         timestamptz NOT NULL,
    diagnosis       jsonb NOT NULL CHECK (diagnosis->>'id' = id)
);

CREATE INDEX IF NOT EXISTS idx_sentinel_diagnoses_alert
    ON sentinel.diagnoses (alert_id, made_at DESC);

ALTER TABLE security.approvals
    ALTER COLUMN temporal_workflow_id DROP NOT NULL,
    ADD COLUMN IF NOT EXISTS arguments jsonb NOT NULL DEFAULT '{}'::jsonb,
    -- The conversation had read text from outside before it asked.
    ADD COLUMN IF NOT EXISTS tainted boolean NOT NULL DEFAULT false,
    -- What happened after the yes: 'done' or the error.
    ADD COLUMN IF NOT EXISTS outcome text;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nero_runtime') THEN
        GRANT SELECT, INSERT, DELETE ON sentinel.diagnoses TO nero_runtime;
    END IF;
END
$$;

COMMIT;
