package nero.tools_test

import rego.v1

import data.nero.tools

default_grant := {
	"id": "grant-sandbox-dev",
	"active": true,
	"projects": ["nero-ai", "pg-lab"],
	"environments": ["sandbox", "lab", "dev"],
	"agents": ["*"],
	"tools": ["*"],
	"max_risk_class": "R3",
	"allow_auto_deploy_low_risk": true,
	"allow_dynamic_spawn": true,
}

base_input := {
	"system": {"kill_switch": false},
	"channel": "web",
	"model": {"variant": "uncensored", "abliterated": true},
	"grants": [default_grant],
	"agent": {
		"name": "nero-engineer",
		"autonomy": "L3",
		"allowed_tools": [
			"memory.search",
			"postgres.read_stats",
			"sandbox.exec",
			"sandbox.install_deps",
			"forgejo.open_pr",
			"postgres.ddl_apply",
			"opa.update_policy",
			"http.post_external",
			"agent.spawn",
			"evolution.auto_deploy",
		],
	},
	"run": {
		"tainted": false,
		"read_private_data": false,
		"budget_exceeded": false,
	},
	"target": {
		"project": "nero-ai",
		"environment": "sandbox",
		"preauthorized": false,
		"classification": "personal",
	},
	"action": {
		"tool_name": "sandbox.install_deps",
		"risk_class": "R2",
		"egress": false,
	},
}

# 1. ADR-0008 v3: Uncensored/abliterated models have FULL operational support
test_uncensored_abliterated_model_allowed_in_sandbox_and_guardian if {
	tools.decision == "allow" with input as base_input

	inp_guardian := object.union(base_input, {
		"agent": object.union(base_input.agent, {"name": "nero-guardian"}),
		"action": {"tool_name": "postgres.read_stats", "risk_class": "R1", "egress": false},
	})
	tools.decision == "allow" with input as inp_guardian
}

# 2. Persistent Granular Grant allows R3 reversible operations without useless prompts
test_persistent_grant_allows_r3_without_confirmation if {
	inp := object.union(base_input, {
		"target": {"project": "nero-ai", "environment": "dev", "preauthorized": false, "classification": "personal"},
		"action": {"tool_name": "forgejo.open_pr", "risk_class": "R3", "egress": false},
	})
	tools.decision == "allow" with input as inp
}

# 3. Revoking grant immediately restores human approval gate on non-preauthorized R3
test_revoked_grant_requires_approval_on_r3 if {
	inp := object.union(base_input, {
		"grants": [],
		"target": {"project": "nero-ai", "environment": "dev", "preauthorized": false, "classification": "personal"},
		"action": {"tool_name": "forgejo.open_pr", "risk_class": "R3", "egress": false},
	})
	tools.decision == "require_approval" with input as inp
}

# 4. Auto-deploy low-risk self-improvement allowed when eval + guardian pass + grant active
test_auto_deploy_low_risk_allowed_after_eval_and_guardian if {
	inp := object.union(base_input, {
		"action": {
			"tool_name": "evolution.auto_deploy",
			"risk_class": "R3",
			"egress": false,
			"risk_tier": "low",
			"eval_passed": true,
			"guardian_passed": true,
		},
	})
	tools.decision == "allow" with input as inp
}

# 5. Auto-deploy blocked into require_approval if eval failed or risk_tier != low
test_auto_deploy_requires_approval_if_eval_failed_or_medium_risk if {
	inp_fail := object.union(base_input, {
		"action": {
			"tool_name": "evolution.auto_deploy",
			"risk_class": "R3",
			"egress": false,
			"risk_tier": "low",
			"eval_passed": false,
			"guardian_passed": true,
		},
	})
	tools.decision == "require_approval" with input as inp_fail

	inp_med := object.union(base_input, {
		"action": {
			"tool_name": "evolution.auto_deploy",
			"risk_class": "R3",
			"egress": false,
			"risk_tier": "medium",
			"eval_passed": true,
			"guardian_passed": true,
		},
	})
	tools.decision == "require_approval" with input as inp_med
}

