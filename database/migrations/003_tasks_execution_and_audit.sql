-- =============================================================================
-- NERO AI v3 — Migration 003: Tasks, CQRS Execution, Persistent Granular Grants,
--                             Idempotency Keys, Approvals & Concurrency-Safe Audit
-- Fixes v2 Audit item A1: seq_id is now allocated AFTER row-level lock on
-- security.audit_chain_head so concurrent inserts NEVER break verify_audit_chain()
-- =============================================================================

BEGIN;

-- -----------------------------------------------------------------------------
-- tasks: missions & prospective schedules index (source of truth: Temporal)
-- -----------------------------------------------------------------------------
CREATE TABLE tasks.missions (
    id                   uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    temporal_workflow_id text NOT NULL UNIQUE,
    goal_id              uuid,                      -- optional link to goals.items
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
-- execution: CQRS READ MODEL projected from Temporal events
-- -----------------------------------------------------------------------------
CREATE TABLE execution.runs (
    run_id               text PRIMARY KEY,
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
    grant_id             text,
    args_sha256          text NOT NULL,
    result_trust         text NOT NULL DEFAULT 'internal',
    duration_ms          integer,
    succeeded            boolean,
    artifact_uri         text,
    created_at           timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_execution_tool_calls_run ON execution.tool_calls (run_id, created_at);

-- -----------------------------------------------------------------------------
-- security.grants: Persistent Granular Grants (ADR-0014)
-- Eliminates unnecessary confirmations on pre-authorized projects/sandboxes
-- -----------------------------------------------------------------------------
CREATE TABLE security.grants (
    id                         text PRIMARY KEY,
    description                text NOT NULL,
    projects                   text[] NOT NULL DEFAULT ARRAY['*'],
    environments               text[] NOT NULL DEFAULT ARRAY['sandbox'],
    agents                     text[] NOT NULL DEFAULT ARRAY['*'],
    tools                      text[] NOT NULL DEFAULT ARRAY['*'],
    max_risk_class             text NOT NULL CHECK (max_risk_class IN ('R0','R1','R2','R3')),
    allow_auto_deploy_low_risk boolean NOT NULL DEFAULT false,
    allow_dynamic_spawn        boolean NOT NULL DEFAULT true,
    allow_internet_in_sandbox  boolean NOT NULL DEFAULT true,
    active                     boolean NOT NULL DEFAULT true,
    granted_by                 text NOT NULL DEFAULT 'admin',
    granted_at                 timestamptz NOT NULL DEFAULT now(),
    expires_at                 timestamptz,
    revoked_at                 timestamptz
);

CREATE INDEX idx_security_grants_active
    ON security.grants (active)
    WHERE active = true AND revoked_at IS NULL;

-- -----------------------------------------------------------------------------
-- security.idempotency_keys: prevents duplicate side-effects across retries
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
-- security.audit_events: Concurrency-Safe Append-Only SHA-256 Hash Chain
-- -----------------------------------------------------------------------------
CREATE TABLE security.audit_chain_head (
    id                   smallint PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    last_seq_id          bigint NOT NULL DEFAULT 0,
    last_hash            text NOT NULL DEFAULT repeat('0', 64)
);

INSERT INTO security.audit_chain_head (id, last_seq_id, last_hash)
VALUES (1, 0, repeat('0', 64))
ON CONFLICT (id) DO NOTHING;

CREATE TABLE security.audit_events (
    seq_id               bigint PRIMARY KEY,        -- allocated strictly inside FOR UPDATE lock!
    occurred_at          timestamptz NOT NULL DEFAULT now(),
    actor                text NOT NULL,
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

CREATE OR REPLACE FUNCTION security.compute_audit_hash()
RETURNS trigger
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = security, public
AS $$
DECLARE
    v_last_seq  bigint;
    v_prev_hash text;
BEGIN
    SELECT last_seq_id, last_hash
      INTO v_last_seq, v_prev_hash
    FROM security.audit_chain_head
    WHERE id = 1
    FOR UPDATE;

    NEW.seq_id := v_last_seq + 1;
    NEW.prev_hash := v_prev_hash;
    IF NEW.occurred_at IS NULL THEN
        NEW.occurred_at := now();
    END IF;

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

    UPDATE security.audit_chain_head
       SET last_seq_id = NEW.seq_id,
           last_hash   = NEW.event_hash
     WHERE id = 1;

    RETURN NEW;
END;
$$;

CREATE TRIGGER trg_audit_compute_hash
    BEFORE INSERT ON security.audit_events
    FOR EACH ROW
    EXECUTE FUNCTION security.compute_audit_hash();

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
    v_expected_seq bigint := 0;
    v_count       bigint := 0;
BEGIN
    FOR r IN
        SELECT * FROM security.audit_events ORDER BY seq_id ASC
    LOOP
        v_count := v_count + 1;
        v_expected_seq := v_expected_seq + 1;

        IF r.seq_id <> v_expected_seq OR r.prev_hash <> v_prev THEN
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
