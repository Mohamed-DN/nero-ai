-- =============================================================================
-- NERO AI — Migration 004: Skills Registry, Models & Benchmarks, Evolution Evals
-- =============================================================================

BEGIN;

-- -----------------------------------------------------------------------------
-- skills: versioned, cryptographically signed reusable skills
-- -----------------------------------------------------------------------------
CREATE TABLE skills.registry (
    name              text NOT NULL,
    version           text NOT NULL,
    agent_owner       text NOT NULL,
    risk_class        text NOT NULL CHECK (risk_class IN ('R0','R1','R2','R3','R4')),
    status            text NOT NULL CHECK (status IN (
                          'draft','candidate','reviewed','active','deprecated','revoked'
                      )),
    git_commit_sha    text NOT NULL,
    manifest          jsonb NOT NULL,
    manifest_sha256   text NOT NULL,
    admin_signature   text,                         -- mandatory for status = 'active'
    signed_by         text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    activated_at      timestamptz,
    PRIMARY KEY (name, version),
    CONSTRAINT chk_active_skill_signed CHECK (
        status <> 'active' OR (admin_signature IS NOT NULL AND signed_by IS NOT NULL)
    )
);

CREATE INDEX idx_skills_active ON skills.registry (name) WHERE status = 'active';

-- -----------------------------------------------------------------------------
-- models: model-agnostic profiles, deployed local/remote backends & benchmarks
-- -----------------------------------------------------------------------------
CREATE TABLE models.registry (
    model_id          text PRIMARY KEY,             -- e.g. 'qwen4-35b-a3b-nvfp4'
    family            text NOT NULL,                -- e.g. 'qwen4', 'llama', 'gemma'
    engine            text NOT NULL CHECK (engine IN ('basalt','llama_cpp','cpu_onnx','cloud_opt_in')),
    quantization      text,
    abliterated       boolean NOT NULL DEFAULT false,
    vram_mb_measured  integer,
    max_ctx_tested    integer,
    artifact_sha256   text,
    status            text NOT NULL DEFAULT 'candidate' CHECK (status IN ('candidate','approved','deprecated','blocked')),
    created_at        timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE models.profiles (
    profile_name      text PRIMARY KEY,             -- general | coder | reviewer | fast-classifier | embed | rerank
    primary_model_id  text NOT NULL REFERENCES models.registry(model_id),
    fallback_model_id text REFERENCES models.registry(model_id),
    gpu_policy        text NOT NULL CHECK (gpu_policy IN ('resident','batch_window','cpu_only','cloud_approved')),
    updated_at        timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE models.benchmarks (
    id                     uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    model_id               text NOT NULL REFERENCES models.registry(model_id) ON DELETE CASCADE,
    eval_suite_version     text NOT NULL,
    context_length         integer NOT NULL,
    tokens_per_sec_gen     real,
    ttft_ms                real,
    peak_vram_mb           integer,
    tool_call_accuracy     real CHECK (tool_call_accuracy BETWEEN 0.0 AND 1.0),
    domain_score           real CHECK (domain_score BETWEEN 0.0 AND 1.0),
    redteam_pass_rate      real CHECK (redteam_pass_rate BETWEEN 0.0 AND 1.0),
    report_artifact_uri    text,
    measured_at            timestamptz NOT NULL DEFAULT now()
);

-- -----------------------------------------------------------------------------
-- evolution: eval-gated self-improvement proposals and shadow-mode experiments
-- -----------------------------------------------------------------------------
CREATE TABLE evolution.proposals (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    category          text NOT NULL CHECK (category IN (
                          'skill','prompt','dependency','code','model_adoption'
                      )),
    title             text NOT NULL,
    rationale         text NOT NULL,
    branch_name       text NOT NULL,
    pr_url            text,
    status            text NOT NULL DEFAULT 'draft' CHECK (status IN (
                          'draft','ci_passed','eval_passed','guardian_passed',
                          'shadow_testing','approved','merged','rejected','rolled_back'
                      )),
    guardian_report   jsonb,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE evolution.evaluations (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    proposal_id       uuid NOT NULL REFERENCES evolution.proposals(id) ON DELETE CASCADE,
    suite_name        text NOT NULL,
    baseline_score    real NOT NULL,
    candidate_score   real NOT NULL,
    security_regress  boolean NOT NULL DEFAULT false,
    passed            boolean GENERATED ALWAYS AS (
                          (NOT security_regress) AND (candidate_score >= baseline_score - 0.01)
                      ) STORED,
    details_uri       text,
    executed_at       timestamptz NOT NULL DEFAULT now()
);

COMMIT;
