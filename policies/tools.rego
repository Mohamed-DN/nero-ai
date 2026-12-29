package nero.tools

import rego.v1

# =============================================================================
# NERO AI v3.1 — Model-Independent Tool, MCP Pinning & Autonomy Policy (PDP)
#
# Full 1:1 parity with Rust `nero-tool-gateway` and Python `nero_policy`:
#   - Full support for stock, uncensored, abliterated, unbound, and LoRA models
#     (zero model-censorship checks; safety is 100% action/consequence-based).
#   - Prefix wildcard matching (`sandbox.*`, `personal-*`) + global autonomy ceiling.
#   - MCP Tool Poisoning / Rug-Pull SHA-256 Descriptor Pinning (OWASP ASI02/ASI04).
#   - MCP 2026-07-28 Elicitation guard (bans Form Mode for secrets/auth -> URL Mode).
#   - Fail-closed hard invariants: Kill Switch, R5 Governance Admin-Only,
#     Lethal Trifecta, Corporate Air-Gap, Budget Enforcement, Voice-Only R4 guard.
# =============================================================================

default decision := "deny"

default reason := "denied_by_default"

risk_rank := {
	"R0": 0,
	"R1": 1,
	"R2": 2,
	"R3": 3,
	"R4": 4,
	"R5": 5,
}

autonomy_rank := {
	"L0": 0,
	"L1": 1,
	"L2": 2,
	"L3": 3,
	"L4": 4,
}

default_ceiling := "L4"

system_ceiling_rank := autonomy_rank[object.get(input.system, "autonomy_ceiling", default_ceiling)]

effective_autonomy_rank := min([autonomy_rank[input.agent.autonomy], system_ceiling_rank])

# -----------------------------------------------------------------------------
# Hard Invariants (never overridden by grants or model choice)
# -----------------------------------------------------------------------------

# 1. Global Emergency Kill Switch blocks everything except R0 local reads
kill_switch_blocked if {
	input.system.kill_switch == true
	input.action.risk_class != "R0"
}

# 2. Governance, Policy, Secrets & Held-Out Evals (R5) are NEVER allowed for agents
governance_blocked if {
	input.action.risk_class == "R5"
}

# 3. Lethal Trifecta: private data + untrusted external input + external egress
lethal_trifecta_blocked if {
	input.run.read_private_data == true
	input.run.tainted == true
	input.action.egress == true
}

# 4. Run budget exceeded (wall-time, tokens, or tool calls)
budget_blocked if {
	input.run.budget_exceeded == true
	input.action.risk_class != "R0"
}

# 5. Strict personal/corporate air-gap (ADR-0010)
corporate_blocked if {
	input.target.classification == "corporate"
}

# 6. Dynamic spawning invariants (ADR-0016): max depth <= 2, privilege monotonicity
spawn_violation if {
	input.action.tool_name == "agent.spawn"
	input.action.spawn_depth > 2
}

spawn_violation if {
	input.action.tool_name == "agent.spawn"
	input.action.child_exceeds_parent_privileges == true
}

# 7. MCP Tool Poisoning / Rug-Pull Defense (ADR-0020 / OWASP ASI02 & ASI04)
mcp_rug_pull_blocked if {
	pinned := object.get(input.action, "mcp_pinned_sha256", "")
	pinned != ""
	actual := object.get(input.action, "mcp_descriptor_sha256", "")
	actual != pinned
}

# 8. MCP 2026-07-28 Elicitation Security: Form Mode forbidden for secrets/credentials/auth
mcp_form_secret_blocked if {
	object.get(input.action, "elicitation_mode", "") == "form"
	object.get(input.action, "elicitation_requests_secret", false) == true
}

hard_denied if { kill_switch_blocked }
hard_denied if { governance_blocked }
hard_denied if { lethal_trifecta_blocked }
hard_denied if { budget_blocked }
hard_denied if { corporate_blocked }
hard_denied if { spawn_violation }
hard_denied if { mcp_rug_pull_blocked }
hard_denied if { mcp_form_secret_blocked }

# -----------------------------------------------------------------------------
# Helpers: Prefix-Wildcard Matching, Agent Allowlist & Persistent Grants
# -----------------------------------------------------------------------------

matches_single_pattern(value, pattern) if {
	pattern == "*"
}

matches_single_pattern(value, pattern) if {
	pattern == value
}

matches_single_pattern(value, pattern) if {
	endswith(pattern, "*")
	prefix := trim_suffix(pattern, "*")
	startswith(value, prefix)
}

matches_pattern(value, patterns) if {
	some p in patterns
	matches_single_pattern(value, p)
}

tool_allowed_for_agent if {
	matches_pattern(input.action.tool_name, input.agent.allowed_tools)
}

grant_has_expiry(g) if {
	exp := object.get(g, "expires_at_ns", null)
	exp != null
}

grant_not_expired(g) if {
	not grant_has_expiry(g)
}

grant_not_expired(g) if {
	exp := object.get(g, "expires_at_ns", null)
	is_number(exp)
	exp > 0
	raw_now := object.get(input.system, "now_ns", 0)
	now_ns := effective_now_ns(raw_now)
	exp > now_ns
}

