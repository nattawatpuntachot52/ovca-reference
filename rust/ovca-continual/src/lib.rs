//! Domain-neutral continual adaptation, topological OOD detection, and rollback reference crate.
//!
//! Enforces OVCA Boundary 3 (`Adaptation != Forgetting / Drift`) with zero filesystem, network,
//! clock, credential, persistence, or external model dependencies:
//! - `ewc_gem`: Analytical Diagonal Fisher EWC + Closed-Form GEM half-space gradient projection +
//!   exact Fisher ellipsoid trust-region clamp + 10-bin Binary ECE.
//! - `simplicial_ood`: Pure-Rust Hypergraph Simplicial / Topological OOD invariants (`delta_beta_0`,
//!   pairwise 2-hop support deficit, bipartite Levi cycle rank `beta_1_local`, foreign-scope seeds).
//! - `consolidation`: Champion-vs-Challenger No-Downgrade Gate, `N-2` generation-pinned rollback,
//!   and clean user delta replay migrator with deterministic `sha256:<64 hex>` digests.

pub mod consolidation;
pub mod ewc_gem;
pub mod simplicial_ood;

pub use consolidation::{
    BenchmarkSample, ContinualConfig, ContinualConsolidator, ContinualFisherState,
    ContinualGateOutcome, ContinualGateReport, ModelSnapshot, N2RollbackReport, N2RollbackTrigger,
    VerifiedDelta,
};
pub use ewc_gem::{sigmoid, CompactCalibratorHead};
pub use simplicial_ood::{
    HyperEdgeTruthState, RelationGraph, RelationHyperEdge, RelationNode, SimplicialOodReport,
};
