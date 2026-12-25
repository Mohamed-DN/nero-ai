-- =============================================================================
-- NERO AI — Migration 003: Tasks Index, CQRS Execution Read Model,
--                          Idempotency Keys, Approvals & Hash-Chain Audit Log
-- =============================================================================

BEGIN;

-- -----------------------------------------------------------------------------
-- tasks: high-level goals, missions, and prospective schedule index
--        (Actual durable scheduling is owned by Temporal Schedules)
-- -----------------------------------------------------------------------------
CREATE TABLE tasks.missions (
    id                   uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    temporal_workflow_id text NOT NULL UNIQUE,
    title                text NOT NULL,
    objective            text NOT NULL,
    requested_by         text NOT NULL,
    status               text NOT NULL CHECK (status IN (
                             'queued','running','paused','awaiting_approval',
                             'completed','failed','cancelled','blocked_by_guardian'
                         )),
    priority             smallint NOT NULL DEFAULT 5 CHECK (priority BETWEEN 1 AND 10),
    budget               jsonb NOT NULL,
    created_at           timestamptz NOT NULL DEFAULT now(),
    updated_at           timestamptz NOT NULL DEFAULT now(),
    completed_at         timestamptz
);

CREATE TABLE tasks.schedules (
    id                   uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    temporal_schedule_id text NOT NULL UNIQUE,
    name                 text NOT NULL UNIQUE,
    cron_expression      text NOT NULL,
    target_workflow      text NOT NULL,
    payload              jsonb NOT NULL DEFAULT '{}'::jsonb,
    enabled              boolean NOT NULL DEFAULT true,
    created_at           timestamptz NOT NULL DEFAULT now()
);

-- -----------------------------------------------------------------------------
-- execution: STRICTLY A CQRS READ MODEL projected from Temporal events
--            Never treated as the source of truth for workflow resumption!
-- -----------------------------------------------------------------------------
CREATE TABLE execution.runs (
    run_id               text PRIMARY KEY,          -- Temporal run_id
    mission_id           uuid REFERENCES tasks.missions(id) ON DELETE SET NULL,
    temporal_workflow_id text NOT NULL,
    agent_name           text NOT NULL,
    model_profile        text NOT NULL,
    model_resolved       text,
    status               text NOT NULL,
    tainted              boolean NOT NULL DEFAULT false,
    read_private_data    boolean NOT NULL DEFAULT false,
    tokens_prompt        bigint NOT NULL DEFAULT 0,
    tokens_completion    bigint NOT NULL DEFAULT 0,
    tool_calls_count     integer NOT NULL DEFAULT 0,
    artifact_uris        jsonb NOT NULL DEFAULT '[]'::jsonb,
    started_at           timestamptz NOT NULL DEFAULT now(),
    finished_at          timestamptz
);

CREATE INDEX idx_execution_runs_mission ON execution.runs (mission_id, started_at DESC);

