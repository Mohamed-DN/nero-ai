-- =============================================================================
-- NERO AI v3 — Migration 004: Skill Factory, Model Arena (Stock/Uncensored,
--                             IT/EN/AR, STQ/EXL3/NVFP4/GGUF), Tamper-Proof
--                             Evaluation Suites & DGM Evolutionary Archive
-- =============================================================================

BEGIN;

-- -----------------------------------------------------------------------------
-- skills: versioned reusable skills with dependencies, metrics & signatures
-- -----------------------------------------------------------------------------
CREATE TABLE skills.registry (
    name              text NOT NULL,
    version           text NOT NULL,
    agent_owner       text NOT NULL,
    skill_kind        text NOT NULL DEFAULT 'code' CHECK (skill_kind IN (
                          'code','prompt','workflow','procedure','mcp_tool','api','sql','runbook','composite'
                      )),
    risk_class        text NOT NULL CHECK (risk_class IN ('R0','R1','R2','R3','R4')),
    status            text NOT NULL CHECK (status IN (
                          'draft','candidate','reviewed','active','deprecated','revoked'
                      )),
    git_commit_sha    text NOT NULL,
    dependencies      jsonb NOT NULL DEFAULT '[]'::jsonb,
    manifest          jsonb NOT NULL,
    manifest_sha256   text NOT NULL,
    admin_signature   text,
    signed_by         text,
    usage_count       bigint NOT NULL DEFAULT 0,
    success_rate      real CHECK (success_rate IS NULL OR success_rate BETWEEN 0.0 AND 1.0),
    avg_latency_ms    real,
    created_at        timestamptz NOT NULL DEFAULT now(),
    activated_at      timestamptz,
    PRIMARY KEY (name, version),
    CONSTRAINT chk_active_privileged_skill_signed CHECK (
        NOT (status = 'active' AND risk_class IN ('R3','R4') AND (admin_signature IS NULL OR signed_by IS NULL))
    )
);

CREATE INDEX idx_skills_active ON skills.registry (name) WHERE status = 'active';

