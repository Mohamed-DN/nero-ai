-- =============================================================================
-- NERO AI v3 — Migration 001: Extensions, Schemas, Identity, Agents, Communication
-- Target: PostgreSQL 18+ (UTC)
-- =============================================================================

BEGIN;

CREATE EXTENSION IF NOT EXISTS pgcrypto;
CREATE EXTENSION IF NOT EXISTS vector;
CREATE EXTENSION IF NOT EXISTS pg_trgm;

-- Logical domain separation inside the `nero` database
CREATE SCHEMA IF NOT EXISTS identity;
CREATE SCHEMA IF NOT EXISTS agents;
CREATE SCHEMA IF NOT EXISTS memory;
CREATE SCHEMA IF NOT EXISTS knowledge;
CREATE SCHEMA IF NOT EXISTS world;
CREATE SCHEMA IF NOT EXISTS goals;
CREATE SCHEMA IF NOT EXISTS tasks;
CREATE SCHEMA IF NOT EXISTS execution;
CREATE SCHEMA IF NOT EXISTS skills;
CREATE SCHEMA IF NOT EXISTS security;
CREATE SCHEMA IF NOT EXISTS evolution;
CREATE SCHEMA IF NOT EXISTS dreaming;
CREATE SCHEMA IF NOT EXISTS evaluation;
CREATE SCHEMA IF NOT EXISTS models;
CREATE SCHEMA IF NOT EXISTS arena;
CREATE SCHEMA IF NOT EXISTS communication;

-- -----------------------------------------------------------------------------
-- identity: owner profile, persona invariants and explicit preferences
-- -----------------------------------------------------------------------------
CREATE TABLE identity.users (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    username        text NOT NULL UNIQUE,
    display_name    text NOT NULL,
    timezone        text NOT NULL DEFAULT 'UTC',
    locale          text NOT NULL DEFAULT 'it-IT',
    languages       text[] NOT NULL DEFAULT ARRAY['it', 'en', 'ar'],
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE identity.preferences (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id         uuid NOT NULL REFERENCES identity.users(id) ON DELETE CASCADE,
    category        text NOT NULL,                  -- coding, communication, autonomy, voice, persona
    pref_key        text NOT NULL,
    pref_value      jsonb NOT NULL,
    source          text NOT NULL DEFAULT 'user',   -- user | confirmed_reflection
    updated_at      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (user_id, category, pref_key)
);

-- -----------------------------------------------------------------------------
-- agents: published index of declarative agent manifests + A2A Agent Cards
-- -----------------------------------------------------------------------------
CREATE TABLE agents.registry (
    name            text PRIMARY KEY,               -- nero-core, nero-engineer, nero-reflex, ...
    active_version  text NOT NULL,
    git_commit_sha  text NOT NULL,
    manifest        jsonb NOT NULL,
    agent_card      jsonb NOT NULL DEFAULT '{}'::jsonb, -- A2A capability card
    autonomy_level  text NOT NULL CHECK (autonomy_level IN ('L0','L1','L2','L3','L4')),
    model_profile   text NOT NULL,                  -- abstract profile, never hardcoded weights
    enabled         boolean NOT NULL DEFAULT true,
    updated_at      timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE agents.versions (
    agent_name      text NOT NULL REFERENCES agents.registry(name) ON DELETE CASCADE,
    version         text NOT NULL,
    git_commit_sha  text NOT NULL,
    manifest        jsonb NOT NULL,
    eval_passed     boolean NOT NULL DEFAULT false,
    published_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (agent_name, version)
);

-- -----------------------------------------------------------------------------
-- communication: unified multi-device conversations (Web, CLI, Voice, Briefing)
-- -----------------------------------------------------------------------------
CREATE TABLE communication.conversations (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id         uuid NOT NULL REFERENCES identity.users(id) ON DELETE CASCADE,
    title           text,
    primary_agent   text NOT NULL DEFAULT 'nero-core',
    active_channel  text NOT NULL DEFAULT 'web' CHECK (active_channel IN ('web','cli','voice','briefing','cua')),
    metadata        jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE communication.messages (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id uuid NOT NULL REFERENCES communication.conversations(id) ON DELETE CASCADE,
    role            text NOT NULL CHECK (role IN ('user','assistant','system','tool')),
    channel         text NOT NULL DEFAULT 'web' CHECK (channel IN ('web','cli','voice','briefing','cua')),
    agent_name      text,
    run_id          text,
    content         text NOT NULL,
    citations       jsonb NOT NULL DEFAULT '[]'::jsonb,
    metadata        jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at      timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_messages_conv_created
    ON communication.messages (conversation_id, created_at DESC);

CREATE TABLE communication.notifications (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id         uuid NOT NULL REFERENCES identity.users(id) ON DELETE CASCADE,
    severity        text NOT NULL CHECK (severity IN ('info','warning','approval_required','critical')),
    channel         text NOT NULL DEFAULT 'ui',
    title           text NOT NULL,
    body            text NOT NULL,
    action_ref      text,
    read_at         timestamptz,
    created_at      timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_notifications_unread
    ON communication.notifications (user_id, created_at DESC)
    WHERE read_at IS NULL;

COMMIT;
