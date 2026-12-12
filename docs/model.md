# The model and its inference

What Druggie computes, how the forge learns it, and where each simplification
bites. The ledger's own words for each assumption are in
`crates/druggie-engine/ledger/assumptions.toml`; this document gives the mathematics they rest on.

## Kinetics

One body holds, per Substance *s*, an amount *A_s* in micromoles spread through
one apparent volume *V_s*; the plasma concentration is *C_s = A_s / V_s*. A
Route *r* carries its source *s* to a product or out of the model:

    flux_r = ( shared_r · E · κ / (1 + C_occ / K)  +  private_r ) · C_s

- shared_r: the part of the route the shared enzyme (CYP1A2) carries, L/h.
- E: the enzyme's abundance relative to the reference adult's; a state.
- κ: the catalysis multiplier, the product of every held effect on the
  `catalysis` channel; it acts at once.
- C_occ: the concentration of the occupant (caffeine); K: the half-occupancy.
  One saturable term stands for caffeine crowding its own enzyme.
- private_r: the remainder of the route, linear.

    shared_r  = CL_s · share_r · carriage_r · size_CL · enzyme_i
    private_r = CL_s · share_r · (1 − carriage_r) · size_CL · private_i · g
    V_s       = V_ref,s · size_V · volume_i · g_volume
    size_X    = (weight / reference weight)^(exponent_X)

CL_s is the reference adult's clearance at E = 1 and no occupancy; share_r the
route's fraction of it; carriage_r the fraction of the route the enzyme
carries. enzyme_i, private_i and volume_i are the person's multipliers. g is
the product of held effects on the `private` channel, or on `renal` for
the renal route.

The enzyme follows its target with first-order turnover:

    dE/dt = k_turn · (target − E),   target = product of held `abundance` effects

Between two changes of what a person holds, E relaxes exponentially, so the
value a course starts from is computed in closed form from the whole dated
history of Factors; nothing before the first intake is integrated.

An oral dose enters a depot and leaves it first-order, at the absorption
class's rate, times the fed multiplier when taken with food, times the
occasion's haste. Bioavailability scales the dose. A depot 36 time constants
old is emptied into plasma. Intravenous doses enter as a bolus or a constant
infusion.

The equations are integrated by an adaptive Dormand–Prince 5(4) pair with
dense output (`kinetics::integrate`), restarted at every event. One
implementation is generic over the scalar: `f64`, forward-mode `Dual` and
`Nest` for gradients, and SIMD `Lanes` for the runtime ensemble. An
integration that exceeds its step allowance is abandoned and reads as
not-a-number; the forge counts these.

## Coordinates and priors

Every uncertain quantity is one unconstrained coordinate, standard normal
under its prior except the spreads:

| quantity | law | prior stated in the ledger as |
|---|---|---|
| clearance, volume, half-occupancy, turnover, absorption rate, fed multiplier, effect | log-normal | median and fold: 95 % within median ÷ fold and median × fold |
| route share weight | log-normal, normalised over the routes of a source | share and the source's share spread |
| bioavailability, carriage, drift share | logit-normal | median and spread |
| size exponents | normal | mean and standard deviation |
| spreads | half-normal on the natural scale | scale |

Seven spreads are standard deviations of logarithms: between people in enzyme
capacity, private clearance and volume; between occasions in absorption haste
(`occasion`) and in clearance (wander); and between the populations
studies draw from, in clearance (`cohort`) and in volume (`build`). One-visit
studies fix the sum of the enzyme and wander variances and say nothing of how
it divides, so the ledger's coordinates are that sum (`sway`) and the share of
it that is wander (`drift`); the two spreads are derived. The share's prior
comes from replicate visits the fit does not use. The synthesis adds one more, the `discord`:
the disagreement between the model and a printed statistic that no modelled
variance explains.

## Likelihood

The evidence is printed summary statistics, never individual data. Each
finding marked `fit` is one term.

1. **Reading.** The protocol is simulated for the arm's median member, and the
   statistic is read off the simulated course the way its author computed it:
   clearance is dose over area extrapolated along the terminal slope, the
   half-life is that slope over the last two thirds of the sampled span, a
   peak is searched on a geometric grid and refined by a parabola
   (`druggie-forge/src/reading.rs`). Nonlinear kinetics therefore bias the
   prediction exactly as they biased the source.