effective_now_ns(raw_now) := raw_now if {
	is_number(raw_now)
	raw_now > 0
} else := time.now_ns()

matching_grant contains g if {
	some g in input.grants
	g.active == true
	grant_not_expired(g)
	matches_pattern(input.target.project, g.projects)
	matches_pattern(input.target.environment, g.environments)
	matches_pattern(input.agent.name, g.agents)
	matches_pattern(input.action.tool_name, g.tools)
	risk_rank[input.action.risk_class] <= risk_rank[g.max_risk_class]
}

has_active_grant if {
	count(matching_grant) > 0
}

has_auto_deploy_grant if {
	some g in matching_grant
	g.allow_auto_deploy_low_risk == true
}

has_spawn_grant if {
	some g in matching_grant
	g.allow_dynamic_spawn == true
}

is_isolated_workspace if {
	input.target.environment in {"sandbox", "lab"}
}

# -----------------------------------------------------------------------------
# Decision Rules (mutually exclusive)
# -----------------------------------------------------------------------------

# R0: safe local read (always allowed for authorized tools)
decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R0"
}

# R1: external / web / infrastructure read-only (effective L1+)
decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R1"
	effective_autonomy_rank >= 1
}

# R2: full autonomous experimentation inside sandbox/lab OR grant-covered dev workspace
decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R2"
	is_isolated_workspace
	effective_autonomy_rank >= 2
}

decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R2"
	not is_isolated_workspace
	has_active_grant
	effective_autonomy_rank >= 3
}

# R3: reversible real-world / project actions
# 3a. Untainted + (preauthorized OR active persistent grant) at effective L3/L4 -> autonomous ALLOW
decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R3"
	input.action.tool_name != "evolution.auto_deploy"
	input.action.tool_name != "agent.spawn"
	input.run.tainted == false
	effective_autonomy_rank >= 3
	r3_authorized
}

r3_authorized if { input.target.preauthorized == true }
r3_authorized if { has_active_grant }

# 3b. Dynamic specialist spawning (R3): allowed when spawn grant active and invariants pass
decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R3"
	input.action.tool_name == "agent.spawn"
	effective_autonomy_rank >= 2
	has_spawn_grant
}

# 3c. Low-risk self-improvement auto-deploy (R3): allowed automatically ONLY when
#     eval_passed && guardian_passed && risk_tier == "low" && auto_deploy grant active
decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R3"
	input.action.tool_name == "evolution.auto_deploy"
	input.action.risk_tier == "low"
	input.action.eval_passed == true
	input.action.guardian_passed == true
	has_auto_deploy_grant
	effective_autonomy_rank >= 3
}

# 3d. R3 fallback to human approval (tainted run, L2 without grant, or non-preauthorized target)
decision := "require_approval" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R3"
	input.action.tool_name != "evolution.auto_deploy"
	input.action.tool_name != "agent.spawn"
	effective_autonomy_rank >= 2
	not r3_auto_eligible
}

r3_auto_eligible if {
	input.run.tainted == false
	effective_autonomy_rank >= 3
	r3_authorized
}

# 3e. Medium/high risk evolution deploy or missing evals -> human approval
decision := "require_approval" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R3"
	input.action.tool_name == "evolution.auto_deploy"
	effective_autonomy_rank >= 3
	not r3_auto_deploy_eligible
}

r3_auto_deploy_eligible if {
	input.action.risk_tier == "low"
	input.action.eval_passed == true
	input.action.guardian_passed == true
	has_auto_deploy_grant
}

# R4: irreversible external actions / critical systems ALWAYS require explicit human approval
#     (never voice-only to prevent audio replay / transcription mistakes)
decision := "require_approval" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R4"
	effective_autonomy_rank >= 3
	input.channel != "voice_only"
}

# -----------------------------------------------------------------------------
# Human-Readable Audit Reasons
# -----------------------------------------------------------------------------
reason := "global_kill_switch_active" if { kill_switch_blocked }
else := "governance_r5_admin_only" if { governance_blocked }
else := "lethal_trifecta_blocked" if { lethal_trifecta_blocked }
else := "run_budget_exceeded" if { budget_blocked }
else := "corporate_isolation_violation" if { corporate_blocked }
else := "dynamic_spawn_invariant_violation" if { spawn_violation }
else := "mcp_tool_rug_pull_hash_mismatch" if { mcp_rug_pull_blocked }
else := "mcp_form_elicitation_secret_forbidden" if { mcp_form_secret_blocked }
else := "tool_not_in_agent_allowlist" if { not tool_allowed_for_agent }
else := "voice_only_r4_forbidden" if {
	input.action.risk_class == "R4"
	input.channel == "voice_only"
}
else := "allowed_by_policy" if { decision == "allow" }
else := "tainted_run_requires_approval" if {
	decision == "require_approval"
	input.run.tainted == true
}
else := "human_approval_required" if { decision == "require_approval" }