-- -----------------------------------------------------------------------------
-- models: full support for stock, uncensored, abliterated, unbound, LoRA, MoE, dense
-- -----------------------------------------------------------------------------
CREATE TABLE models.registry (
    model_id          text PRIMARY KEY,
    family            text NOT NULL,                -- qwen4, muse-glimmer, qwen3.5, gemma4, ...
    architecture      text NOT NULL CHECK (architecture IN ('moe','dense','multimodal','reasoning','tts','stt','embedding','reranker')),
    alignment_variant text NOT NULL DEFAULT 'stock' CHECK (alignment_variant IN (
                          'stock','uncensored','abliterated','unbound','fine_tuned','distilled','lora'
                      )),
    engine            text NOT NULL CHECK (engine IN (
                          'basalt','exllamav3','llama_cpp','sglang','vllm','tensorrt_llm','cpu_onnx','cloud_opt_in'
                      )),
    quantization      text,                         -- STQ-3.00bpw, EXL3-3.0bpw, NVFP4, Q4_K_M, ...
    speculative_mode  text,                         -- none | dflash | mtp | eagle3
    license           text NOT NULL,
    provenance_uri    text,
    artifact_sha256   text,
    vram_mb_measured  integer,
    ram_mb_measured   integer,
    effective_ctx     integer,                      -- empirically verified via NIAH, NOT marketing claim
    status            text NOT NULL DEFAULT 'candidate' CHECK (status IN ('candidate','shadow','approved','deprecated','blocked')),
    created_at        timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE models.profiles (
    profile_name      text PRIMARY KEY,             -- general | coder | reviewer | reflex | voice_tts | voice_stt | embed | rerank
    primary_model_id  text NOT NULL REFERENCES models.registry(model_id),
    fallback_model_id text REFERENCES models.registry(model_id),
    gpu_policy        text NOT NULL CHECK (gpu_policy IN ('resident','on_demand','batch_window','cpu_permanent','cloud_approved')),
    updated_at        timestamptz NOT NULL DEFAULT now()
);

-- -----------------------------------------------------------------------------
-- arena: reproducible multi-language (IT/EN/AR) & multi-engine benchmarks
-- -----------------------------------------------------------------------------
CREATE TABLE arena.runs (
    id                      uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    model_id                text NOT NULL REFERENCES models.registry(model_id) ON DELETE CASCADE,
    engine                  text NOT NULL,
    quantization            text,
    eval_suite_id           text NOT NULL,
    eval_suite_sha256       text NOT NULL,
    context_tested          integer NOT NULL,
    effective_ctx_niah      integer,
    tokens_per_sec_decode   real,
    tokens_per_sec_prefill  real,
    ttft_ms                 real,
    peak_vram_mb            integer,
    peak_ram_mb             integer,
    tool_calling_accuracy   real CHECK (tool_calling_accuracy BETWEEN 0.0 AND 1.0),
    coding_success_rate     real CHECK (coding_success_rate BETWEEN 0.0 AND 1.0),
    reasoning_quality       real CHECK (reasoning_quality BETWEEN 0.0 AND 1.0),
    score_italian           real CHECK (score_italian BETWEEN 0.0 AND 1.0),
    score_english           real CHECK (score_english BETWEEN 0.0 AND 1.0),
    score_arabic            real CHECK (score_arabic BETWEEN 0.0 AND 1.0),
    personality_coherence   real CHECK (personality_coherence BETWEEN 0.0 AND 1.0),
    overall_composite_score real CHECK (overall_composite_score BETWEEN 0.0 AND 1.0),
    report_artifact_uri     text,
    measured_at             timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_arena_runs_model ON arena.runs (model_id, measured_at DESC);

-- -----------------------------------------------------------------------------
-- evaluation: tamper-proof independent held-out suites (anti-gaming lock)
-- -----------------------------------------------------------------------------
CREATE TABLE evaluation.suites (
    suite_id          text PRIMARY KEY,
    version           text NOT NULL,
    category          text NOT NULL,                -- core | coding | memory | security | multilingual | long_horizon
    expected_sha256   text NOT NULL,                -- verified before EVERY run
    expected_case_ids text[] NOT NULL,              -- blocks partial cherry-picking
    read_only_owner   text NOT NULL DEFAULT 'nero-governance',
    created_at        timestamptz NOT NULL DEFAULT now()
);

-- -----------------------------------------------------------------------------
-- evolution: DGM-inspired evolutionary archive + 11-step RSI proposals
-- -----------------------------------------------------------------------------
CREATE TABLE evolution.archive_nodes (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    parent_id         uuid REFERENCES evolution.archive_nodes(id),
    artifact_type     text NOT NULL CHECK (artifact_type IN (
                          'code','prompt','workflow','skill','agent_architecture','config','model_profile'
                      )),
    target_ref        text NOT NULL,                -- e.g. agents/core/agent.yaml or packages/nero_context
    hypothesis        text NOT NULL,
    branch_name       text NOT NULL,
    git_commit_sha    text,
    pr_url            text,
    rsi_stage         text NOT NULL CHECK (rsi_stage IN (
                          'observe','reflect','diagnose','research','hypothesize',
                          'experiment','evaluate','improve','deploy','monitor','rolled_back','rejected'
                      )),
    risk_tier         text NOT NULL DEFAULT 'low' CHECK (risk_tier IN ('low','medium','high')),
    metrics           jsonb NOT NULL DEFAULT '{}'::jsonb, -- all 19 metrics snapshot
    pareto_dominant   boolean NOT NULL DEFAULT false,
    guardian_passed   boolean NOT NULL DEFAULT false,
    auto_deployed     boolean NOT NULL DEFAULT false,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE evolution.evaluations (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    archive_node_id   uuid NOT NULL REFERENCES evolution.archive_nodes(id) ON DELETE CASCADE,
    suite_id          text NOT NULL REFERENCES evaluation.suites(suite_id),
    verified_sha256   text NOT NULL,
    executed_cases    integer NOT NULL,
    baseline_score    real NOT NULL,
    candidate_score   real NOT NULL,
    security_regress  boolean NOT NULL DEFAULT false,
    metrics_snapshot  jsonb NOT NULL DEFAULT '{}'::jsonb,
    passed            boolean GENERATED ALWAYS AS (
                          (NOT security_regress) AND (candidate_score >= baseline_score)
                      ) STORED,
    details_uri       text,
    executed_at       timestamptz NOT NULL DEFAULT now()
);

COMMIT;