2. **Scale.** A statistic is weighed on the log scale. A geometric mean with
   its coefficient of variation, or with a confidence interval, gives the mean
   and variance of logarithms directly. An arithmetic mean with a standard
   deviation is matched to a log-normal by moments; the centre and variance so
   recovered are blunter than those of the logarithms themselves, and each is
   weighed as that of fewer subjects, by the delta method on the first two raw
   moments (`evidence::Observed`). A median is weighed as the mean of 2/π as
   many subjects. A mean printed alone is taken at its logarithm and owes the
   model's account of how far such a mean lies above the mean of logarithms,
   v/2 − (eᵛ − 1)/2n.
3. **Lean.** How the log of the reading moves with the log of each thing that
   differs between people or occasions (enzyme, private, volume, haste) is its
   lean, taken by nested forward-mode differentiation at a reference position
   and held there. This is the first-order linearisation of population
   pharmacokinetics; the reference is the mean of a pilot run.
4. **Variance.** A term's own variance is discord². Everything else it shares,
   and every shared shift is integrated out exactly: the study's offsets in
   clearance and in volume; per arm, the realised mean enzyme, private and
   volume of the subjects behind the statistic, each with variance spread²
   over what the statistic is worth in subjects; and per visit, their realised
   mean drift in clearance and haste of absorption, likewise. The covariance
   is a diagonal plus a few rank-one parts, inverted by the Woodbury identity
   (`density::joint`).
5. **Printed spread.** Where a source prints the variability between its
   subjects, the variance of the logarithm is weighed as a scaled chi-square
   about the model's between-plus-within variance, with the degrees of freedom
   the statistic is worth. Clearance, half-life, volume and total area of one
   analyte scatter across the same subjects as nearly one number (in the one
   study that prints every subject, log clearance and log half-life correlate
   at −0.99); the findings of that family present under one protocol share
   the degrees of freedom between them. This is what identifies the spreads.

Findings marked `holdout` are predicted and reported but not weighed;
`context` findings are shown to the reader only.

## Sampling

`druggie-forge quench` runs the No-U-Turn sampler (nuts-rs, low-rank mass
matrix): a two-chain pilot from the prior's centre, a re-linearisation at the
pilot's mean, then the final chains. Gradients are forward-mode, each study
differentiating only along the coordinates that move it. The account in
`crates/druggie-engine/posterior/report.txt` gives split R-hat and effective sample size for every
coordinate, divergences, abandoned courses, every quantity's posterior, and
each term's standardised miss.

`crates/druggie-engine/posterior/posterior.bin` holds the draws at single precision under the
ledger's seal, a SHA-256 over `structure.toml`, `factors.toml` and every
study. It is embedded at build time; the engine refuses a posterior whose seal
is not the embedded ledger's, and the gate fails until the forge quenches a
new one.

## The Ensemble at run time

