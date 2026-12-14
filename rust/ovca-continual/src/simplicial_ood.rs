//! Domain-neutral Pure-Rust Hypergraph Simplicial / Topological OOD Evaluator.
//!
//! Captures combinatorial and structural anomalies across a scope-isolated bipartite
//! `Node <-> HyperEdge` incidence complex (the Levi graph of a multi-way relation hypergraph):
//! - `delta_beta_0`: Betti-0 connected-component bridge jump when seed nodes span disconnected islands.
//! - `unsupported_pair_ratio`: fraction of seed pairs lacking an active regime-valid 2-hop bridge.
//! - `beta_1_local`: exact bipartite Levi cycle rank (`|I| - (|V| + |E|) + beta_0_local`).
//! - `disputed_or_regime_conflict_ratio`: incident hyperedges marked `disputed` or conflicting with `current_regime`.
//! - `unknown_or_foreign_seeds`: seed IDs missing from the graph or belonging to another `scope_id`.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use ovca_types::{Validate, ValidationError, CONTRACT_VERSION};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HyperEdgeTruthState {
    Draft,
    Active,
    Disputed,
    Superseded,
    Stale,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationNode {
    pub id: String,
    pub scope_id: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationHyperEdge {
    pub id: String,
    pub scope_id: String,
    pub members: Vec<String>,
    pub valid_under: BTreeMap<String, String>,
    pub truth_state: HyperEdgeTruthState,
}

impl RelationHyperEdge {
    pub fn matches_regime(&self, current_regime: &BTreeMap<String, String>) -> bool {
        self.valid_under.iter().all(|(k, expected)| {
            current_regime
                .get(k)
                .is_some_and(|actual| actual == expected)
        })
    }
}

/// Public v1.0 contract for Hypergraph Simplicial / Topological OOD diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimplicialOodReport {
    pub contract_version: String,
    pub scope_id: String,
    pub seed_count: usize,
    pub valid_seed_count: usize,
    pub unknown_or_foreign_seeds: usize,
    pub bridged_components: usize,
    pub delta_beta_0: usize,
    pub beta_1_local: usize,
    pub unsupported_pair_ratio: f64,
    pub disputed_or_regime_conflict_ratio: f64,
    pub simplicial_ood_score: f64,
    pub recorded_at: String,
}

fn validation_err(field: &str, message: impl Into<String>) -> ValidationError {
    ValidationError {
        field: field.to_owned(),
        message: message.into(),
    }
}

impl Validate for SimplicialOodReport {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.contract_version != CONTRACT_VERSION {
            return Err(validation_err(
                "contract_version",
                format!("expected {CONTRACT_VERSION}"),
            ));
        }
        if self.scope_id.trim().is_empty() {
            return Err(validation_err("scope_id", "must not be empty"));
        }
        if self.recorded_at.trim().is_empty()
            || !self.recorded_at.contains('T')
            || !self.recorded_at.ends_with('Z')
        {
            return Err(validation_err(
                "recorded_at",
                "must be a caller-supplied UTC timestamp ending in Z",
            ));
        }
        if self.valid_seed_count + self.unknown_or_foreign_seeds != self.seed_count {
            return Err(validation_err(
                "seed_count",
                "must equal valid_seed_count + unknown_or_foreign_seeds",
            ));
        }
        for (field, val) in [
            ("unsupported_pair_ratio", self.unsupported_pair_ratio),
            (
                "disputed_or_regime_conflict_ratio",
                self.disputed_or_regime_conflict_ratio,
            ),
            ("simplicial_ood_score", self.simplicial_ood_score),
        ] {
            if !val.is_finite() || !(0.0..=1.0).contains(&val) {
                return Err(validation_err(
                    field,
                    "must be finite and within [0.0, 1.0]",
                ));
            }
        }
        Ok(())
    }
}

/// Pure in-memory scope-isolated relation hypergraph for deterministic topological OOD checks.
#[derive(Debug, Default, Clone)]
pub struct RelationGraph {
    pub nodes: BTreeMap<String, RelationNode>,
    pub edges: BTreeMap<String, RelationHyperEdge>,
}

impl RelationGraph {
    pub fn add_node(&mut self, node: RelationNode) {
        self.nodes.insert(node.id.clone(), node);
    }

    pub fn add_hyperedge(&mut self, edge: RelationHyperEdge) {
        self.edges.insert(edge.id.clone(), edge);
    }

