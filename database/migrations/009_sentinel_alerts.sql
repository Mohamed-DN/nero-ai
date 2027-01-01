-- =============================================================================
-- NERO AI: Sentinel alerts in PostgreSQL 19
-- One row per alert, from its opening to its end, and the daily reports sent.
--
-- Log lines kept with an alert have their secrets removed before they get here.
--
-- Rollback (drops alerts and reports):
--   BEGIN; DROP TABLE sentinel.alerts, sentinel.daily_reports; COMMIT;
-- =============================================================================

BEGIN;

CREATE TABLE IF NOT EXISTS sentinel.alerts (
    id              text PRIMARY KEY,
    target          text NOT NULL,
    code            text NOT NULL,
    status          text NOT NULL CHECK (status IN ('open', 'acknowledged', 'resolved')),
    opened_at       timestamptz NOT NULL,
    resolved_at     timestamptz,
    alert           jsonb NOT NULL,
    CHECK ((status = 'resolved') = (resolved_at IS NOT NULL))
);

-- The same fault on the same target is one alert.
CREATE UNIQUE INDEX IF NOT EXISTS idx_sentinel_alerts_one_active
    ON sentinel.alerts (target, code) WHERE status <> 'resolved';

CREATE INDEX IF NOT EXISTS idx_sentinel_alerts_resolved_at
    ON sentinel.alerts (resolved_at DESC) WHERE status = 'resolved';

CREATE TABLE IF NOT EXISTS sentinel.daily_reports (
    day             date PRIMARY KEY,
    sent_at         timestamptz NOT NULL DEFAULT now(),
    body            text NOT NULL
);

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nero_runtime') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON sentinel.alerts TO nero_runtime;
        GRANT SELECT, INSERT ON sentinel.daily_reports TO nero_runtime;
    END IF;
END
$$;

COMMIT;
