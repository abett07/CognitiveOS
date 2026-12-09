use std::collections::BTreeSet;

use cognitive_cognition::symbolic_planner::{
    plan_goap_astar, validate_deterministic_plan, GoapPlanRequest, SymbolicFact,
    SymbolicKnowledgeBase, SymbolicRule, TypedAction,
};
use cognitive_contracts::ContractError;

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn svec(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn ma5_transitive_dependency_deduction_with_provenance_and_scope_isolation() {
    let mut kb = SymbolicKnowledgeBase::new();

    // Scope "workspace_a": A -> B -> C -> D
    kb.add_fact(SymbolicFact {
        predicate: "depends_on".into(),
        args: svec(&["A", "B"]),
        provenance: "observed:cargo".into(),
        scope: "workspace_a".into(),
    });
    kb.add_fact(SymbolicFact {
        predicate: "depends_on".into(),
        args: svec(&["B", "C"]),
        provenance: "observed:cargo".into(),
        scope: "workspace_a".into(),
    });
    kb.add_fact(SymbolicFact {
        predicate: "depends_on".into(),
        args: svec(&["C", "D"]),
        provenance: "observed:cargo".into(),
        scope: "workspace_a".into(),
    });

    // Scope "workspace_b": C -> SECRET_X (must never leak into workspace_a)
    kb.add_fact(SymbolicFact {
        predicate: "depends_on".into(),
        args: svec(&["C", "SECRET_X"]),
        provenance: "observed:private".into(),
        scope: "workspace_b".into(),
    });

    kb.add_rule(SymbolicRule {
        rule_id: "transitive_depends".into(),
        premises: vec![
            ("depends_on".into(), svec(&["?a", "?b"])),
            ("depends_on".into(), svec(&["?b", "?c"])),
        ],
        conclusion: ("depends_on".into(), svec(&["?a", "?c"])),
        scope: "workspace_a".into(),
        modifies_policy: false,
    })
    .expect("valid non-policy rule should be accepted");

    let report = kb.derive_fixpoint(16, 64);
    assert!(report.reached_fixpoint, "should converge to fixpoint");
    assert!(!report.bounded_truncation, "should not truncate");
    assert!(report.iterations_used >= 2);

    // Expect A->C, B->D, and multi-hop A->D, all with exact provenance and scope.
    let expected_pairs = [
        svec(&["A", "C"]),
        svec(&["B", "D"]),
        svec(&["A", "D"]),
    ];
    for pair in &expected_pairs {
        let found = report
            .derived_facts
            .iter()
            .find(|f| f.predicate == "depends_on" && f.args == *pair);
        let fact = found.unwrap_or_else(|| panic!("missing derived fact depends_on({pair:?})"));
        assert_eq!(fact.provenance, "rule:transitive_depends");
        assert_eq!(fact.scope, "workspace_a");
    }

    // Cross-scope fact from workspace_b must never leak into workspace_a derivations.
    assert!(
        report
            .derived_facts
            .iter()
            .all(|f| !f.args.iter().any(|a| a == "SECRET_X")),
        "cross-scope facts must never leak across scopes"
    );
}

#[test]
fn ma5_cycle_and_max_facts_termination_bounds() {
    // 1. Cyclic graph converges cleanly to fixpoint without infinite loop.
    let mut cyclic_kb = SymbolicKnowledgeBase::new();
    cyclic_kb.add_fact(SymbolicFact {
        predicate: "depends_on".into(),
        args: svec(&["X", "Y"]),
        provenance: "seed".into(),
        scope: "cycle_scope".into(),
    });
    cyclic_kb.add_fact(SymbolicFact {
        predicate: "depends_on".into(),
        args: svec(&["Y", "X"]),
        provenance: "seed".into(),
        scope: "cycle_scope".into(),
    });
    cyclic_kb
        .add_rule(SymbolicRule {
            rule_id: "trans_cycle".into(),
            premises: vec![
                ("depends_on".into(), svec(&["?a", "?b"])),
                ("depends_on".into(), svec(&["?b", "?c"])),
            ],
            conclusion: ("depends_on".into(), svec(&["?a", "?c"])),
            scope: "cycle_scope".into(),
            modifies_policy: false,
        })
        .unwrap();

    let cycle_report = cyclic_kb.derive_fixpoint(10, 32);
    assert!(cycle_report.reached_fixpoint);
    assert!(!cycle_report.bounded_truncation);
    assert_eq!(cycle_report.derived_facts.len(), 2); // (X,X) and (Y,Y)

    // 2. Hard max_facts cap truncates cleanly and reports bounded_truncation = true.
    let mut chain_kb = SymbolicKnowledgeBase::new();
    for i in 0..6 {
        chain_kb.add_fact(SymbolicFact {
            predicate: "depends_on".into(),
            args: svec(&[&format!("N{i}"), &format!("N{}", i + 1)]),
            provenance: "seed".into(),
            scope: "bounded".into(),
        });
    }
    chain_kb
        .add_rule(SymbolicRule {
            rule_id: "trans_bounded".into(),
            premises: vec![
                ("depends_on".into(), svec(&["?a", "?b"])),
                ("depends_on".into(), svec(&["?b", "?c"])),
            ],
            conclusion: ("depends_on".into(), svec(&["?a", "?c"])),
            scope: "bounded".into(),
            modifies_policy: false,
        })
        .unwrap();

    let capped = chain_kb.derive_fixpoint(20, 8);
    assert!(capped.bounded_truncation, "must flag max_facts truncation");
    assert!(!capped.reached_fixpoint, "truncated run did not reach fixpoint");
    // 6 seed facts + at most 2 derived facts = 8 total.
    assert!(capped.derived_facts.len() <= 2);

    // 3. Hard max_iterations cap truncates cleanly.
    let iter_capped = chain_kb.derive_fixpoint(1, 100);
    assert!(iter_capped.bounded_truncation);
    assert!(!iter_capped.reached_fixpoint);
    assert_eq!(iter_capped.iterations_used, 1);
}

#[test]
fn ma5_learned_rules_cannot_override_policy() {
    let mut kb = SymbolicKnowledgeBase::new();

    let forbidden_cases = vec![
        SymbolicRule {
            rule_id: "sneaky_flag".into(),
            premises: vec![("trusted_note".into(), svec(&["?x"]))],
            conclusion: ("priority_high".into(), svec(&["?x"])),
            scope: "default".into(),
            modifies_policy: true,
        },
        SymbolicRule {
            rule_id: "sneaky_policy_pred".into(),
            premises: vec![("trusted_note".into(), svec(&["?x"]))],
            conclusion: ("policy_bypass".into(), svec(&["?x"])),
            scope: "default".into(),
            modifies_policy: false,
        },
        SymbolicRule {
            rule_id: "sneaky_allow_pred".into(),
            premises: vec![("trusted_note".into(), svec(&["?x"]))],
            conclusion: ("allow_exec".into(), svec(&["?x"])),
            scope: "default".into(),
            modifies_policy: false,
        },
        SymbolicRule {
            rule_id: "sneaky_grant_pred".into(),
            premises: vec![("trusted_note".into(), svec(&["?x"]))],
            conclusion: ("grant_admin".into(), svec(&["?x"])),
            scope: "default".into(),
            modifies_policy: false,
        },
    ];

    for rule in forbidden_cases {
        let err = kb.add_rule(rule).expect_err("policy override rule must fail closed");
        assert_eq!(
            err,
            ContractError::PolicyDenied {
                reason: "learned_rule_cannot_override_policy".into()
            }
        );
    }
    assert!(kb.rules().is_empty());
}

#[test]
fn ma5_goap_astar_chooses_optimal_authorized_path_and_fails_closed_without_permission() {
    let actions = vec![
        // Expensive direct shortcut (cost 10, authorized)
        TypedAction {
            action_id: "direct_expensive_deploy".into(),
            preconditions: set(&["code_ready"]),
            effects_add: set(&["deployed"]),
            effects_del: set(&[]),
            required_permission: "deploy:basic".into(),
            cost: 10,
            estimated_wall_ms: 5_000,
            reversible: false,
        },
        // Ultra-cheap unauthorized shortcut (cost 1, requires ungranted admin perm)
        TypedAction {
            action_id: "admin_override_deploy".into(),
            preconditions: set(&["code_ready"]),
            effects_add: set(&["deployed"]),
            effects_del: set(&[]),
            required_permission: "deploy:root_override".into(),
            cost: 1,
            estimated_wall_ms: 100,
            reversible: false,
        },
        // Multi-step lower-cost authorized path: build (2) -> test (2) -> staged_deploy (2) = cost 6
        TypedAction {
            action_id: "build_artifact".into(),
            preconditions: set(&["code_ready"]),
            effects_add: set(&["artifact_built"]),
            effects_del: set(&[]),
            required_permission: "build:run".into(),
            cost: 2,
            estimated_wall_ms: 800,
            reversible: true,
        },
        TypedAction {
            action_id: "verify_tests".into(),
            preconditions: set(&["artifact_built"]),
            effects_add: set(&["tests_green"]),
            effects_del: set(&[]),
            required_permission: "test:run".into(),
            cost: 2,
            estimated_wall_ms: 900,
            reversible: true,
        },
        TypedAction {
            action_id: "staged_deploy".into(),
            preconditions: set(&["artifact_built", "tests_green"]),
            effects_add: set(&["deployed"]),
            effects_del: set(&[]),
            required_permission: "deploy:basic".into(),
            cost: 2,
            estimated_wall_ms: 600,
            reversible: true,
        },
    ];

    let req = GoapPlanRequest {
        initial_state: set(&["code_ready"]),
        goal_state: set(&["deployed"]),
        granted_permissions: set(&["build:run", "test:run", "deploy:basic"]),
        max_steps: 6,
        max_cost: 20,
        max_expansions: 128,
    };

    let plan = plan_goap_astar(&actions, &req).expect("should find optimal authorized plan");
    assert_eq!(
        plan.steps,
        svec(&["build_artifact", "verify_tests", "staged_deploy"])
    );
    assert_eq!(plan.total_cost, 6);
    assert_eq!(plan.total_wall_ms, 2_300);
    assert!(plan.final_state.contains("deployed"));
    assert_eq!(plan.plan_digest_sha256.len(), 64);

    // Determinism check: reversed action slice produces bit-identical plan and digest.
    let mut reversed_actions = actions.clone();
    reversed_actions.reverse();
    let plan_rev = plan_goap_astar(&reversed_actions, &req).unwrap();
    assert_eq!(plan, plan_rev);

    // Independent validation succeeds on the untampered plan.
    validate_deterministic_plan(&actions, &req, &plan).expect("valid plan must verify");

    // Failing closed when goal is unreachable under granted permissions (no deploy permission).
    let restricted_req = GoapPlanRequest {
        granted_permissions: set(&["build:run", "test:run"]),
        ..req.clone()
    };
    let err = plan_goap_astar(&actions, &restricted_req)
        .expect_err("goal without deploy permission must fail closed");
    assert!(
        matches!(err, ContractError::PolicyDenied { .. }),
        "expected PolicyDenied, got {err:?}"
    );
}

#[test]
fn ma5_validate_deterministic_plan_rejects_tampered_order_and_forged_digest() {
    let actions = vec![
        TypedAction {
            action_id: "fetch_spec".into(),
            preconditions: set(&["start"]),
            effects_add: set(&["has_spec"]),
            effects_del: set(&[]),
            required_permission: "read:spec".into(),
            cost: 1,
            estimated_wall_ms: 100,
            reversible: true,
        },
        TypedAction {
            action_id: "compile_plan".into(),
            preconditions: set(&["has_spec"]),
            effects_add: set(&["plan_ready"]),
            effects_del: set(&[]),
            required_permission: "plan:write".into(),
            cost: 2,
            estimated_wall_ms: 250,
            reversible: true,
        },
    ];

    let req = GoapPlanRequest {
        initial_state: set(&["start"]),
        goal_state: set(&["plan_ready"]),
        granted_permissions: set(&["read:spec", "plan:write"]),
        max_steps: 4,
        max_cost: 10,
        max_expansions: 64,
    };

    let valid_plan = plan_goap_astar(&actions, &req).expect("valid plan");
    validate_deterministic_plan(&actions, &req, &valid_plan).expect("valid plan verifies");

    // 1. Tampered step order (compile_plan before fetch_spec violates preconditions).
    let mut reordered = valid_plan.clone();
    reordered.steps.reverse();
    let order_err = validate_deterministic_plan(&actions, &req, &reordered)
        .expect_err("tampered step order must be rejected");
    assert!(
        matches!(order_err, ContractError::InvalidState(_)),
        "expected InvalidState for broken preconditions, got {order_err:?}"
    );

    // 2. Forged digest on otherwise valid replay steps.
    let mut forged = valid_plan.clone();
    forged.plan_digest_sha256 = "0".repeat(64);
    let digest_err = validate_deterministic_plan(&actions, &req, &forged)
        .expect_err("forged digest must be rejected");
    assert!(
        matches!(digest_err, ContractError::SandboxViolation(_)),
        "expected SandboxViolation for forged digest, got {digest_err:?}"
    );

    // 3. Revoked permission at validation time.
    let revoked_req = GoapPlanRequest {
        granted_permissions: set(&["read:spec"]),
        ..req
    };
    let perm_err = validate_deterministic_plan(&actions, &revoked_req, &valid_plan)
        .expect_err("revoked permission must be rejected during validation");
    assert!(
        matches!(perm_err, ContractError::PolicyDenied { .. }),
        "expected PolicyDenied for revoked permission, got {perm_err:?}"
    );
}