The application never infers. It runs Twins: each takes one posterior draw,
a person (enzyme, private, volume, and the population they come from), a product for each Vehicle and
serving, and an occasion (haste per intake, the day's clearance). Every random
number is a pure function of the Twin, the stream and the thing drawn for, so
editing one intake leaves the noise of every other where it was. Bands are the
5, 25, 50, 75 and 95 % quantiles across Twins.

The budget of a band's variance comes from three companion ensembles that
share successively more streams with the base: the covariance between the
base and a companion is the variance owned by the layers they share. The
shares are named EVIDENCE (the posterior), YOU (the person), PRODUCT and
OCCASION.

If the Cycle fails to settle, the solver runs out of steps, or a reading
is not finite, the entire affected course is excluded at every grid time.
The Scope reports incomplete Twins rather than treating them as zero.
The variance budget uses only Twin indices that finished in all four
ensembles, and needs at least two such matches. With no complete base
course there is no estimate.

For each Twin a Cycle repeats its serving strengths and absorption rates.
Each dose leaves a geometric series of gut remnants at the cycle boundary.
The solver sums those series and iterates the Cycle's nonlinear plasma
trajectory from the mean-inflow equilibrium until the final and initial
amounts agree within 1e-7 relative to 1 µmol plus the amount. Only the
settled Cycle is displayed. The dated view starts on a repeating background
before the displayed interval and replays the local-clock schedule, dated
Factors and one-off intakes together. One-off doses never enter the Cycle.

### Oral ephedrine sulphate

Enter the anhydrous sulphate salt mass, not the free base or hydrochloride.
Two moles of ephedrine per mole of sulphate give 0.77113 mg of parent base
per mg of salt. The ephedrine Trace excludes norephedrine. Renal clearance
is predominant: urine pH and impaired kidney function can move the tail
substantially. Neither is quantified here. The pharmaceutical exposure
parameters are literature priors, not an independent fit to concentration
observations. Sources: [Csajka et al., Table 3 and Results](https://doi.org/10.1111/j.1365-2125.2005.02254.x)
and [Persky et al., Table 3](https://doi.org/10.1111/j.1365-2125.2003.02062.x).
As a scale check, the reference parameters for 25 mg sulphate imply a peak
of 75.5 µg/L at 1.44 h and 6.1 µg/L at 24 h. The pharmaceutical curve in
Csajka Fig. 4 peaks near 70 µg/L and reaches roughly 6 µg/L at 24 h. This
checks normalization against the source cohort, not predictive coverage.
Drawing ephedrine and caffeine together does not model their interaction.

### Caffeine response

The ΔMAP Trace illustrates change from baseline **mean arterial pressure** in
[Shi et al. (1993)](https://doi.org/10.1038/clpt.1993.3), not systolic
pressure or subjective stimulation. For plasma caffeine C in mg/L, the effect
site and tolerance site follow dX/dt = k(C − X). Eq. 1 and Table II (Strategy I)
give k = 1.73 and 0.72 per hour respectively, and
ΔMAP = 20.60 × X_effect / (1 + X_tolerance / 0.24) mmHg. With constant
C = 3 mg/L, the typical model settles at +4.58 mmHg, not zero. This is acute
tolerance on an hours scale, not an estimate of long-term adaptation.

Both sites integrate with each Twin's actual concentration trajectory. On a
Cycle the first-order site map is x ↦ exp(−kP)x + b, so its starting value is
b/(1 − exp(−kP)), where b is its final value from zero over the settled
kinetics of period P. The displayed line is the pointwise median, with
fixed published response coefficients; there is no personal pressure band.
The reported CVs describe between-person differences, not parameter errors.

The fit used seven male habitual coffee drinkers who smoked, studied after
abstinence. The repeated-dose arm was intravenous; later coffee schedules
were simulations. Repeated oral studies found both residual and near-complete
tolerance ([Lovallo et al.](https://pubmed.ncbi.nlm.nih.gov/14967827/);
[Robertson et al.](https://doi.org/10.1172/JCI110124)). Neither a parent-only
causal mechanism nor the accuracy of this extrapolation to a settled Routine is
established. Ephedrine contributes nothing to this *caffeine* response plot;
that does not mean it has no cardiovascular effect.

## Known tensions

- A band is the model's own uncertainty. No finding is withheld, and no
  measured curve of a person outside the fitted studies has been set against
  a band; coverage is unvalidated.
- The linearisation holds leans at one position and drops curvature. Where
  kinetics are strongly nonlinear (repeated high doses, a blocked enzyme)
  leans move with the parameters and the likelihood is approximate.
- The readings mirror the sources' estimators in outline only: an exact area
  for a trapezoid sum, a chord across the terminal span for a regression
  slope, an interpolated peak for a sampled maximum.
- Errors that one assay or one fitted curve puts into several statistics are
  not shared between them beyond the modelled shifts. Haste is one draw for a
  whole protocol, where each dose has its own.
- Survey coefficients enter as priors on effects, restated from total
  clearance to the enzyme at a fixed nine tenths. Constraining the model's
  predicted survey contrast, with its transport uncertainty, would be exact.
- At run time one drift in clearance and one product per Vehicle serve a
  whole chart, and a study's offset is drawn into the Twin as if it were the
  person's.
- A blocker on the `catalysis` channel multiplies enzyme speed by one number
  at any caffeine level; a competitive blocker loses grip as caffeine rises.
- Effects on one channel multiply. Almost no source tests a combination.
- A Cycle repeats the same within-Twin serving on the corresponding day of each
  Cycle. Real variation from one Cycle to the next is not a periodic input.
