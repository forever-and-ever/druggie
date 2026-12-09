druggie: Bayesian calculator of what remains in the body after an intake; caffeine and the three dimethylxanthines it becomes; not dosing or medical advice

## gate
- `cargo fmt --all && ./check.py check` after edits; green = done
- `cargo run --release -p druggie-forge -- probe` after touching model, likelihood or ledger: gradient miss stays below 1e-3
- `cargo run --release -p druggie-forge -- quench` after editing ledger structure, Factors or studies; gate fails until quenched
- `scripts/playtest OUT_DIR` for hermetic screenshot of running app
- `cargo install --locked --force --path crates/druggie` once a change lands on main; PATH `druggie` runs main

## invariants
- Every ledger number: Source read ad fontes, printed fragment, place; none from memory or from an index of studies
- Shipped app deterministic and offline: inference only in `druggie-forge`, never at run time
- One model implementation, generic over `Real`: serves `f64`, `Dual`, `Nest`, `Lanes`
- Factor enters `crates/druggie-engine/ledger/factors.toml` only with a Ruling per channel examined; unexamined ≠ no effect
- New model simplification: add its entry and stake to `crates/druggie-engine/ledger/assumptions.toml`
- Commit ledger and posterior together; seal binds them
- Kinetics, model or likelihood change that alters what a posterior means: raise `SYNTHESIS` in `crates/druggie-engine/src/ledger.rs`
- `references/` is gitignored evidence corpus under $ad-fontes; never commit papers
- New UI primitive: flag to owner before building

## routes
- Changing model, likelihood or sampler → `docs/model.md`
- Adding study, Factor or Vehicle → `docs/ledger.md`
- Naming or reading a domain noun → `docs/glossary.md`
