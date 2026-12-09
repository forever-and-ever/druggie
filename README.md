# Druggie

How much of what you took is still in you, with honest error bars.

Druggie is a pharmacokinetic calculator for people who want the whole
picture: every Substance an intake becomes, every Factor known to change how
fast it leaves, and a band rather than a line, with the band's width traced to
its causes. Version 0 covers caffeine and the three dimethylxanthines the body
makes from it: paraxanthine, theobromine and theophylline. It describes
adults. It is not medical advice and it does not tell anyone what to take.

## What it does

- Logs intakes by Vehicle (brewed coffee, espresso, tea, cola, energy drink,
  or a Substance by the milligram) and draws, on the Scope, what remains over
  the hours before and after now.
- Keeps a Routine instead, if you choose: each intake at a time of day, every
  day or every few days. The Scope then draws one Cycle of it, by time of day,
  as it settles after weeks of keeping it.
- Zooms the Scope in time under the wheel or a pinch and moves it by drag;
  BACK TO NOW returns it to the present, and SHOW ALL to a Routine's whole
  Cycle.
- Shows amount in the body (mg) or plasma concentration (mg/L), as a median
  with 50 % and 90 % bands across simulated Twins.
- Takes the subject's sex, age and weight, and dated Factors: smoking, the
  contraceptive pill, fluvoxamine, cimetidine, cirrhosis. A Factor that begins or ends moves the enzyme over days, as it does
  in the body.
- Splits each band's width into what the evidence leaves unknown, what is
  unknown about you, about the product, and about the occasion.
- Lets you read the Ledger: every prior, every study, every assumption and
  what is at stake where it fails, each with its Source.

## How it knows

Nothing is fitted on your machine. `druggie-forge` reads the audited ledger
under `crates/druggie-engine/ledger/`, simulates each study's protocol, weighs the printed
statistics in one joint Bayesian model, and samples the posterior with NUTS.
The draws are sealed to the ledger's hash and embedded in the application,
which runs them forward deterministically. `docs/model.md` has the
mathematics; `docs/ledger.md` the rules of evidence.

## What it does not know

A band is the model's own uncertainty. It has not been tested against measured
curves of people the model was not fitted to, so the stated 50 % and 90 % are
not yet a tested coverage. The Ledger lists every assumption with what is at
stake where it fails; `docs/model.md` lists the known tensions in the
inference.

## Installing

    cargo install druggie --locked

It is proved only on Linux.

## Building

    cargo run --release -p druggie

The gate is `./check.py check`. After any edit to the ledger's structure,
Factors or studies the posterior must be quenched again:

    cargo run --release -p druggie-forge -- quench

## Layout

- `crates/druggie-engine`: scalars, kinetics, ledger, model, posterior,
  ensemble, with the evidence in `ledger/` and what was concluded from it in
  `posterior/`. No I/O beyond what it embeds.
- `crates/druggie-forge`: the offline synthesis.
- `crates/druggie`: the application, on Brass Poolrooms and Eternalist Apps.
- `crates/druggie-contract`: the product's identity.
