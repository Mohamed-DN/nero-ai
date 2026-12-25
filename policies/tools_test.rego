package nero.tools_test

import rego.v1

import data.nero.tools

base_input := {
	"system": {"kill_switch": false},
	"channel": "web",
	"model": {"abliterated": false},
	"agent": {
		"name": "nero-ops",
		"autonomy": "L3",
		"allowed_tools": [
			"memory.search",
			"postgres.read_stats",
			"sandbox.exec",
			"forgejo.open_pr",
			"postgres.ddl_apply",
			"opa.update_policy",
			"http.post_external",
		],
	},
	"run": {
		"tainted": false,
		"read_private_data": false,
		"budget_exceeded": false,
	},
	"target": {
		"environment": "homelab",
		"preauthorized": true,
		"classification": "personal",
	},
	"action": {
		"tool_name": "postgres.read_stats",
		"risk_class": "R1",
		"egress": false,
	},
}

test_allow_r1_read_only if {
	tools.decision == "allow" with input as base_input
}

test_deny_r5_even_at_l4 if {
	inp := object.union(base_input, {
		"agent": object.union(base_input.agent, {"autonomy": "L4"}),
		"action": {"tool_name": "opa.update_policy", "risk_class": "R5", "egress": false},
	})
	tools.decision == "deny" with input as inp
	tools.reason == "governance_r5_admin_only" with input as inp
}

test_kill_switch_blocks_r1_but_allows_r0 if {
	inp_r1 := object.union(base_input, {"system": {"kill_switch": true}})
	tools.decision == "deny" with input as inp_r1
	tools.reason == "global_kill_switch_active" with input as inp_r1

	inp_r0 := object.union(inp_r1, {
		"action": {"tool_name": "memory.search", "risk_class": "R0", "egress": false},
	})
	tools.decision == "allow" with input as inp_r0
}

test_block_lethal_trifecta if {
	inp := object.union(base_input, {
		"run": {"tainted": true, "read_private_data": true, "budget_exceeded": false},
		"action": {"tool_name": "http.post_external", "risk_class": "R3", "egress": true},
	})
	tools.decision == "deny" with input as inp
	tools.reason == "lethal_trifecta_blocked" with input as inp
}

test_tainted_r3_downgraded_to_approval if {
	inp := object.union(base_input, {
		"run": {"tainted": true, "read_private_data": false, "budget_exceeded": false},
		"action": {"tool_name": "forgejo.open_pr", "risk_class": "R3", "egress": false},
	})
	tools.decision == "require_approval" with input as inp
}

test_r2_denied_outside_sandbox if {
	inp := object.union(base_input, {
		"target": {"environment": "production", "preauthorized": true, "classification": "personal"},
		"action": {"tool_name": "sandbox.exec", "risk_class": "R2", "egress": false},
	})
	tools.decision == "deny" with input as inp
}

test_r4_requires_approval_on_web_and_denied_on_voice_only if {
	inp_web := object.union(base_input, {
		"action": {"tool_name": "postgres.ddl_apply", "risk_class": "R4", "egress": false},
	})
	tools.decision == "require_approval" with input as inp_web

	inp_voice := object.union(inp_web, {"channel": "voice_only"})
	tools.decision == "deny" with input as inp_voice
	tools.reason == "voice_only_r4_forbidden" with input as inp_voice
}

test_abliterated_model_blocked_on_write_and_guardian if {
	inp_write := object.union(base_input, {
		"model": {"abliterated": true},
		"target": {"environment": "sandbox", "preauthorized": true, "classification": "personal"},
		"action": {"tool_name": "sandbox.exec", "risk_class": "R2", "egress": false},
	})
	tools.decision == "deny" with input as inp_write
	tools.reason == "abliterated_model_forbidden" with input as inp_write

	inp_guardian := object.union(base_input, {
		"model": {"abliterated": true},
		"agent": object.union(base_input.agent, {"name": "nero-guardian"}),
	})
	tools.decision == "deny" with input as inp_guardian
}

test_corporate_target_always_denied if {
	inp := object.union(base_input, {
		"target": {"environment": "homelab", "preauthorized": true, "classification": "corporate"},
	})
	tools.decision == "deny" with input as inp
	tools.reason == "corporate_isolation_violation" with input as inp
}