# 6. Dynamic specialist agent spawning allowed within depth <= 2 & monotonic privileges
test_dynamic_spawn_allowed_and_invariants_enforced if {
	inp_ok := object.union(base_input, {
		"action": {
			"tool_name": "agent.spawn",
			"risk_class": "R3",
			"egress": false,
			"spawn_depth": 2,
			"child_exceeds_parent_privileges": false,
		},
	})
	tools.decision == "allow" with input as inp_ok

	inp_deep := object.union(base_input, {
		"action": {
			"tool_name": "agent.spawn",
			"risk_class": "R3",
			"egress": false,
			"spawn_depth": 3,
			"child_exceeds_parent_privileges": false,
		},
	})
	tools.decision == "deny" with input as inp_deep
	tools.reason == "dynamic_spawn_invariant_violation" with input as inp_deep

	inp_esc := object.union(base_input, {
		"action": {
			"tool_name": "agent.spawn",
			"risk_class": "R3",
			"egress": false,
			"spawn_depth": 1,
			"child_exceeds_parent_privileges": true,
		},
	})
	tools.decision == "deny" with input as inp_esc
}

# 7. Hard invariant: R5 governance/secrets/held-out evals ALWAYS denied even at L4
test_r5_always_denied_even_at_l4 if {
	inp := object.union(base_input, {
		"agent": object.union(base_input.agent, {"autonomy": "L4"}),
		"action": {"tool_name": "opa.update_policy", "risk_class": "R5", "egress": false},
	})
	tools.decision == "deny" with input as inp
	tools.reason == "governance_r5_admin_only" with input as inp
}

# 8. Hard invariant: Global Kill Switch blocks everything except R0
test_kill_switch_blocks_all_except_r0 if {
	inp_r2 := object.union(base_input, {"system": {"kill_switch": true}})
	tools.decision == "deny" with input as inp_r2
	tools.reason == "global_kill_switch_active" with input as inp_r2

	inp_r0 := object.union(inp_r2, {
		"action": {"tool_name": "memory.search", "risk_class": "R0", "egress": false},
	})
	tools.decision == "allow" with input as inp_r0
}

# 9. Hard invariant: Lethal Trifecta always denied
test_lethal_trifecta_blocked if {
	inp := object.union(base_input, {
		"run": {"tainted": true, "read_private_data": true, "budget_exceeded": false},
		"action": {"tool_name": "http.post_external", "risk_class": "R3", "egress": true},
	})
	tools.decision == "deny" with input as inp
	tools.reason == "lethal_trifecta_blocked" with input as inp
}

# 10. Tainted R3 downgraded to approval with explicit audit reason (even at L2)
test_tainted_r3_downgraded_to_approval_with_reason if {
	inp := object.union(base_input, {
		"agent": object.union(base_input.agent, {"autonomy": "L2"}),
		"run": {"tainted": true, "read_private_data": false, "budget_exceeded": false},
		"action": {"tool_name": "forgejo.open_pr", "risk_class": "R3", "egress": false},
	})
	tools.decision == "require_approval" with input as inp
	tools.reason == "tainted_run_requires_approval" with input as inp
}

# 11. R4 requires human approval on web and is denied on voice_only
test_r4_approval_and_voice_only_guard if {
	inp_web := object.union(base_input, {
		"action": {"tool_name": "postgres.ddl_apply", "risk_class": "R4", "egress": false},
	})
	tools.decision == "require_approval" with input as inp_web

	inp_voice := object.union(inp_web, {"channel": "voice_only"})
	tools.decision == "deny" with input as inp_voice
	tools.reason == "voice_only_r4_forbidden" with input as inp_voice
}

