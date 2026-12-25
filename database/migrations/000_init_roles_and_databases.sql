-- =============================================================================
-- NERO AI v3 — Migration 000: Non-Superuser Roles & Isolated Cluster Databases
-- Target: PostgreSQL 18+ (UTC) — Executed by cluster bootstrap superuser (psql)
-- Fixes v2 Audit items A2 (RLS bypass via superuser) and A3 (missing Temporal DBs)
-- =============================================================================

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nero_runtime') THEN
        CREATE ROLE nero_runtime LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS PASSWORD 'nero_runtime_dev_only';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'temporal_user') THEN
        CREATE ROLE temporal_user LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS PASSWORD 'temporal_dev_only';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'temporal_vis_user') THEN
        CREATE ROLE temporal_vis_user LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS PASSWORD 'temporal_vis_dev_only';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'forgejo_user') THEN
        CREATE ROLE forgejo_user LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS PASSWORD 'forgejo_dev_only';
    END IF;
END
$$;

SELECT 'CREATE DATABASE temporal OWNER temporal_user ENCODING ''UTF8'''
WHERE NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'temporal')\gexec

SELECT 'CREATE DATABASE temporal_visibility OWNER temporal_vis_user ENCODING ''UTF8'''
WHERE NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'temporal_visibility')\gexec

SELECT 'CREATE DATABASE forgejo OWNER forgejo_user ENCODING ''UTF8'''
WHERE NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'forgejo')\gexec

ALTER DATABASE temporal SET timezone TO 'UTC';
ALTER DATABASE temporal_visibility SET timezone TO 'UTC';
ALTER DATABASE forgejo SET timezone TO 'UTC';
