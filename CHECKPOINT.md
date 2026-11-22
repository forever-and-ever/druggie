# Druggie V0 checkpoint

Working ledger for the V0 build. Delete once V0 ships and its content lives in `docs/` and the issue notebook.

## Mandate (owner, 2026-11-22)

- New in-tree product chamber of the Brass line. Maximum-power-user pharmacokinetic calculator.
- V0 scope: caffeine and its causally downstream modellables; adults; no pregnancy, no paediatrics, but the skeleton must admit both later.
- Laws: closure (model the metabolic network, never one substance), exhaustiveness (every Factor adjudicated in a cited ledger), Bayesian bedrock (variability and uncertainty separate, attributable), provenance (every number traces to a ledger entry).
- LLM research at authoring time only; shipped app deterministic and offline.
- UI hews to the design language. New primitives are flagged to the owner first.
- Graph style: glowing radar/CRT display, bold Tron-like traces, many dashed lines, subtle shader work on desktop only; water drops over the graph become CRT static.
- Standing consultant: `/root/pk_consultant` (`gpt-6.2-astra`, max). Memo 01 stashed in `.consult/`.

## Decisions

- Nouns: Substance, Vehicle, Intake, Subject, Factor (Interaction = Factor that is a substance), Route, Enzyme, Ledger, Source, Finding, Ruling, Twin, Ensemble, Casebook (the subject's persisted record), Scope (the graph instrument), Trace, Reticle. Amount in body (mg) ≠ plasma concentration (mg/L).
- Model: identified fluxes. Reference clearance and route shares per substance; one shared CYP1A2 latent with turnover; one effective occupancy term in caffeine; molar amounts; one compartment per xanthine; first-order absorption, no lag.
- One model implementation generic over the scalar: `f64`, forward-mode `Dual` (synthesis gradients), SIMD `Lanes` (runtime ensemble).
- Synthesis offline in Rust (`druggie-forge`): joint model, exact summary-statistic likelihoods, NUTS; artifact = joint posterior draws bound to the ledger hash.
- Runtime: scrambled-Sobol ensemble with stable keys, preview then refine, nested variance attribution θ → person → occasion → intake, observation reweighting.
- Unsupported physiology is unavailable; unstudied Factor stacks are drawn as extrapolations, visibly distinct.
- Ruling verdicts: modelled, null (with materiality margin), inconclusive, unquantified, unstudied.
- PK-DB (Grzegorzewski 2022) is an index to sources, never independent evidence.
- Phosphor: proposed Brass Poolrooms water optics law for the Scope (question sent to owner).

## Plan

1. Engine core: scalar, quantities, network, integrator, analytic validation.
2. Ledger schema and loader; first cited entries; literature census into `references/` and `ledger/`.
3. Synthesis: predictors for study protocols, likelihoods, NUTS, diagnostics, artifact.
4. Runtime ensemble, attribution, worker.
5. GUI: Casebook editing, Scope, dossier browser; then Phosphor in Brass Poolrooms.
6. Acceptance stories, docs, line registration (`../line.toml`, `../AGENTS.md`, `../.gitignore`), Foundry contract.

## State

- Scaffold: workspace, contract crate, gate files. No GUI yet.