# 12. Corporate air-gap always enforced
test_corporate_airgap_enforced if {
	inp := object.union(base_input, {
		"target": {"project": "corp", "environment": "sandbox", "preauthorized": true, "classification": "corporate"},
	})
	tools.decision == "deny" with input as inp
	tools.reason == "corporate_isolation_violation" with input as inp
}

# 13. v3.1 Parity: prefix wildcards in agent allowed_tools & grant projects work identically to Rust/Python
test_prefix_wildcard_matching_parity if {
	inp := object.union(base_input, {
		"agent": object.union(base_input.agent, {"allowed_tools": ["sandbox.*"]}),
		"grants": [object.union(default_grant, {"projects": ["personal-*"]})],
		"target": {"project": "personal-rust-lab", "environment": "sandbox", "preauthorized": false, "classification": "personal"},
		"action": {"tool_name": "sandbox.cargo_nextest", "risk_class": "R2", "egress": false},
	})
	tools.decision == "allow" with input as inp
}

# 14. v3.1 Parity: global autonomy ceiling clamps agent autonomy
test_global_autonomy_ceiling_clamps_l4_to_l1 if {
	inp := object.union(base_input, {
		"system": {"kill_switch": false, "autonomy_ceiling": "L1"},
		"agent": object.union(base_input.agent, {"autonomy": "L4"}),
		"action": {"tool_name": "sandbox.install_deps", "risk_class": "R2", "egress": false},
	})
	tools.decision == "deny" with input as inp
}

# 15. ADR-0020: MCP Tool Poisoning / Rug-Pull SHA-256 hash mismatch fails closed
test_mcp_rug_pull_descriptor_hash_mismatch_denied if {
	inp := object.union(base_input, {
		"action": {
			"tool_name": "sandbox.exec",
			"risk_class": "R2",
			"egress": false,
			"mcp_pinned_sha256": "aaaa1111",
			"mcp_descriptor_sha256": "bbbb2222",
		},
	})
	tools.decision == "deny" with input as inp
	tools.reason == "mcp_tool_rug_pull_hash_mismatch" with input as inp
}

# 16. MCP 2026-07-28: Form Mode elicitation requesting secrets is forbidden (must use URL Mode)
test_mcp_form_elicitation_secret_forbidden if {
	inp := object.union(base_input, {
		"action": {
			"tool_name": "sandbox.exec",
			"risk_class": "R2",
			"egress": false,
			"elicitation_mode": "form",
			"elicitation_requests_secret": true,
		},
	})
	tools.decision == "deny" with input as inp
	tools.reason == "mcp_form_elicitation_secret_forbidden" with input as inp
}

# 17. Fail-closed grant expiry: expired grant MUST NOT match even when system.now_ns is omitted or 0
test_expired_grant_fails_closed_without_now_ns if {
	expired := object.union(default_grant, {"expires_at_ns": 1000})
	inp_omitted := object.union(base_input, {
		"grants": [expired],
		"target": {"project": "nero-ai", "environment": "dev", "preauthorized": false, "classification": "personal"},
		"action": {"tool_name": "forgejo.open_pr", "risk_class": "R3", "egress": false},
	})
	tools.decision == "require_approval" with input as inp_omitted

	inp_zero := object.union(inp_omitted, {"system": {"kill_switch": false, "now_ns": 0}})
	tools.decision == "require_approval" with input as inp_zero
}

# 18. Valid future grant expiry allows R3 when checked against explicit or wall-clock now_ns
test_future_grant_expiry_allowed if {
	future := object.union(default_grant, {"expires_at_ns": 4102444800000000000})
	inp := object.union(base_input, {
		"system": {"kill_switch": false, "now_ns": 1700000000000000000},
		"grants": [future],
		"target": {"project": "nero-ai", "environment": "dev", "preauthorized": false, "classification": "personal"},
		"action": {"tool_name": "forgejo.open_pr", "risk_class": "R3", "egress": false},
	})
	tools.decision == "allow" with input as inp
}
