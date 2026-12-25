-- =============================================================================
-- NERO AI v3 — Migration 005: World Model, Goal Management, Dreaming Sessions,
--                             Ephemeral Agents & Least-Privilege Runtime Grants
-- =============================================================================

BEGIN;

-- -----------------------------------------------------------------------------
-- world: persistent Digital Twin of the user's digital environment
-- -----------------------------------------------------------------------------
CREATE TABLE world.nodes (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    node_type       text NOT NULL CHECK (node_type IN (
                        'project','repository','server','vm','container',
                        'database','service','document','calendar_event','hardware'
                    )),
    external_key    text NOT NULL UNIQUE,           -- e.g. 'vm:vm-data', 'repo:Mohamed-DN/nero-ai'
    name            text NOT NULL,
    status          text NOT NULL DEFAULT 'unknown',
    properties      jsonb NOT NULL DEFAULT '{}'::jsonb,
    last_observed   timestamptz NOT NULL DEFAULT now(),
    created_at      timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE world.edges (
    src_node_id     uuid NOT NULL REFERENCES world.nodes(id) ON DELETE CASCADE,
    relation_type   text NOT NULL,                  -- runs_on | depends_on | backs_up_to | monitors | owns
    dst_node_id     uuid NOT NULL REFERENCES world.nodes(id) ON DELETE CASCADE,
    properties      jsonb NOT NULL DEFAULT '{}'::jsonb,
    valid_from      timestamptz NOT NULL DEFAULT now(),
    valid_to        timestamptz,
    PRIMARY KEY (src_node_id, relation_type, dst_node_id, valid_from),
    CHECK (src_node_id <> dst_node_id)
);

CREATE TABLE world.events (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    node_id         uuid REFERENCES world.nodes(id) ON DELETE SET NULL,
    event_type      text NOT NULL,                  -- backup_failed | high_disk | new_hf_model | pr_merged | deadline_near
    severity        text NOT NULL DEFAULT 'info' CHECK (severity IN ('info','warning','critical')),
    payload         jsonb NOT NULL DEFAULT '{}'::jsonb,
    processed       boolean NOT NULL DEFAULT false,
    occurred_at     timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_world_events_unprocessed
    ON world.events (occurred_at DESC)
    WHERE processed = false;

-- -----------------------------------------------------------------------------
-- goals: hierarchical short / medium / long-term persistent Goal Management
-- -----------------------------------------------------------------------------
CREATE TABLE goals.items (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    parent_goal_id    uuid REFERENCES goals.items(id) ON DELETE SET NULL,
    horizon           text NOT NULL CHECK (horizon IN ('short','medium','long')),
    title             text NOT NULL,
    description       text NOT NULL,
    status            text NOT NULL DEFAULT 'proposed' CHECK (status IN (
                          'proposed','active','paused','completed','abandoned'
                      )),
    initiative_policy text NOT NULL DEFAULT 'propose_in_briefing' CHECK (initiative_policy IN (
                          'execute_autonomous','propose_in_briefing','manual_only'
                      )),
    priority          smallint NOT NULL DEFAULT 5 CHECK (priority BETWEEN 1 AND 10),
    progress          real NOT NULL DEFAULT 0.0 CHECK (progress BETWEEN 0.0 AND 1.0),
    success_criteria  jsonb NOT NULL DEFAULT '[]'::jsonb,
    due_at            timestamptz,
    authorized_by     text,                         -- NULL while status = 'proposed'
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now()
);

ALTER TABLE tasks.missions
    ADD CONSTRAINT fk_missions_goal
    FOREIGN KEY (goal_id) REFERENCES goals.items(id) ON DELETE SET NULL;

-- -----------------------------------------------------------------------------
-- dreaming: event-driven, idle & scheduled consolidation sessions with budgets
-- -----------------------------------------------------------------------------
CREATE TABLE dreaming.sessions (
    id                  uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    trigger_type        text NOT NULL CHECK (trigger_type IN (
                            'scheduled_nightly','idle_gpu','repeated_failure',
                            'high_value_episode','capability_gap','world_anomaly','manual'
                        )),
    status              text NOT NULL CHECK (status IN ('running','completed','stopped_budget','preempted','failed')),
    budget              jsonb NOT NULL,
    stop_reason         text,
    memories_processed  integer NOT NULL DEFAULT 0,
    lessons_extracted   integer NOT NULL DEFAULT 0,
    skills_proposed     integer NOT NULL DEFAULT 0,
    experiments_run     integer NOT NULL DEFAULT 0,
    started_at          timestamptz NOT NULL DEFAULT now(),
    finished_at         timestamptz
);

-- -----------------------------------------------------------------------------
-- agents.ephemeral_instances: bounded temporary specialist agents (ADR-0016)
-- -----------------------------------------------------------------------------
CREATE TABLE agents.ephemeral_instances (
    id                  uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    mission_id          uuid REFERENCES tasks.missions(id) ON DELETE CASCADE,
    parent_agent        text NOT NULL,
    specialist_role     text NOT NULL,
    spawn_depth         smallint NOT NULL CHECK (spawn_depth BETWEEN 1 AND 2),
    allowed_tools       text[] NOT NULL,
    autonomy_level      text NOT NULL CHECK (autonomy_level IN ('L0','L1','L2','L3','L4')),
    budget              jsonb NOT NULL,
    success_criteria    text NOT NULL,
    status              text NOT NULL DEFAULT 'active' CHECK (status IN ('active','completed','expired','terminated')),
    expires_at          timestamptz NOT NULL,
    created_at          timestamptz NOT NULL DEFAULT now()
);

-- -----------------------------------------------------------------------------
-- Least-privilege grants for non-superuser `nero_runtime` (NOBYPASSRLS)
-- -----------------------------------------------------------------------------
DO $$
DECLARE
    s text;
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nero_runtime') THEN
        FOREACH s IN ARRAY ARRAY[
            'identity','agents','memory','knowledge','world','goals','tasks',
            'execution','skills','security','evolution','dreaming','evaluation',
            'models','arena','communication'
        ]
        LOOP
            EXECUTE format('GRANT USAGE ON SCHEMA %I TO nero_runtime', s);
            EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA %I TO nero_runtime', s);
            EXECUTE format('GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA %I TO nero_runtime', s);
        END LOOP;

        -- Enforce append-only on security.audit_events and protect audit_chain_head & evaluation.suites
        REVOKE UPDATE, DELETE ON security.audit_events FROM nero_runtime;
        REVOKE INSERT, UPDATE, DELETE ON security.audit_chain_head FROM nero_runtime;
        REVOKE INSERT, UPDATE, DELETE ON evaluation.suites FROM nero_runtime;
    END IF;
END
$$;

COMMIT;
