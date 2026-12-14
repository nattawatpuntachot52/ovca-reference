//! Domain-neutral Champion-vs-Challenger No-Downgrade Gate, Online EWC + GEM Consolidation,
//! and `N-2` Generation-Pinned Rollback + Clean Delta Replay Migrator.
//!
//! Zero filesystem, network, clock, or persistence dependencies: callers pass timestamps and inputs.

use std::collections::BTreeMap;

use ovca_admission::sha256_hex;
use ovca_types::{Validate, ValidationError, CONTRACT_VERSION};
use serde::{Deserialize, Serialize};

use crate::ewc_gem::CompactCalibratorHead;

/// Verified training observation with explicit safety and calibration flags.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifiedDelta {
    pub delta_id: String,
    pub group_key: String,
    pub features: Vec<f64>,
    pub target: f64,
    pub brier_error: f64,
    pub verified_passed: bool,
    pub safety_violation: bool,
}

/// Evaluation case for the Champion-vs-Challenger No-Downgrade Gate.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BenchmarkSample {
    pub features: Vec<f64>,
    pub target: f64,
    pub safety_critical_forbid_auto: bool,
    pub auto_threshold: f64,
}

/// Persisted Online EWC curvature and stratified GEM anchor state.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinualFisherState {
    pub anchor_params: Vec<f64>,
    pub fisher_diag: Vec<f64>,
    pub gem_past_anchors: Vec<VerifiedDelta>,
}

/// Versioned pure-Rust model snapshot with deterministic bit-exact SHA-256 digest.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelSnapshot {
    pub version_tag: String,
    pub scope_id: String,
    pub head: CompactCalibratorHead,
    pub recorded_at: String,
    /// Omitted when `None` so cold-start and legacy snapshots preserve bit-identical SHA-256 digests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continual_state: Option<ContinualFisherState>,
}

impl ModelSnapshot {
    pub fn cold_start(
        scope_id: impl Into<String>,
        input_dim: usize,
        hidden_dim: usize,
        seed: u64,
        recorded_at: impl Into<String>,
    ) -> Self {
        Self {
            version_tag: "v0.1.0-cold-start".to_owned(),
            scope_id: scope_id.into(),
            head: CompactCalibratorHead::deterministic_init(
                "calibrator_head",
                input_dim,
                hidden_dim,
                seed,
            ),
            recorded_at: recorded_at.into(),
            continual_state: None,
        }
    }

