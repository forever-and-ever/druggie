# Keeping the ledger

The ledger under `crates/druggie-engine/ledger/` is the whole of what Druggie knows. It is embedded
at build time and audited at load; a ledger that fails its audit does not
compile into a running program. `docs/model.md` says what the forge does with
it.

## Files

- `structure.toml`: the reference adult, Substances, Routes, the enzyme,
  absorption classes, size laws, spreads; each a prior with its reasoning and
  Sources.
- `response.toml`: published caffeine ΔMAP coefficients, endpoint and source; these describe a response to exposure, not evidence for the kinetic fit.
- `factors.toml`: the census of Factors. A Factor has Levels and one Ruling
  for each channel it was examined on.
- `vehicles.toml`: what a serving of each Vehicle carries, with its spread
  between products and between servings.
- `assumptions.toml`: what the model takes to be true without evidence
  deciding it, and what is at stake where it is false.
- `sources.toml`: Sources that are not studies.
- `studies/<key>.toml`: one file per study: its Source, arms, protocols and
  findings.

## Rules of evidence

- A number enters only from a Source read ad fontes: the paper, or its
  abstract with `basis = "abstract"`. An index such as PK-DB points to
  Sources and is never one.
- Every finding carries its place (`at`) and the printed fragment (`quote`).
  The statistic is entered as printed, in the printed unit; add a unit to the
  schema sooner than convert by hand.
- `artifact` is the SHA-256 of the file read: the PDF for a full text, the
  retrieved record for an abstract. The files live under `references/`, which
  is not committed.
- What a Source does not state is not invented. Enter the ledger's stand-in
  and say so in the study's `note`: the reference weight, an even mix of sexes,
  an assumed sampling span.
- Anything derived, such as a geometric mean computed from printed individual
  values, is declared as derived in the `note`, and the `quote` gives the
  values it was derived from.

## A study file

- An arm is a group of people: its size, sexes, age, weight, and the Factors
  its members held throughout, each with the share of the arm that held it.
- A protocol is what one arm was given and when it was sampled. An exposure
  on a protocol began `lead_h` hours before time zero; the enzyme is run
  through that lead.
- A finding is one printed statistic about one analyte under one protocol.
  Its `role` is `fit` when the forge weighs it, `holdout` when it is predicted
  but withheld, `context` when it is only shown. Keep as context what restates
  other findings (a volume beside its clearance and half-life), what the
  model cannot read (a concentration from saliva), and what the Source itself
  doubts.

## A Factor

A Ruling's verdict is one of:

- `modelled`: a prior on the multiplier for each Level. State in `because`
  where the prior's centre and width come from.
- `null`: examined and found not to matter beyond a stated margin.
- `inconclusive`: examined; the evidence does not decide.
- `unquantified`: the mechanism is known and its size is not.
- `unstudied`: no Source found. The `searched` line says where it was looked
  for.

The channel says where the Factor acts: `abundance` (how much enzyme, settling
over days), `catalysis` (how fast the enzyme works, at once), `private`,
`renal`, `volume`, `absorption`. An `implied` Level is not selectable.
The Casebook infers Levels from sex. Study arms can also imply a Level
from age.

## After an edit

1. `cargo test -p druggie-engine` audits the ledger. One test fails by design:
   the embedded posterior no longer bears the ledger's seal.
2. `cargo run --release -p druggie-forge -- probe` lists every plan and checks
   the gradient against finite differences.
3. `cargo run --release -p druggie-forge -- quench` forges
   `crates/druggie-engine/posterior/posterior.bin` and `crates/druggie-engine/posterior/report.txt`. Read the report: split
   R-hat near 1, no coordinate short of effective samples, few divergences,
   and no term standing far from its prediction without a reason you can name.
4. Commit the ledger and the posterior together.
