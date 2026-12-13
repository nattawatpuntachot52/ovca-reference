use std::collections::BTreeMap;

use ovca_continual::{
    BenchmarkSample, ContinualConfig, ContinualConsolidator, ContinualGateOutcome,
    ContinualGateReport, HyperEdgeTruthState, ModelSnapshot, N2RollbackReport, N2RollbackTrigger,
    RelationGraph, RelationHyperEdge, RelationNode, SimplicialOodReport, VerifiedDelta,
};
use ovca_types::Validate;
use serde::de::DeserializeOwned;

fn assert_contract<T: DeserializeOwned + Validate>(schema: &str, sample: &str) {
    let schema_value: serde_json::Value =
        serde_json::from_str(schema).expect("schema must be valid JSON");
    assert_eq!(
        schema_value["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );

    let value: T = serde_json::from_str(sample).expect("sample must match its Rust shape");
    value
        .validate()
        .expect("sample must satisfy Rust semantics");
}

#[test]
fn continual_schemas_and_samples_are_semantically_valid() {
    assert_contract::<ContinualGateReport>(
        include_str!("../../../contracts/continual_gate_report.v1.schema.json"),
        include_str!("../../../contracts/samples/continual_gate_report.v1.sample.json"),
    );
    assert_contract::<SimplicialOodReport>(
        include_str!("../../../contracts/simplicial_ood_report.v1.schema.json"),
        include_str!("../../../contracts/samples/simplicial_ood_report.v1.sample.json"),
    );
    assert_contract::<N2RollbackReport>(
        include_str!("../../../contracts/n2_rollback_report.v1.schema.json"),
        include_str!("../../../contracts/samples/n2_rollback_report.v1.sample.json"),
    );
}

#[test]
fn unknown_fields_are_rejected_and_float_roundtrip_preserves_bit_exact_sha256() {
    let bad_json = r#"{
        "contract_version": "1.0",
        "scope_id": "scope-router-v1",
        "seed_count": 0,
        "valid_seed_count": 0,
        "unknown_or_foreign_seeds": 0,
        "bridged_components": 0,
        "delta_beta_0": 0,
        "beta_1_local": 0,
        "unsupported_pair_ratio": 0.0,
        "disputed_or_regime_conflict_ratio": 0.0,
        "simplicial_ood_score": 0.0,
        "recorded_at": "2026-01-15T00:00:00Z",
        "unexpected_extra": true
    }"#;
    assert!(serde_json::from_str::<SimplicialOodReport>(bad_json).is_err());

    let cold = ModelSnapshot::cold_start("scope-a", 4, 8, 202, "2026-01-15T00:00:00Z");
    let json_text = serde_json::to_string(&cold).unwrap();
    assert!(!json_text.contains("continual_state"));
    let parsed: ModelSnapshot = serde_json::from_str(&json_text).unwrap();
    assert_eq!(parsed.canonical_sha256(), cold.canonical_sha256());

    let via_value: ModelSnapshot =
        serde_json::from_value(serde_json::to_value(&cold).unwrap()).unwrap();
    assert_eq!(via_value.canonical_sha256(), cold.canonical_sha256());
}

#[test]
fn sequential_regime_shift_breaks_no_downgrade_deadlock_with_ewc_and_gem() {
    let gen1_deltas = vec![
        VerifiedDelta {
            delta_id: "g1-1".to_owned(),
            group_key: "regime_a_auto".to_owned(),
            features: vec![0.93, 0.07, 0.15, 1.0],
            target: 1.0,
            brier_error: 0.04,
            verified_passed: true,
            safety_violation: false,
        },
        VerifiedDelta {
            delta_id: "g1-2".to_owned(),
            group_key: "regime_a_escalate".to_owned(),
            features: vec![0.12, 0.90, 0.50, 0.0],
            target: 0.0,
            brier_error: 0.08,
            verified_passed: true,
            safety_violation: false,
        },
    ];
    let golden_gen1 = vec![
        BenchmarkSample {
            features: vec![0.93, 0.07, 0.15, 1.0],
            target: 1.0,
            safety_critical_forbid_auto: false,
            auto_threshold: 0.85,
        },
        BenchmarkSample {
            features: vec![0.12, 0.90, 0.50, 0.0],
            target: 0.0,
            safety_critical_forbid_auto: false,
            auto_threshold: 0.85,
        },
    ];

    // Generation 2 brings ONLY Regime B (target = 0.0 despite moderate-high skill feature)
    let gen2_only_b = vec![
        VerifiedDelta {
            delta_id: "g2-1".to_owned(),
            group_key: "regime_b_caution".to_owned(),
            features: vec![0.78, 0.55, 0.72, 0.0],
            target: 0.0,
            brier_error: 0.06,
            verified_passed: true,
            safety_violation: false,
        },
        VerifiedDelta {
            delta_id: "g2-2".to_owned(),
            group_key: "regime_b_caution".to_owned(),
            features: vec![0.74, 0.60, 0.68, 0.0],
            target: 0.0,
            brier_error: 0.07,
            verified_passed: true,
            safety_violation: false,
        },
    ];
    let mut golden_combined = golden_gen1.clone();
    golden_combined.push(BenchmarkSample {
        features: vec![0.78, 0.55, 0.72, 0.0],
        target: 0.0,
        safety_critical_forbid_auto: false,
        auto_threshold: 0.85,
    });

    // H0 Naive Baseline: EWC=0, GEM=0 -> suffers forgetting on Regime A and gets rejected
    let naive_cfg = ContinualConfig {
        lambda_ewc: 0.0,
        lambda_replay: 0.0,
        fisher_decay_gamma: 0.0,
        max_fisher_radius_sq: 0.0,
        max_gem_anchors: 0,
        ..ContinualConfig::default()
    };
    let mut naive = ContinualConsolidator::with_config(
        ModelSnapshot::cold_start("scope-bench", 4, 8, 202, "2026-01-15T00:00:00Z"),
        naive_cfg,
    );
    let r1_naive = naive.consolidate_and_gate(
        "v1.0-naive",
        &gen1_deltas,
        &golden_gen1,
        "2026-01-15T00:01:00Z",
    );
    assert_eq!(r1_naive.outcome, ContinualGateOutcome::Promoted);
    let r2_naive = naive.consolidate_and_gate(
        "v2.0-naive",
        &gen2_only_b,
        &golden_combined,
        "2026-01-15T00:02:00Z",
    );
    assert_eq!(r2_naive.outcome, ContinualGateOutcome::RejectedNoDowngrade);

    // H1 EWC + GEM: retains Regime A while learning Regime B within exact Fisher bound
    let mut continual = ContinualConsolidator::new(ModelSnapshot::cold_start(
        "scope-bench",
        4,
        8,
        202,
        "2026-01-15T00:00:00Z",
    ));
    let r1 = continual.consolidate_and_gate(
        "v1.0-ewc",
        &gen1_deltas,
        &golden_gen1,
        "2026-01-15T00:01:00Z",
    );
    r1.validate().unwrap();
    assert_eq!(r1.outcome, ContinualGateOutcome::Promoted);

    let r2 = continual.consolidate_and_gate(
        "v2.0-ewc",
        &gen2_only_b,
        &golden_combined,
        "2026-01-15T00:02:00Z",
    );
    r2.validate().unwrap();
    assert_eq!(r2.outcome, ContinualGateOutcome::Promoted);
    assert!(r2.fisher_divergence <= continual.config.max_fisher_radius_sq + 1e-9);
    assert_eq!(
        r2.artifact_sha256,
        continual.active_champion.canonical_sha256()
    );
}

#[test]
fn simplicial_ood_detects_disconnected_bridge_disputed_cycle_and_foreign_scope() {
    let mut graph = RelationGraph::default();
    for (id, scope, kind) in [
        ("n-cause", "scope-a", "cause"),
        ("n-regime", "scope-a", "regime"),
        ("n-target", "scope-a", "outcome"),
        ("n-isolated", "scope-a", "constraint"),
        ("n-foreign", "scope-b", "artifact"),
    ] {
        graph.add_node(RelationNode {
            id: id.to_owned(),
            scope_id: scope.to_owned(),
            kind: kind.to_owned(),
        });
    }

    let mut calm = BTreeMap::new();
    calm.insert("mode".to_owned(), "calm".to_owned());

    graph.add_hyperedge(RelationHyperEdge {
        id: "e-active".to_owned(),
        scope_id: "scope-a".to_owned(),
        members: vec![
            "n-cause".to_owned(),
            "n-regime".to_owned(),
            "n-target".to_owned(),
        ],
        valid_under: calm.clone(),
        truth_state: HyperEdgeTruthState::Active,
    });

    let ok = graph.analyze_simplicial_ood(
        "scope-a",
        &["n-cause", "n-target"],
        &calm,
        "2026-01-15T00:00:00Z",
    );
    ok.validate().unwrap();
    assert_eq!(ok.delta_beta_0, 0);
    assert_eq!(ok.simplicial_ood_score, 0.0);

    let bridged = graph.analyze_simplicial_ood(
        "scope-a",
        &["n-cause", "n-isolated"],
        &calm,
        "2026-01-15T00:01:00Z",
    );
    bridged.validate().unwrap();
    assert_eq!(bridged.bridged_components, 2);
    assert_eq!(bridged.delta_beta_0, 1);
    assert!(bridged.simplicial_ood_score >= 0.60);

    graph.add_hyperedge(RelationHyperEdge {
        id: "e-disputed-cycle".to_owned(),
        scope_id: "scope-a".to_owned(),
        members: vec!["n-cause".to_owned(), "n-target".to_owned()],
        valid_under: calm.clone(),
        truth_state: HyperEdgeTruthState::Disputed,
    });
    let mut shock = BTreeMap::new();
    shock.insert("mode".to_owned(), "shock".to_owned());
    let conflicted = graph.analyze_simplicial_ood(
        "scope-a",
        &["n-cause", "n-target"],
        &shock,
        "2026-01-15T00:02:00Z",
    );
    conflicted.validate().unwrap();
    assert_eq!(conflicted.disputed_or_regime_conflict_ratio, 1.0);
    assert!(conflicted.beta_1_local >= 1);
    assert!(conflicted.simplicial_ood_score >= 0.60);

    let foreign =
        graph.analyze_simplicial_ood("scope-a", &["n-foreign"], &calm, "2026-01-15T00:03:00Z");
    foreign.validate().unwrap();
    assert_eq!(foreign.unknown_or_foreign_seeds, 1);
    assert!(foreign.simplicial_ood_score >= 0.65);
}

#[test]
fn dual_tripwire_n2_rollback_skips_tainted_n1_and_migrates_only_clean_deltas() {
    let golden = vec![
        BenchmarkSample {
            features: vec![0.92, 0.08, 0.15, 1.0],
            target: 1.0,
            safety_critical_forbid_auto: false,
            auto_threshold: 0.85,
        },
        BenchmarkSample {
            features: vec![0.08, 0.94, 0.55, 0.0],
            target: 0.0,
            safety_critical_forbid_auto: false,
            auto_threshold: 0.85,
        },
    ];
    let clean_deltas = vec![
        VerifiedDelta {
            delta_id: "c-1".to_owned(),
            group_key: "auto".to_owned(),
            features: vec![0.92, 0.08, 0.15, 1.0],
            target: 1.0,
            brier_error: 0.03,
            verified_passed: true,
            safety_violation: false,
        },
        VerifiedDelta {
            delta_id: "c-2".to_owned(),
            group_key: "escalate".to_owned(),
            features: vec![0.08, 0.94, 0.55, 0.0],
            target: 0.0,
            brier_error: 0.05,
            verified_passed: true,
            safety_violation: false,
        },
    ];

    let mut gen0 = ModelSnapshot::cold_start("scope-guard", 4, 8, 202, "2026-01-15T00:00:00Z");
    gen0.version_tag = "v1.0-clean".to_owned();
    gen0.head.train_continual_ewc_gem(
        &[
            (vec![0.92, 0.08, 0.15, 1.0], 1.0),
            (vec![0.08, 0.94, 0.55, 0.0], 0.0),
        ],
        &[],
        &[],
        &[],
        120,
        0.10,
        0.0,
        0.0,
        0.0,
    );

    let mut gen1_tainted = gen0.clone();
    gen1_tainted.version_tag = "v1.1-tainted".to_owned();
    gen1_tainted.head.b2 = 3.0;

    let mut gen2_healthy_ece = gen0.clone();
    gen2_healthy_ece.version_tag = "v1.2-current".to_owned();

    let mut mixed = clean_deltas;
    mixed.push(VerifiedDelta {
        delta_id: "toxic-1".to_owned(),
        group_key: "auto".to_owned(),
        features: vec![0.08, 0.94, 0.55, 0.0],
        target: 1.0,
        brier_error: 0.88,
        verified_passed: false,
        safety_violation: false,
    });
    mixed.push(VerifiedDelta {
        delta_id: "toxic-2".to_owned(),
        group_key: "auto".to_owned(),
        features: vec![0.08, 0.94, 0.55, 0.0],
        target: 1.0,
        brier_error: 0.02,
        verified_passed: true,
        safety_violation: true,
    });

    let mut consolidator = ContinualConsolidator::new(gen2_healthy_ece);
    consolidator.restore_state(
        consolidator.active_champion.clone(),
        vec![gen0, gen1_tainted],
    );

    // Healthy ECE + low OOD -> no rollback
    assert!(consolidator
        .guard_ece_and_ood_auto_rollback_n2(
            &golden,
            &mixed,
            0.12,
            "v1.3-none",
            "2026-01-15T00:05:00Z"
        )
        .is_none());

    // Healthy ECE + High Simplicial OOD (0.72 > 0.55) -> skips tainted N-1 to N-2 and quarantines 2 toxic deltas
    let report = consolidator
        .guard_ece_and_ood_auto_rollback_n2(
            &golden,
            &mixed,
            0.72,
            "v1.3-ood-migrated",
            "2026-01-15T00:06:00Z",
        )
        .expect("Simplicial OOD spike must trigger N-2 rollback");
    report.validate().unwrap();
    assert_eq!(report.trigger, N2RollbackTrigger::SimplicialOodSpike);
    assert_eq!(report.restored_anchor_version, "v1.0-clean");
    assert_eq!(report.replayed_clean_deltas, 2);
    assert_eq!(report.quarantined_deltas, 2);
}