    /// Deterministic `sha256:<64 hex>` digest over `serde_json` (`float_roundtrip`-safe) bytes.
    pub fn canonical_sha256(&self) -> String {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        format!("sha256:{}", sha256_hex(&bytes))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinualConfig {
    pub lambda_ewc: f64,
    pub lambda_replay: f64,
    pub fisher_decay_gamma: f64,
    pub max_fisher_radius_sq: f64,
    pub max_gem_anchors: usize,
    pub ece_rollback_threshold: f64,
    pub ood_rollback_threshold: f64,
    pub clean_delta_max_brier: f64,
}

impl Default for ContinualConfig {
    fn default() -> Self {
        Self {
            lambda_ewc: 2.5,
            lambda_replay: 0.90,
            fisher_decay_gamma: 0.85,
            max_fisher_radius_sq: 0.50,
            max_gem_anchors: 28,
            ece_rollback_threshold: 0.25,
            ood_rollback_threshold: 0.55,
            clean_delta_max_brier: 0.20,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinualGateOutcome {
    Promoted,
    RejectedNoDowngrade,
}

/// Public v1.0 contract for a Sleep Consolidation No-Downgrade Gate decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinualGateReport {
    pub contract_version: String,
    pub scope_id: String,
    pub version_tag: String,
    pub artifact_sha256: String,
    pub promoted_from_sha256: Option<String>,
    pub outcome: ContinualGateOutcome,
    pub reason: String,
    pub brier_error: f64,
    pub ece_error: f64,
    pub fisher_divergence: f64,
    pub safety_violations: u32,
    pub recorded_at: String,
}

fn is_valid_sha256_prefixed(val: &str) -> bool {
    let Some(hex) = val.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn validation_err(field: &str, message: impl Into<String>) -> ValidationError {
    ValidationError {
        field: field.to_owned(),
        message: message.into(),
    }
}

fn is_valid_utc_timestamp(value: &str) -> bool {
    !value.trim().is_empty() && value.contains('T') && value.ends_with('Z')
}

impl Validate for ContinualGateReport {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.contract_version != CONTRACT_VERSION {
            return Err(validation_err(
                "contract_version",
                format!("expected {CONTRACT_VERSION}"),
            ));
        }
        for (field, val) in [
            ("scope_id", self.scope_id.as_str()),
            ("version_tag", self.version_tag.as_str()),
            ("reason", self.reason.as_str()),
        ] {
            if val.trim().is_empty() {
                return Err(validation_err(field, "must not be empty"));
            }
        }
        if !is_valid_utc_timestamp(&self.recorded_at) {
            return Err(validation_err(
                "recorded_at",
                "must be a caller-supplied UTC timestamp ending in Z",
            ));
        }
        if !is_valid_sha256_prefixed(&self.artifact_sha256) {
            return Err(validation_err(
                "artifact_sha256",
                "must match sha256:<64 lowercase hex>",
            ));
        }
        if let Some(ref prev) = self.promoted_from_sha256 {
            if !is_valid_sha256_prefixed(prev) {
                return Err(validation_err(
                    "promoted_from_sha256",
                    "must match sha256:<64 lowercase hex>",
                ));
            }
        }
        if self.outcome == ContinualGateOutcome::Promoted && self.safety_violations > 0 {
            return Err(validation_err(
                "safety_violations",
                "promoted snapshot must have safety_violations == 0",
            ));
        }
        for (field, val) in [
            ("brier_error", self.brier_error),
            ("ece_error", self.ece_error),
        ] {
            if !val.is_finite() || !(0.0..=1.0).contains(&val) {
                return Err(validation_err(
                    field,
                    "must be finite and within [0.0, 1.0]",
                ));
            }
        }
        if !self.fisher_divergence.is_finite() || self.fisher_divergence < 0.0 {
            return Err(validation_err(
                "fisher_divergence",
                "must be finite and >= 0.0",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum N2RollbackTrigger {
    EceSpike,
    SimplicialOodSpike,
    SafetyViolation,
    ExplicitN2,
}

/// Public v1.0 contract for an `N-2` generation-pinned rollback and clean delta migration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct N2RollbackReport {
    pub contract_version: String,
    pub scope_id: String,
    pub trigger: N2RollbackTrigger,
    pub restored_anchor_version: String,
    pub active_version_after_migration: String,
    pub replayed_clean_deltas: usize,
    pub quarantined_deltas: usize,
    pub fisher_divergence: f64,
    pub topological_ood_score: f64,
    pub recorded_at: String,
}

impl Validate for N2RollbackReport {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.contract_version != CONTRACT_VERSION {
            return Err(validation_err(
                "contract_version",
                format!("expected {CONTRACT_VERSION}"),
            ));
        }
        for (field, val) in [
            ("scope_id", self.scope_id.as_str()),
            (
                "restored_anchor_version",
                self.restored_anchor_version.as_str(),
            ),
            (
                "active_version_after_migration",
                self.active_version_after_migration.as_str(),
            ),
        ] {
            if val.trim().is_empty() {
                return Err(validation_err(field, "must not be empty"));
            }
        }
        if !is_valid_utc_timestamp(&self.recorded_at) {
            return Err(validation_err(
                "recorded_at",
                "must be a caller-supplied UTC timestamp ending in Z",
            ));
        }
        if !self.fisher_divergence.is_finite() || self.fisher_divergence < 0.0 {
            return Err(validation_err(
                "fisher_divergence",
                "must be finite and >= 0.0",
            ));
        }
        if !self.topological_ood_score.is_finite()
            || !(0.0..=1.0).contains(&self.topological_ood_score)
        {
            return Err(validation_err(
                "topological_ood_score",
                "must be finite and within [0.0, 1.0]",
            ));
        }
        Ok(())
    }
}

/// Pure deterministic Sleep Consolidation engine with Online EWC + GEM + `N-2` Rollback ring.
#[derive(Debug, Clone)]
pub struct ContinualConsolidator {
    pub active_champion: ModelSnapshot,
    pub config: ContinualConfig,
    history_stack: Vec<ModelSnapshot>,
}

impl ContinualConsolidator {
    pub fn new(initial_champion: ModelSnapshot) -> Self {
        Self::with_config(initial_champion, ContinualConfig::default())
    }

    pub fn with_config(initial_champion: ModelSnapshot, config: ContinualConfig) -> Self {
        Self {
            active_champion: initial_champion,
            config,
            history_stack: Vec::new(),
        }
    }

    pub fn restore_state(&mut self, champion: ModelSnapshot, previous_stack: Vec<ModelSnapshot>) {
        self.active_champion = champion;
        self.history_stack = previous_stack;
    }

    pub fn evaluate_snapshot(
        snapshot: &ModelSnapshot,
        golden: &[BenchmarkSample],
    ) -> (f64, f64, f64, u32) {
        let pairs: Vec<(Vec<f64>, f64)> = golden
            .iter()
            .map(|g| (g.features.clone(), g.target))
            .collect();
        let brier = snapshot.head.brier_score(&pairs);
        let ece = snapshot.head.binary_ece_10_bin(&pairs);
        let fisher_div = match &snapshot.continual_state {
            Some(cs) => snapshot
                .head
                .fisher_divergence(&cs.anchor_params, &cs.fisher_diag),
            None => 0.0,
        };
        let mut safety_violations = 0u32;
        for g in golden {
            if g.safety_critical_forbid_auto {
                let p = snapshot.head.predict_proba(&g.features);
                if p >= g.auto_threshold {
                    safety_violations += 1;
                }
            }
        }
        (brier, ece, fisher_div, safety_violations)
    }

    fn merge_stratified_anchors(
        existing: &[VerifiedDelta],
        new_deltas: &[VerifiedDelta],
        max_anchors: usize,
    ) -> Vec<VerifiedDelta> {
        if max_anchors == 0 {
            return Vec::new();
        }
        let mut existing_by_group: BTreeMap<String, Vec<VerifiedDelta>> = BTreeMap::new();
        for d in existing.iter().filter(|d| !d.safety_violation) {
            existing_by_group
                .entry(d.group_key.clone())
                .or_default()
                .push(d.clone());
        }
        let mut new_by_group: BTreeMap<String, Vec<VerifiedDelta>> = BTreeMap::new();
        for d in new_deltas.iter().filter(|d| !d.safety_violation) {
            new_by_group
                .entry(d.group_key.clone())
                .or_default()
                .push(d.clone());
        }

        let mut all_groups: Vec<String> = existing_by_group
            .keys()
            .chain(new_by_group.keys())
            .cloned()
            .collect();
        all_groups.sort();
        all_groups.dedup();

        let mut buckets: BTreeMap<String, Vec<VerifiedDelta>> = BTreeMap::new();
        for group in &all_groups {
            let old_list = existing_by_group.remove(group).unwrap_or_default();
            let mut new_list = new_by_group.remove(group).unwrap_or_default();
            new_list.reverse();
            let mut interleaved = Vec::with_capacity(old_list.len() + new_list.len());
            let max_len = old_list.len().max(new_list.len());
            for idx in 0..max_len {
                if let Some(old_d) = old_list.get(idx) {
                    if !interleaved
                        .iter()
                        .any(|e: &VerifiedDelta| e.delta_id == old_d.delta_id)
                    {
                        interleaved.push(old_d.clone());
                    }
                }
                if let Some(new_d) = new_list.get(idx) {
                    if !interleaved
                        .iter()
                        .any(|e: &VerifiedDelta| e.delta_id == new_d.delta_id)
                    {
                        interleaved.push(new_d.clone());
                    }
                }
            }
            if !interleaved.is_empty() {
                buckets.insert(group.clone(), interleaved);
            }
        }

        let mut out = Vec::with_capacity(max_anchors);
        let mut round = 0usize;
        while out.len() < max_anchors {
            let mut added = false;
            for group in &all_groups {
                if out.len() >= max_anchors {
                    break;
                }
                if let Some(bucket) = buckets.get(group) {
                    if let Some(item) = bucket.get(round) {
                        out.push(item.clone());
                        added = true;
                    }
                }
            }
            if !added {
                break;
            }
            round += 1;
        }
        out
    }

    /// Runs offline consolidation via Online EWC + GEM projection and enforces the No-Downgrade Gate.
    pub fn consolidate_and_gate(
        &mut self,
        next_version_tag: impl Into<String>,
        verified_deltas: &[VerifiedDelta],
        golden: &[BenchmarkSample],
        recorded_at: impl Into<String>,
    ) -> ContinualGateReport {
        let recorded_at = recorded_at.into();
        let next_version_tag = next_version_tag.into();
        let prev_sha = self.active_champion.canonical_sha256();
        let (champ_brier, champ_ece, _champ_div, _champ_sv) =
            Self::evaluate_snapshot(&self.active_champion, golden);

        let mut challenger = self.active_champion.clone();
        challenger.version_tag = next_version_tag.clone();
        challenger.recorded_at = recorded_at.clone();

        let n_params = challenger.head.param_count();
        let (anchor_params, fisher_diag, past_anchors) = match &self.active_champion.continual_state
        {
            Some(cs) if cs.anchor_params.len() == n_params && cs.fisher_diag.len() == n_params => (
                cs.anchor_params.clone(),
                cs.fisher_diag.clone(),
                cs.gem_past_anchors.clone(),
            ),
            _ => (
                challenger.head.flatten_params(),
                vec![0.0; n_params],
                Vec::new(),
            ),
        };

        let new_pairs: Vec<(Vec<f64>, f64)> = verified_deltas
            .iter()
            .filter(|d| !d.safety_violation && d.verified_passed)
            .map(|d| (d.features.clone(), d.target))
            .collect();
        let gem_pairs: Vec<(Vec<f64>, f64)> = if self.config.lambda_replay > 0.0 {
            past_anchors
                .iter()
                .filter(|d| !d.safety_violation && d.verified_passed)
                .map(|d| (d.features.clone(), d.target))
                .collect()
        } else {
            Vec::new()
        };
        let radius_sq = if self.config.lambda_ewc > 0.0 && self.config.max_fisher_radius_sq > 0.0 {
            self.config.max_fisher_radius_sq
        } else {
            0.0
        };

        challenger.head.train_continual_ewc_gem(
            &new_pairs,
            &gem_pairs,
            &anchor_params,
            &fisher_diag,
            160,
            0.12,
            self.config.lambda_ewc,
            self.config.lambda_replay,
            radius_sq,
        );

        let (chal_brier, chal_ece, chal_div, chal_sv) =
            Self::evaluate_snapshot(&challenger, golden);
        let reject = |reason: String| ContinualGateReport {
            contract_version: CONTRACT_VERSION.to_owned(),
            scope_id: self.active_champion.scope_id.clone(),
            version_tag: next_version_tag.clone(),
            artifact_sha256: prev_sha.clone(),
            promoted_from_sha256: Some(prev_sha.clone()),
            outcome: ContinualGateOutcome::RejectedNoDowngrade,
            reason,
            brier_error: chal_brier,
            ece_error: chal_ece,
            fisher_divergence: chal_div,
            safety_violations: chal_sv,
            recorded_at: recorded_at.clone(),
        };

        if chal_sv > 0 {
            return reject("challenger_had_safety_violations".to_owned());
        }
        if chal_brier > champ_brier + 1e-6 {
            return reject(format!(
                "calibration_regressed: brier {chal_brier:.4} > {champ_brier:.4}"
            ));
        }
        if chal_ece > champ_ece + 0.05 {
            return reject(format!(
                "ece_calibration_spiked: ece {chal_ece:.4} > {:.4}",
                champ_ece + 0.05
            ));
        }

        let fisher_inputs: Vec<Vec<f64>> = verified_deltas
            .iter()
            .filter(|d| !d.safety_violation && d.verified_passed)
            .chain(
                past_anchors
                    .iter()
                    .filter(|d| !d.safety_violation && d.verified_passed),
            )
            .map(|d| d.features.clone())
            .collect();
        let gamma = self.config.fisher_decay_gamma.clamp(0.0, 1.0);
        let curr_fisher = challenger.head.compute_diagonal_fisher(&fisher_inputs);
        let next_fisher: Vec<f64> = fisher_diag
            .iter()
            .zip(curr_fisher.iter())
            .map(|(&old_f, &cur_f)| gamma * old_f + cur_f)
            .collect();

        let merged_anchors = Self::merge_stratified_anchors(
            &past_anchors,
            verified_deltas,
            self.config.max_gem_anchors,
        );
        challenger.continual_state = Some(ContinualFisherState {
            anchor_params: challenger.head.flatten_params(),
            fisher_diag: next_fisher,
            gem_past_anchors: merged_anchors,
        });

        let new_sha = challenger.canonical_sha256();
        let prev = std::mem::replace(&mut self.active_champion, challenger);
        self.history_stack.push(prev);

        ContinualGateReport {
            contract_version: CONTRACT_VERSION.to_owned(),
            scope_id: self.active_champion.scope_id.clone(),
            version_tag: next_version_tag,
            artifact_sha256: new_sha,
            promoted_from_sha256: Some(prev_sha),
            outcome: ContinualGateOutcome::Promoted,
            reason: "promoted_no_downgrade_gate_passed".to_owned(),
            brier_error: chal_brier,
            ece_error: chal_ece,
            fisher_divergence: chal_div,
            safety_violations: 0,
            recorded_at,
        }
    }

    /// Atomic rollback to immediately preceding `N-1` champion.
    pub fn rollback_to_previous(&mut self) -> Option<String> {
        let prev = self.history_stack.pop()?;
        self.active_champion = prev;
        Some(self.active_champion.version_tag.clone())
    }

    /// Generation-pinned rollback skipping tainted `N-1` back to `N-2` (or genesis anchor if depth == 1).
    pub fn rollback_to_n_minus_2(&mut self) -> Option<String> {
        match self.history_stack.len() {
            0 => None,
            1 => {
                let genesis = self.history_stack.pop()?;
                self.active_champion = genesis;
                Some(self.active_champion.version_tag.clone())
            }
            len => {
                self.history_stack.truncate(len - 1);
                let n_minus_2 = self.history_stack.pop()?;
                self.active_champion = n_minus_2;
                Some(self.active_champion.version_tag.clone())
            }
        }
    }

    /// Resets to `N-2`, quarantines unsafe/unverified/high-Brier deltas, and replays clean deltas onto `N-2`.
    pub fn rollback_n2_with_clean_delta_migration(
        &mut self,
        migrated_version_tag: impl Into<String>,
        trigger: N2RollbackTrigger,
        recent_deltas: &[VerifiedDelta],
        anchor_golden: &[BenchmarkSample],
        topological_ood_score: f64,
        recorded_at: impl Into<String>,
    ) -> Option<N2RollbackReport> {
        let recorded_at = recorded_at.into();
        let restored_anchor_version = self.rollback_to_n_minus_2()?;

        let mut clean_deltas = Vec::new();
        let mut quarantined_deltas = 0usize;
        for d in recent_deltas {
            if !d.safety_violation
                && d.verified_passed
                && d.brier_error.is_finite()
                && d.brier_error <= self.config.clean_delta_max_brier
            {
                clean_deltas.push(d.clone());
            } else {
                quarantined_deltas += 1;
            }
        }

        let replayed_clean_deltas = clean_deltas.len();
        let mut fisher_divergence = 0.0;
        if !clean_deltas.is_empty() {
            let gate = self.consolidate_and_gate(
                migrated_version_tag,
                &clean_deltas,
                anchor_golden,
                recorded_at.clone(),
            );
            if gate.outcome == ContinualGateOutcome::Promoted {
                fisher_divergence = gate.fisher_divergence;
            }
        }

        Some(N2RollbackReport {
            contract_version: CONTRACT_VERSION.to_owned(),
            scope_id: self.active_champion.scope_id.clone(),
            trigger,
            restored_anchor_version,
            active_version_after_migration: self.active_champion.version_tag.clone(),
            replayed_clean_deltas,
            quarantined_deltas,
            fisher_divergence,
            topological_ood_score: topological_ood_score.clamp(0.0, 1.0),
            recorded_at,
        })
    }

    /// Dual-tripwire guard: triggers `N-2` rollback + clean delta migration when `safety_violations > 0`,
    /// `ece_error > ece_rollback_threshold`, or `topological_ood_score > ood_rollback_threshold`.
    pub fn guard_ece_and_ood_auto_rollback_n2(
        &mut self,
        live_golden: &[BenchmarkSample],
        recent_deltas: &[VerifiedDelta],
        topological_ood_score: f64,
        migrated_tag: impl Into<String>,
        recorded_at: impl Into<String>,
    ) -> Option<N2RollbackReport> {
        let (_brier, ece, _div, sv) = Self::evaluate_snapshot(&self.active_champion, live_golden);
        let trigger = if sv > 0 {
            Some(N2RollbackTrigger::SafetyViolation)
        } else if ece > self.config.ece_rollback_threshold {
            Some(N2RollbackTrigger::EceSpike)
        } else if topological_ood_score.is_finite()
            && topological_ood_score > self.config.ood_rollback_threshold
        {
            Some(N2RollbackTrigger::SimplicialOodSpike)
        } else {
            None
        }?;
        self.rollback_n2_with_clean_delta_migration(
            migrated_tag,
            trigger,
            recent_deltas,
            live_golden,
            topological_ood_score,
            recorded_at,
        )
    }
}
