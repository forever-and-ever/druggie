# Druggie V0 checkpoint

Working ledger for the V0 build. Delete once V0 ships and its content lives in `docs/` and the issue notebook.

## Mandate (owner, 2026-11-22)

- New in-tree product chamber of the Brass line. Maximum-power-user pharmacokinetic calculator.
- V0 scope: caffeine and its causally downstream modellables; adults; no pregnancy, no paediatrics, but the skeleton must admit both later.
- Laws: closure (model the metabolic network, never one substance), exhaustiveness (every Factor adjudicated in a cited ledger), Bayesian bedrock (variability and uncertainty separate, attributable), provenance (every number traces to a ledger entry).
- LLM research at authoring time only; shipped app deterministic and offline.
- UI hews to the design language. New primitives are flagged to the owner first.
- Graph style: glowing radar/CRT display, bold Tron-like traces, many dashed lines, subtle shader work on desktop only; water drops over the graph become CRT static.
- Standing consultant: `/root/pk_consultant`. Memo 01 stashed in `.consult/`.

## Decisions

- Nouns: Substance, Vehicle, Intake, Subject, Factor, Level, Ruling, Route, Enzyme, Ledger, Source, Finding, Twin, Ensemble, Casebook, Scope, Trace, Reticle. Amount in body (mg) ≠ plasma concentration (mg/L).
- Channels a Factor may act on: abundance (how much enzyme; settles over days), catalysis (how fast it works; at once), private, renal, volume, absorption.
- Model and inference: `docs/model.md`. Rules of evidence: `docs/ledger.md`.
- The enzyme's value at the start of a course is the closed-form relaxation through every dated Factor before it; nothing before the first intake is integrated.
- Study-level offsets are integrated out in clearance (cohort) and in volume (build); at run time both belong to the person.
- Enzyme capacity's spread is held as its one-occasion total (sway) and the share of that variance that is day-to-day drift; one-visit studies fix the first and say nothing of the second, whose prior comes from replicate visits the fit does not use.
- A course too stiff to finish within its step allowance reads as not-a-number, which the sampler takes as a rejected proposal.
- Survey coefficients (Tantcheva-Poór 1999) enter as priors on effects, never as findings; the assumption is declared in the ledger.
- Saliva: half-lives are fitted, clearances and volumes are context.
- PK-DB is an index to sources, never independent evidence.
- Phosphor: decided by the owner. Brass takes only the coupling, after V0: inside a declared rectangle water stops refracting and its disturbance tears lines and adds noise. All style stays in the Scope's own painter. Note `phosphor-water-optics` against Brass Poolrooms.

## State

- Engine, forge, ledger (13 fitted studies, 8 Factors, 9 Vehicles, 21 assumptions), posterior, application: built and gated.
- Consultant memo 02 (`.consult/memo-02.md`) audited the likelihood. Taken: subjects per statistic, medians, bare means, the bluntness of moment conversion, visit-level sharing of drift and haste, shared degrees of freedom for tied dispersions, sceptical priors where a trial is fitted, coffee habit unmodelled, two sampling spans corrected at the source. Declared and deferred: the rest of its list, under Open.
- Verified by eye in a hermetic X session (`scripts/playtest`): Scope and Ledger render; no pointer or keyboard story is automated.
- Corpus: 132 works catalogued under `references/`, 18 cited, 114 candidates not yet weighed.

## Open

- No acceptance crate and no Foundry proofs beyond source; `foundry.toml` claims only what exists.
- Not registered in the outward portfolio; no remote.
- New primitives awaiting the owner: Scope/Trace/Reticle, the phosphor palette, a time-of-day entry (two number inputs today), the budget bar.
- Evidence still to weigh: quinolones, alcohol, pregnancy (out of scope, anticipated), mexiletine, hormone replacement, the 114 catalogued candidates; one withheld study to check the fit.
- The ledger cannot yet weigh partial clearances (Jeppesen 1996) or a survey coefficient with its interval.
- From memo 02: weigh survey coefficients as predicted contrasts; a replicate likelihood for within-person drift (Broughton's placebo visits); drift per day and product per batch at run time; reproduce each source's estimator on its own sampling grid; withhold complete cohorts and test coverage; check the frozen leans against subject-level integration.
