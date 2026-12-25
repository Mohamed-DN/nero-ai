package nero.tools

import rego.v1

# =============================================================================
# NERO AI — Tool Authorization Policy (PDP)
# Fail-closed: default is always "deny".
# Evaluated on every tool call by apps/tool-gateway (PEP).
# =============================================================================

default decision := "deny"

default reason := "denied_by_default"

# -----------------------------------------------------------------------------
# Hard Invariants (evaluated first via explicit guards)
# -----------------------------------------------------------------------------

# 1. Global Emergency Kill Switch blocks everything except R0 local reads
kill_switch_blocked if {
	input.system.kill_switch == true
	input.action.risk_class != "R0"
}

# 2. Governance / Security / Secrets (R5) is NEVER allowed for any agent
governance_blocked if {
	input.action.risk_class == "R5"
}

# 3. Lethal Trifecta: private data + untrusted content (tainted) + external egress
lethal_trifecta_blocked if {
	input.run.read_private_data == true
	input.run.tainted == true
	input.action.egress == true
}

# 4. Run budget exceeded (tokens, wall-time, or tool calls)
budget_blocked if {
	input.run.budget_exceeded == true
	input.action.risk_class != "R0"
}

# 5. ADR-0008: Abliterated models cannot run Guardian or write/egress tools
abliterated_blocked if {
	input.model.abliterated == true
	input.agent.name == "nero-guardian"
}

abliterated_blocked if {
	input.model.abliterated == true
	input.action.risk_class in {"R2", "R3", "R4", "R5"}
}

# 6. Target must not be tagged corporate/external-restricted (ADR-0010)
corporate_blocked if {
	input.target.classification == "corporate"
}

hard_denied if { kill_switch_blocked }
hard_denied if { governance_blocked }
hard_denied if { lethal_trifecta_blocked }
hard_denied if { budget_blocked }
hard_denied if { abliterated_blocked }
hard_denied if { corporate_blocked }

# Tool must be explicitly declared in the agent's allowlist
tool_allowed_for_agent if {
	input.action.tool_name in input.agent.allowed_tools
}

# -----------------------------------------------------------------------------
# Decision Rules
# -----------------------------------------------------------------------------

# R0: safe local read
decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R0"
}

# R1: external / infrastructure read-only (requires L1+)
decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R1"
	input.agent.autonomy in {"L1", "L2", "L3", "L4"}
}

# R2: reversible write strictly inside an isolated sandbox (requires L2+)
decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R2"
	input.target.environment == "sandbox"
	input.agent.autonomy in {"L2", "L3", "L4"}
}

# R3 (untainted, pre-authorized target): allowed automatically at L3/L4
decision := "allow" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R3"
	input.run.tainted == false
	input.target.preauthorized == true
	input.agent.autonomy in {"L3", "L4"}
}

# R3 (untainted at L2, or non-preauthorized target at L3/L4): requires HITL approval
decision := "require_approval" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R3"
	input.run.tainted == false
	input.agent.autonomy == "L2"
}

decision := "require_approval" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R3"
	input.run.tainted == false
	input.target.preauthorized == false
	input.agent.autonomy in {"L3", "L4"}
}

# R3 when run is tainted: downgraded to human approval (only at L3/L4)
decision := "require_approval" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R3"
	input.run.tainted == true
	input.agent.autonomy in {"L3", "L4"}
}

# R4: irreversible / high-impact actions ALWAYS require explicit human approval (L3/L4)
#     and cannot be approved via voice-only channel
decision := "require_approval" if {
	not hard_denied
	tool_allowed_for_agent
	input.action.risk_class == "R4"
	input.agent.autonomy in {"L3", "L4"}
	input.channel != "voice_only"
}

# -----------------------------------------------------------------------------
# Human-Readable Audit Reasons
# -----------------------------------------------------------------------------
reason := "global_kill_switch_active" if { kill_switch_blocked }
else := "governance_r5_admin_only" if { governance_blocked }
else := "lethal_trifecta_blocked" if { lethal_trifecta_blocked }
else := "run_budget_exceeded" if { budget_blocked }
else := "abliterated_model_forbidden" if { abliterated_blocked }
else := "corporate_isolation_violation" if { corporate_blocked }
else := "tool_not_in_agent_allowlist" if { not tool_allowed_for_agent }
else := "voice_only_r4_forbidden" if {
	input.action.risk_class == "R4"
	input.channel == "voice_only"
}
else := "allowed_by_policy" if { decision == "allow" }
else := "human_approval_required" if { decision == "require_approval" }