CREATE TABLE execution.tool_calls (
    id                   uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    run_id               text NOT NULL REFERENCES execution.runs(run_id) ON DELETE CASCADE,
    idempotency_key      text NOT NULL,
    tool_name            text NOT NULL,
    risk_class           text NOT NULL CHECK (risk_class IN ('R0','R1','R2','R3','R4','R5')),
    opa_decision         text NOT NULL CHECK (opa_decision IN ('allow','deny','require_approval')),
    args_sha256          text NOT NULL,
    result_trust         text NOT NULL DEFAULT 'internal',
    duration_ms          integer,
    succeeded            boolean,
    artifact_uri         text,                      -- large outputs stored out-of-band
    created_at           timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_execution_tool_calls_run ON execution.tool_calls (run_id, created_at);

-- -----------------------------------------------------------------------------
-- security.idempotency_keys: prevents duplicate side-effects across Temporal retries
-- -----------------------------------------------------------------------------
CREATE TABLE security.idempotency_keys (
    idempotency_key      text PRIMARY KEY,
    run_id               text NOT NULL,
    tool_name            text NOT NULL,
    state                text NOT NULL CHECK (state IN ('in_progress','completed','failed')),
    response_payload     jsonb,
    lease_expires_at     timestamptz NOT NULL,
    created_at           timestamptz NOT NULL DEFAULT now(),
    updated_at           timestamptz NOT NULL DEFAULT now()
);

-- -----------------------------------------------------------------------------
-- security.approvals: HITL approval requests bridged via Temporal Signals
-- -----------------------------------------------------------------------------
CREATE TABLE security.approvals (
    id                   uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    temporal_workflow_id text NOT NULL,
    run_id               text NOT NULL,
    agent_name           text NOT NULL,
    tool_name            text NOT NULL,
    risk_class           text NOT NULL CHECK (risk_class IN ('R3','R4')),
    summary              text NOT NULL,
    diff_artifact_uri    text,
    status               text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','approved','rejected','expired')),
    decided_by           text,
    decision_note        text,
    requested_at         timestamptz NOT NULL DEFAULT now(),
    decided_at           timestamptz,
    expires_at           timestamptz NOT NULL
);

CREATE INDEX idx_security_approvals_pending
    ON security.approvals (requested_at DESC)
    WHERE status = 'pending';

-- -----------------------------------------------------------------------------
-- security.audit_events: Append-Only Tamper-Evident Log with SHA-256 Hash Chain
-- -----------------------------------------------------------------------------
CREATE TABLE security.audit_events (
    seq_id               bigserial PRIMARY KEY,
    occurred_at          timestamptz NOT NULL DEFAULT now(),
    actor                text NOT NULL,             -- agent:<name> | admin:<user> | system:<svc>
    run_id               text,
    tool_name            text NOT NULL,
    risk_class           text NOT NULL CHECK (risk_class IN ('R0','R1','R2','R3','R4','R5')),
    tainted              boolean NOT NULL DEFAULT false,
    decision             text NOT NULL CHECK (decision IN ('allow','deny','require_approval','executed','kill_switch')),
    reason               text NOT NULL,
    payload_sha256       text NOT NULL,
    prev_hash            text NOT NULL,
    event_hash           text NOT NULL UNIQUE
);

-- Compute chained SHA-256 hash automatically on INSERT (serialized via advisory lock)
CREATE OR REPLACE FUNCTION security.compute_audit_hash()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    v_prev_hash text;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtext('nero_security_audit_chain'));

    SELECT event_hash INTO v_prev_hash
    FROM security.audit_events
    ORDER BY seq_id DESC
    LIMIT 1;

    NEW.prev_hash := coalesce(v_prev_hash, repeat('0', 64));
    NEW.event_hash := encode(
        digest(
            NEW.prev_hash || '|' ||
            NEW.seq_id::text || '|' ||
            to_char(NEW.occurred_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') || '|' ||
            NEW.actor || '|' ||
            coalesce(NEW.run_id, '') || '|' ||
            NEW.tool_name || '|' ||
            NEW.risk_class || '|' ||
            NEW.tainted::text || '|' ||
            NEW.decision || '|' ||
            NEW.reason || '|' ||
            NEW.payload_sha256,
            'sha256'
        ),
        'hex'
    );
    RETURN NEW;
END;
$$;

CREATE TRIGGER trg_audit_compute_hash
    BEFORE INSERT ON security.audit_events
    FOR EACH ROW
    EXECUTE FUNCTION security.compute_audit_hash();

-- Block UPDATE and DELETE to guarantee append-only immutability
CREATE OR REPLACE FUNCTION security.forbid_audit_mutation()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION 'security.audit_events is append-only; % is forbidden', TG_OP;
END;
$$;

CREATE TRIGGER trg_audit_no_mutation
    BEFORE UPDATE OR DELETE ON security.audit_events
    FOR EACH ROW
    EXECUTE FUNCTION security.forbid_audit_mutation();

-- Integrity verifier used by Incident Response and monthly DR drills
CREATE OR REPLACE FUNCTION security.verify_audit_chain()
RETURNS TABLE (
    valid         boolean,
    checked_rows  bigint,
    broken_at_seq bigint
)
LANGUAGE plpgsql
STABLE
AS $$
DECLARE
    r             record;
    v_expected    text;
    v_prev        text := repeat('0', 64);
    v_count       bigint := 0;
BEGIN
    FOR r IN
        SELECT * FROM security.audit_events ORDER BY seq_id ASC
    LOOP
        v_count := v_count + 1;
        IF r.prev_hash <> v_prev THEN
            RETURN QUERY SELECT false, v_count, r.seq_id;
            RETURN;
        END IF;

        v_expected := encode(
            digest(
                r.prev_hash || '|' ||
                r.seq_id::text || '|' ||
                to_char(r.occurred_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') || '|' ||
                r.actor || '|' ||
                coalesce(r.run_id, '') || '|' ||
                r.tool_name || '|' ||
                r.risk_class || '|' ||
                r.tainted::text || '|' ||
                r.decision || '|' ||
                r.reason || '|' ||
                r.payload_sha256,
                'sha256'
            ),
            'hex'
        );

        IF r.event_hash <> v_expected THEN
            RETURN QUERY SELECT false, v_count, r.seq_id;
            RETURN;
        END IF;

        v_prev := r.event_hash;
    END LOOP;

    RETURN QUERY SELECT true, v_count, NULL::bigint;
END;
$$;

COMMIT;
