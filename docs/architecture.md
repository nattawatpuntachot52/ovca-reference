# Architecture

OVCA is a four-crate Rust workspace with a file-based contract surface and
synthetic examples. The design separates pre-intake admission, data
compatibility, workflow reduction, and continual adaptation guards.

## Components

| Component | Responsibility |
|---|---|
| ovca-types | Defines version 1.0 role, authority, evidence, decision, invocation, result, verification, review, audit, repair, budget, response, and event types |
| ovca-workflow | Applies caller-supplied WorkflowEvent values to a deterministic state machine |
| ovca-admission | Evaluates pre-intake AdmissionPolicy rules, canonical SHA-256 policy versions, Authority-bound AuthorizationMandate records, follow-up handback, and observe-mode calibration |
| ovca-continual | Evaluates Analytical Diagonal Fisher EWC + GEM continual consolidation, Hypergraph Simplicial OOD invariants, No-Downgrade gating, and `N-2` generation-pinned rollback + clean delta migration |
| contracts | Publishes closed Draft 2020-12 structural schemas and matching samples |
| examples | Supplies complete event streams for three synthetic scenarios |

All public contract structs reject unknown fields during Rust deserialization.
Their Validate implementations enforce semantic rules that are not represented
fully by the schemas. Schema parsing, Rust deserialization, and semantic
validation are separate checks.

## Contract layer

ovca-types exposes:

- Role and authority records for Owner, Coordinator, Engineer, Reviewer, and
  Auditor responsibilities.
- Evidence, decisions, role invocation and result, and verification outcome
  records.
- ReviewPacket, AuditPacket, and RepairDirective records for independent
  judgment and bounded repair.
- ExecutionBudget, FinalResponse, WorkflowEventKind, and WorkflowEvent for the
  event stream.

Every top-level contract carries contract_version 1.0. The public JSON wire
format uses snake-case enum values and a tagged WorkflowEventKind shape with
type and data fields.

Authority.constraints, RoleInvocation.input_refs, ReviewPacket.findings, and
AuditPacket.findings are required wire fields even when their semantic rules
permit an empty array. Within the public reducer, every dispatch must carry one
exact current input reference.

## Reducer layer

ovca-workflow exposes WorkflowReducer, PublicWorkflowSnapshot, WorkflowError,
WorkflowPhase, and recover_public.

WorkflowReducer::apply is transactional at the value level: it applies an event
to a clone, then replaces the current value only on success. The reducer tracks
the event cursor, current attempt, known evidence identifiers, relevant record
identifiers, repair consumption, pending outcome, and final response.

Those caller-controlled records remain internal to the reducer.
PublicWorkflowSnapshot projects only phase, event_count, repair_attempts,
outcome, evidence_count, and final_response_present. It does not expose the
workflow identifier, evidence identifiers, caller text, or FinalResponse.
evidence_count counts globally unique Evidence records introduced by Engineer
results and verification outcomes; later references do not increase it.

recover_public constructs a fresh reducer and applies the supplied events in
order. Its result depends only on the supplied values and crate code. The
library performs no persistence, role execution, verification execution, or
external calls.

## Admission layer

ovca-admission operates prior to IntakeAccepted without changing any ovca-types
or ovca-workflow v1.0 wire contracts:

- AdmissionPolicy defines disjoint human, bot, and non-bot automated reviewer
  lists, per-surface admission rules, and canonical `sha256:<64 hex>` policy
  digests.
- AuthorizationMandate binds pre-intake execution to an Authority identifier
  and a segment-safe repository-relative `writable_scope` subset.
- revalidate_mandate and evaluate_followup enforce `Context != Authority`:
  context-only subscriptions, bots, and CI events grant no authority, and
  out-of-scope human follow-ups emit a structured HandbackRecord rather than
  mutating the mandate.
- evaluate_proactive_admission supports `off | observe | auto`, recording
  `would_accept` without issuing a mandate in `observe` mode and keeping
  `unavailable` distinct from `ignore`.

## Continual adaptation & topological OOD layer

ovca-continual operates alongside ovca-admission and ovca-workflow without
altering any v1.0 workflow or admission wire contracts:

- CompactCalibratorHead provides exact analytical Bernoulli Diagonal Fisher EWC,
  closed-form GEM half-space gradient projection, exact Fisher ellipsoid
  trust-region clamping, Brier score, and 10-bin Binary ECE.
- RelationGraph computes scope-isolated Hypergraph Simplicial OOD invariants
  (`delta_beta_0` component bridges, 2-hop pairwise support deficit, bipartite
  Levi cycle rank `beta_1_local`, disputed/regime conflict ratio, and foreign
  seed detection).
- ContinualConsolidator enforces a Champion-vs-Challenger No-Downgrade Gate
  (`safety_violations == 0`) with bit-exact `serde_json/float_roundtrip`
  `sha256:<64 hex>` digests and dual-tripwire `N-2` generation-pinned rollback
  plus clean user delta migration.

## Dependency direction

~~~text
          contracts and examples
                    |
                    v
               ovca-types
              /          \
             v            v
      ovca-admission   ovca-workflow
             |
             v
       ovca-continual
~~~

ovca-types has no dependency on ovca-admission, ovca-workflow, or
ovca-continual. Downstream crates consume the version 1.0 contracts without
altering their wire format.

The exact event transitions are documented in [System workflows](system-workflows.md).
Trust assumptions are documented in [Security boundary](security-boundary.md),
and deliberately unsupported behavior is listed in [Limitations](limitations.md).
