# ADR 0009: Continual consolidation, Hypergraph Simplicial OOD, and N-2 rollback contracts

- Status: Accepted
- Contract version: 1.0
- Scope: Safe offline parameter evolution (`Adaptation != Forgetting / Drift`), pure-Rust topological OOD diagnostics, and generation-pinned `N-2` recovery

## Context

`ovca-admission` (`v0.2`) governs pre-intake authority (`Context != Authority`) and `ovca-workflow` (`v0.1`) governs post-intake evidence and independent judgment (`Execution != Judgment`). When an integrating agent harness maintains compact internal scoring or routing heads that learn from verified execution outcomes across sequential regime shifts, three continual-adaptation failure modes emerge:

1. **Catastrophic forgetting & No-Downgrade deadlock:** Naive gradient updates on a new regime overwrite weights required by earlier regimes, either degrading rare-task calibration silently or causing a strict Champion-vs-Challenger No-Downgrade Gate to reject all updates.
2. **Combinatorial out-of-distribution (OOD) blindspots:** Pointwise lexical or embedding similarity can score familiar individual tokens as low-novelty even when their joint combination bridges disconnected causal components, hits disputed/regime-conflicting cycles, or injects foreign-scope nodes.
3. **Subtle multi-generation drift & `N-1` rollback poisoning:** Calibration degradation (`ECE` spike) or structural OOD often starts accumulating in generation `N-1` before crossing an alarm threshold at generation `N`. Rolling back only one step (`N-1`) can land on an already-tainted state, while naively rolling back to `N-2` without selective replay discards legitimate recent verified observations.

## Decision

Add a fourth pure-Rust workspace crate, `ovca-continual`, alongside closed Draft 2020-12 JSON Schemas (`continual_gate_report.v1.schema.json`, `simplicial_ood_report.v1.schema.json`, `n2_rollback_report.v1.schema.json`) and synthetic samples, without altering any existing `ovca-types`, `ovca-workflow`, or `ovca-admission` v1.0 wire shapes:

1. **Analytical Diagonal Fisher EWC + Closed-Form GEM Projection (`ewc_gem`):**
   - Computes exact Bernoulli Diagonal Fisher information (`F_i = E[p(1-p) * (d(logit/T)/d theta_i)^2]`) and accumulates Online EWC curvature (`F*_new = gamma * F*_old + F_curr`) in `O(P)` memory.
   - Applies closed-form GEM half-space gradient projection (`<g, g_ref> >= 0`) against stratified past anchors and enforces the exact Fisher ellipsoid trust-region clamp (`Delta_theta^T F_K Delta_theta <= eps^2_EWC`).
   - Computes both Brier score and 10-bin Binary Expected Calibration Error (`ECE`).
2. **Pure-Rust Hypergraph Simplicial OOD (`simplicial_ood`):**
   - Models scope-isolated multi-way relations as a bipartite `Node <-> HyperEdge` incidence complex (`RelationGraph`) and computes exact Betti-0 connected-component bridge jumps (`delta_beta_0`), pairwise 2-hop support deficit, bipartite Levi cycle rank (`beta_1_local = |I| - (|V| + |E|) + beta_0_local`), disputed/regime-conflict incidence ratio, and foreign-scope seed counts.
3. **No-Downgrade Gate + `N-2` Generation-Pinned Rollback + Clean Delta Migrator (`consolidation`):**
   - Enforces `safety_violations == 0`, Brier non-regression, and bounded ECE before promoting a challenger snapshot, computing deterministic `sha256:<64 hex>` digests over `serde_json` (`float_roundtrip` enabled in workspace `Cargo.toml` so IEEE-754 `f64` digests round-trip bit-exactly across JSON and JSONB stores).
   - Provides dual-tripwire `guard_ece_and_ood_auto_rollback_n2`, skipping potentially tainted `N-1` back to `N-2`, quarantining failed/unsafe/high-Brier deltas, and replaying verified clean deltas onto `N-2`.

## Determinism and bounds

`ovca-continual` performs no filesystem, network, clock, credential, persistence, or external model I/O. Callers supply feature vectors, timestamps (`recorded_at`), relation graphs, and verified observations. Enabling `serde_json/float_roundtrip` adds zero new external crates to `rust/Cargo.lock`.

## Consequences

Integrating systems gain a domain-neutral, verifiable reference implementation for all three OVCA boundaries (`Context != Authority`, `Execution != Judgment`, and `Adaptation != Forgetting / Drift`). Callers remain responsible for verifying the authenticity of training observations, persistence durability, and runtime enforcement of action shields when `simplicial_ood_score` exceeds threshold.