    /// Evaluates Hypergraph Simplicial OOD invariants over `scope_id` for `seed_ids` under `current_regime`.
    pub fn analyze_simplicial_ood(
        &self,
        scope_id: &str,
        seed_ids: &[&str],
        current_regime: &BTreeMap<String, String>,
        recorded_at: impl Into<String>,
    ) -> SimplicialOodReport {
        let recorded_at = recorded_at.into();
        if seed_ids.is_empty() {
            return SimplicialOodReport {
                contract_version: CONTRACT_VERSION.to_owned(),
                scope_id: scope_id.to_owned(),
                seed_count: 0,
                valid_seed_count: 0,
                unknown_or_foreign_seeds: 0,
                bridged_components: 0,
                delta_beta_0: 0,
                beta_1_local: 0,
                unsupported_pair_ratio: 0.0,
                disputed_or_regime_conflict_ratio: 0.0,
                simplicial_ood_score: 0.0,
                recorded_at,
            };
        }

        let mut unique_seeds: Vec<&str> = Vec::new();
        let mut seen = BTreeSet::new();
        for &sid in seed_ids {
            if seen.insert(sid) {
                unique_seeds.push(sid);
            }
        }

        let mut valid_seeds: Vec<&str> = Vec::new();
        let mut unknown_or_foreign_seeds = 0usize;
        for &sid in &unique_seeds {
            match self.nodes.get(sid) {
                Some(n) if n.scope_id == scope_id => valid_seeds.push(sid),
                _ => unknown_or_foreign_seeds += 1,
            }
        }

        let active_edges: Vec<&RelationHyperEdge> = self
            .edges
            .values()
            .filter(|e| {
                e.scope_id == scope_id
                    && e.truth_state == HyperEdgeTruthState::Active
                    && e.matches_regime(current_regime)
            })
            .collect();

        let mut node_to_active_edges: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut active_edge_members: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for edge in &active_edges {
            let mut members = Vec::new();
            for mid in &edge.members {
                if self
                    .nodes
                    .get(mid.as_str())
                    .is_some_and(|n| n.scope_id == scope_id)
                {
                    node_to_active_edges
                        .entry(mid.as_str())
                        .or_default()
                        .push(edge.id.as_str());
                    members.push(mid.as_str());
                }
            }
            active_edge_members.insert(edge.id.as_str(), members);
        }

        // 1. Exact Betti-0 connected component labeling over active regime-valid incidence graph
        let mut comp_id: BTreeMap<&str, usize> = BTreeMap::new();
        let mut next_comp = 0usize;
        for (nid, node) in &self.nodes {
            if node.scope_id != scope_id || comp_id.contains_key(nid.as_str()) {
                continue;
            }
            let cid = next_comp;
            next_comp += 1;
            let mut queue = VecDeque::new();
            comp_id.insert(nid.as_str(), cid);
            queue.push_back(nid.as_str());
            while let Some(cur) = queue.pop_front() {
                if let Some(eids) = node_to_active_edges.get(cur) {
                    for &eid in eids {
                        if let Some(members) = active_edge_members.get(eid) {
                            for &nbr in members {
                                if let Entry::Vacant(entry) = comp_id.entry(nbr) {
                                    entry.insert(cid);
                                    queue.push_back(nbr);
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut touched_comps = BTreeSet::new();
        for &sid in &valid_seeds {
            if let Some(&cid) = comp_id.get(sid) {
                touched_comps.insert(cid);
            }
        }
        let bridged_components = touched_comps.len();
        let delta_beta_0 = bridged_components.saturating_sub(1);

        // 2. Pairwise 2-hyperedge-hop simplicial support deficit
        let mut total_pairs = 0usize;
        let mut unsupported_pairs = 0usize;
        if valid_seeds.len() >= 2 {
            let mut two_hop_reach: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
            for &sid in &valid_seeds {
                let mut reached = BTreeSet::new();
                reached.insert(sid);
                let mut frontier = vec![sid];
                for _ in 0..2 {
                    let mut next_frontier = Vec::new();
                    for cur in frontier {
                        if let Some(eids) = node_to_active_edges.get(cur) {
                            for &eid in eids {
                                if let Some(members) = active_edge_members.get(eid) {
                                    for &nbr in members {
                                        if reached.insert(nbr) {
                                            next_frontier.push(nbr);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    frontier = next_frontier;
                }
                two_hop_reach.insert(sid, reached);
            }

            for i in 0..valid_seeds.len() {
                for j in (i + 1)..valid_seeds.len() {
                    total_pairs += 1;
                    let u = valid_seeds[i];
                    let v = valid_seeds[j];
                    let supported = two_hop_reach.get(u).is_some_and(|set| set.contains(v));
                    if !supported {
                        unsupported_pairs += 1;
                    }
                }
            }
        }
        let unsupported_pair_ratio = if total_pairs > 0 {
            unsupported_pairs as f64 / total_pairs as f64
        } else {
            0.0
        };

        // 3. Disputed/regime conflict ratio + exact bipartite Levi cycle rank (beta_1_local)
        let mut local_edges: BTreeSet<&str> = BTreeSet::new();
        let mut local_nodes: BTreeSet<&str> = valid_seeds.iter().copied().collect();
        let mut local_incidences = 0usize;
        let mut conflicted_or_disputed_edges = 0usize;

        for &sid in &valid_seeds {
            for edge in self.edges.values() {
                if edge.scope_id != scope_id
                    || edge.truth_state == HyperEdgeTruthState::Superseded
                    || edge.truth_state == HyperEdgeTruthState::Stale
                {
                    continue;
                }
                if edge.members.iter().any(|m| m == sid) && local_edges.insert(edge.id.as_str()) {
                    if edge.truth_state == HyperEdgeTruthState::Disputed
                        || !edge.matches_regime(current_regime)
                    {
                        conflicted_or_disputed_edges += 1;
                    }
                    for mid in &edge.members {
                        if self
                            .nodes
                            .get(mid.as_str())
                            .is_some_and(|n| n.scope_id == scope_id)
                        {
                            local_nodes.insert(mid.as_str());
                            local_incidences += 1;
                        }
                    }
                }
            }
        }

        let disputed_or_regime_conflict_ratio = if !local_edges.is_empty() {
            conflicted_or_disputed_edges as f64 / local_edges.len() as f64
        } else {
            0.0
        };

        let mut local_visited: BTreeSet<&str> = BTreeSet::new();
        let mut beta_0_local = 0usize;
        for &ln in &local_nodes {
            if local_visited.contains(ln) {
                continue;
            }
            beta_0_local += 1;
            let mut q = VecDeque::new();
            local_visited.insert(ln);
            q.push_back(ln);
            while let Some(cur) = q.pop_front() {
                for &eid in &local_edges {
                    if let Some(edge) = self.edges.get(eid) {
                        if edge.members.iter().any(|m| m == cur) {
                            for mid in &edge.members {
                                if local_nodes.contains(mid.as_str())
                                    && local_visited.insert(mid.as_str())
                                {
                                    q.push_back(mid.as_str());
                                }
                            }
                        }
                    }
                }
            }
        }

        let v_plus_e = local_nodes.len() + local_edges.len();
        let beta_1_local = (local_incidences + beta_0_local).saturating_sub(v_plus_e);

        let bridge_term = if valid_seeds.len() >= 2 && delta_beta_0 > 0 {
            (delta_beta_0 as f64 / (valid_seeds.len() - 1) as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let foreign_term =
            (unknown_or_foreign_seeds as f64 / unique_seeds.len() as f64).clamp(0.0, 1.0);
        let cycle_conflict_boost = if disputed_or_regime_conflict_ratio > 0.0 && beta_1_local > 0 {
            ((beta_1_local as f64) / 4.0).min(1.0) * 0.15
        } else {
            0.0
        };

        let simplicial_ood_score = (0.40 * bridge_term
            + 0.25 * unsupported_pair_ratio
            + 0.35 * disputed_or_regime_conflict_ratio
            + cycle_conflict_boost
            + 0.65 * foreign_term)
            .clamp(0.0, 1.0);

        SimplicialOodReport {
            contract_version: CONTRACT_VERSION.to_owned(),
            scope_id: scope_id.to_owned(),
            seed_count: unique_seeds.len(),
            valid_seed_count: valid_seeds.len(),
            unknown_or_foreign_seeds,
            bridged_components,
            delta_beta_0,
            beta_1_local,
            unsupported_pair_ratio,
            disputed_or_regime_conflict_ratio,
            simplicial_ood_score,
            recorded_at,
        }
    }
}
