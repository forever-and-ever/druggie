//! The log posterior over the model's coordinates and the discord, with its
//! gradient.
//!
//! A study's printed means are jointly normal on the log scale. What the
//! model cannot know about a study is integrated out exactly: the offsets in
//! clearance and in volume of the population it drew from, each arm's
//! realised mean enzyme capacity, private clearance and volume, and each
//! visit's realised mean drift in clearance and haste of absorption. Each shifts every term in proportion to the
//! term's lean, so the covariance is a diagonal plus a few rank-one parts,
//! inverted by the Woodbury identity.
//!
//! The leans are taken at one reference position and held there: the
//! first-order linearisation of between-subject variability that population
//! pharmacokinetics has long used. The caller sets the reference, and may
//! move it once a pilot has found where the posterior lies.

use druggie_engine::{
    ledger::Role,
    model::{Law, Model},
    scalar::{Dual, Real},
};
use rayon::prelude::*;

use crate::{
    evidence::{Evidence, Observed},
    reading::{LATENTS, leans, read},
};

/// One study: the plans weighed together.
struct Block {
    plans: Vec<usize>,
    /// Per plan, its arm's position among the block's arms.
    arms: Vec<usize>,
    /// The coordinates the block's likelihood depends on, ascending.
    relevant: Vec<usize>,
}

impl Block {
    fn place(&self, arm: usize, visit: usize) -> Place {
        Place {
            arm,
            arms: self.arms.iter().max().map_or(0, |last| last + 1),
            visit,
            visits: self.plans.len(),
        }
    }
}

pub struct Density<'a> {
    pub model: &'a Model,
    pub evidence: &'a Evidence,
    discord: Law,
    blocks: Vec<Block>,
    /// Per plan, the coordinates its rows depend on.
    reach: Vec<Vec<usize>>,
    /// Per plan and term, the lean at the reference position.
    leans: Vec<Vec<[f64; LATENTS]>>,
}

/// Where a plan sits in its study's joint likelihood: its arm among the
/// study's arms and its visit among the study's protocols.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub arm: usize,
    pub arms: usize,
    pub visit: usize,
    pub visits: usize,
}

/// One term's part in its study's joint likelihood.
pub struct Row<R> {
    /// Printed centre less the model's, on the log scale.
    pub miss: R,
    /// Variance private to the term: the discord.
    pub own: R,
    /// Standard deviations of the shared shifts, one per integrated latent.
    pub loadings: Vec<R>,
    /// Variance of the logarithm across the arm's subjects.
    pub spread: R,
}

fn square<R: Real>(value: R) -> R {
    value * value
}

/// Log density of the misses under a covariance of `own` on the diagonal
/// plus the outer products of the loading columns.
fn joint<R: Real>(rows: &[Row<R>]) -> R {
    let Some(first) = rows.first() else {
        return R::ZERO;
    };
    let latents = first.loadings.len();
    let mut capacity = vec![R::ZERO; latents * latents];
    let mut pull = vec![R::ZERO; latents];
    let mut log = R::ZERO;
    for row in rows {
        log -= (square(row.miss) / row.own + row.own.ln()).scale(0.5);
        for (left, loading) in row.loadings.iter().enumerate() {
            let weighted = *loading / row.own;
            pull[left] += weighted * row.miss;
            for (right, other) in row.loadings.iter().enumerate().take(left + 1) {
                capacity[left * latents + right] += weighted * *other;
            }
        }
    }
    // Cholesky of the identity plus the capacity; its diagonal carries the
    // determinant, its forward solve the quadratic form.
    for column in 0..latents {
        for row in column..latents {
            let mut sum = capacity[row * latents + column];
            if row == column {
                sum += R::ONE;
            }
            for prior in 0..column {
                sum -= capacity[row * latents + prior] * capacity[column * latents + prior];
            }
            capacity[row * latents + column] = if row == column {
                sum.sqrt()
            } else {
                sum / capacity[column * latents + column]
            };
        }
        let mut solved = pull[column];
        for prior in 0..column {
            solved -= capacity[column * latents + prior] * pull[prior];
        }
        let pivot = capacity[column * latents + column];
        pull[column] = solved / pivot;
        log += square(pull[column]).scale(0.5) - pivot.ln();
    }
    log
}

impl<'a> Density<'a> {
    /// The density with its leans taken at `reference`.
    pub fn new(model: &'a Model, evidence: &'a Evidence, discord: f64, reference: &[f64]) -> Self {
        let mut density = Self {
            model,
            evidence,
            discord: Law::HalfNormal { scale: discord },
            blocks: Vec::new(),
            reach: Vec::new(),
            leans: Vec::new(),
        };
        density.linearise(reference);
        // A coordinate is relevant to a plan when moving it alone moves any
        // of the plan's rows from either of two unrelated base points.
        let print = |plan: usize, moved: Option<usize>, base: f64| -> Vec<u64> {
            density
                .rows(
                    plan,
                    Place {
                        arm: 0,
                        arms: 1,
                        visit: 0,
                        visits: 1,
                    },
                    |at| {
                        if moved == Some(at) { base + 0.25 } else { base }
                    },
                )
                .into_iter()
                .flat_map(|row| {
                    [row.miss, row.own, row.spread]
                        .into_iter()
                        .chain(row.loadings)
                        .map(f64::to_bits)
                })
                .collect()
        };
        density.reach = (0..evidence.plans.len())
            .into_par_iter()
            .map(|plan| {
                let bases = [0.3, -0.45].map(|base| (base, print(plan, None, base)));
                (0..density.dimension())
                    .filter(|&index| {
                        bases
                            .iter()
                            .any(|(base, rest)| print(plan, Some(index), *base) != *rest)
                    })
                    .collect()
            })
            .collect();
        density.blocks = (0..evidence.studies.len())
            .map(|study| {
                let plans: Vec<usize> = (0..evidence.plans.len())
                    .filter(|&plan| evidence.plans[plan].study == study)
                    .collect();
                let mut seen = Vec::new();
                let arms = plans
                    .iter()
                    .map(|&plan| {
                        let arm = evidence.plans[plan].arm;
                        seen.iter()
                            .position(|&held| held == arm)
                            .unwrap_or_else(|| {
                                seen.push(arm);
                                seen.len() - 1
                            })
                    })
                    .collect();
                let mut relevant: Vec<usize> = plans
                    .iter()
                    .flat_map(|&plan| density.reach[plan].iter().copied())
                    .collect();
                relevant.sort_unstable();
                relevant.dedup();
                Block {
                    plans,
                    arms,
                    relevant,
                }
            })
            .collect();
        density
    }

    /// Take every lean afresh at `reference`.
    pub fn linearise(&mut self, reference: &[f64]) {
        let population = self.model.population(&reference[..self.model.keys().len()]);
        self.leans = self
            .evidence
            .plans
            .par_iter()
            .map(|plan| leans(self.model, plan, &population))
            .collect();
    }

    /// The model's coordinates, then the discord.
    pub fn dimension(&self) -> usize {
        self.model.keys().len() + 1
    }

    pub fn discord(&self, coordinate: f64) -> f64 {
        self.discord.value(coordinate)
    }

    /// Every term of a plan, fitted or withheld, as it enters its study's
    /// likelihood.
    pub fn rows<R: Real>(
        &self,
        plan: usize,
        place: Place,
        coordinate: impl Fn(usize) -> R,
    ) -> Vec<Row<R>> {
        let last = self.model.keys().len();
        let coordinates: Vec<R> = (0..last).map(&coordinate).collect();
        let population = self.model.population(&coordinates);
        let discord = self.discord.value(coordinate(last));
        let spread = population.spread;
        let leans = &self.leans[plan];
        let plan = &self.evidence.plans[plan];
        read(self.model, plan, &population)
            .into_iter()
            .zip(&plan.terms)
            .zip(leans)
            .map(|((reading, term), &[enzyme, private, volume, haste])| {
                let Observed {
                    centre,
                    skewed,
                    n,
                    weight,
                    ..
                } = term.observed;
                // The mean over the subjects behind a statistic strays from
                // the population's by a spread over the root of what the
                // statistic is worth in subjects.
                let shrink = weight.sqrt().recip();
                let drift = spread.wander.scale(enzyme + private);
                let hurry = spread.occasion.scale(haste);
                let total = square(spread.enzyme.scale(enzyme))
                    + square(spread.private.scale(private))
                    + square(spread.volume.scale(volume))
                    + square(drift)
                    + square(hurry);
                let mut miss = R::lift(centre) - reading.ln();
                if skewed {
                    // The logarithm of the mean of n log-normal values lies
                    // above the mean of their logarithms by v/2 − (eᵛ − 1)/2n.
                    miss -= (total - (total.exp() - R::ONE).scale(n.recip())).scale(0.5);
                }
                let mut loadings = vec![R::ZERO; 2 + 3 * place.arms + 2 * place.visits];
                loadings[0] = spread.cohort.scale(enzyme + private);
                loadings[1] = spread.build.scale(volume);
                let person = 2 + 3 * place.arm;
                loadings[person] = spread.enzyme.scale(enzyme * shrink);
                loadings[person + 1] = spread.private.scale(private * shrink);
                loadings[person + 2] = spread.volume.scale(volume * shrink);
                let visit = 2 + 3 * place.arms + 2 * place.visit;
                loadings[visit] = drift.scale(shrink);
                loadings[visit + 1] = hurry.scale(shrink);
                Row {
                    miss,
                    own: square(discord),
                    loadings,
                    spread: total,
                }
            })
            .collect()
    }

    /// Log likelihood of one study's fitted terms, given each plan's rows.
    fn settle<R: Real>(&self, block: &Block, rows: Vec<Vec<Row<R>>>) -> R {
        let mut fitted = Vec::new();
        let mut log = R::ZERO;
        for (&plan, rows) in block.plans.iter().zip(rows) {
            let terms = &self.evidence.plans[plan].terms;
            for (term, row) in terms.iter().zip(rows) {
                if term.role != Role::Fit {
                    continue;
                }
                // The variance of logarithms across the subjects is a scaled
                // chi-square about the model's. The summaries of one
                // analyte's disposition scatter as nearly one number, so
                // they share its degrees of freedom between them.
                if let Some(printed) = term.observed.variance {
                    let kin: f64 = if term.gauge.disposition() {
                        terms
                            .iter()
                            .filter(|other| {
                                other.role == Role::Fit
                                    && other.species == term.species
                                    && other.gauge.disposition()
                                    && other.observed.variance.is_some()
                            })
                            .map(|_| 1.0)
                            .sum()
                    } else {
                        1.0
                    };
                    log -= (row.spread.ln() + R::lift(printed) / row.spread)
                        .scale(0.5 * term.observed.freedom / kin);
                }
                fitted.push(row);
            }
        }
        log + joint(&fitted)
    }

    /// The plans of each study, each with its place.
    pub fn studies(&self) -> impl Iterator<Item = Vec<(usize, Place)>> {
        self.blocks.iter().map(|block| {
            block
                .plans
                .iter()
                .zip(&block.arms)
                .enumerate()
                .map(|(visit, (&plan, &arm))| (plan, block.place(arm, visit)))
                .collect()
        })
    }

    /// Number of coordinates each plan's rows depend on.
    pub fn reach(&self) -> Vec<usize> {
        self.reach.iter().map(Vec::len).collect()
    }

    /// One plan's rows with their slopes along `held`, each simulated while
    /// differentiating along at most `P` of those coordinates and then
    /// spread over the `W` slots `held` occupies.
    fn seeded<const P: usize, const W: usize>(
        &self,
        plan: usize,
        place: Place,
        position: &[f64],
        local: &[(usize, usize)],
    ) -> Vec<Row<Dual<W>>> {
        let widen = |narrow: Dual<P>| {
            let mut slope = [0.0; W];
            for (&(_, slot), partial) in local.iter().zip(narrow.slope) {
                slope[slot] = partial;
            }
            Dual {
                value: narrow.value,
                slope,
            }
        };
        self.rows(plan, place, |index| {
            local
                .iter()
                .position(|&(seeded, _)| seeded == index)
                .map_or_else(
                    || Dual::lift(position[index]),
                    |slot| Dual::variable(position[index], slot),
                )
        })
        .into_iter()
        .map(|row| Row {
            miss: widen(row.miss),
            own: widen(row.own),
            loadings: row.loadings.into_iter().map(widen).collect(),
            spread: widen(row.spread),
        })
        .collect()
    }

    /// One block's log likelihood and its slope along each relevant
    /// coordinate, `W` coordinates to a pass.
    fn slopes<const W: usize>(&self, block: &Block, position: &[f64]) -> (f64, Vec<(usize, f64)>) {
        let mut value = 0.0;
        let mut slopes = Vec::with_capacity(block.relevant.len());
        for held in block.relevant.chunks(W) {
            let rows = block
                .plans
                .par_iter()
                .zip(&block.arms)
                .enumerate()
                .map(|(visit, (&plan, &arm))| {
                    // The plan differentiates only along what it depends on.
                    let local: Vec<(usize, usize)> = held
                        .iter()
                        .enumerate()
                        .filter(|(_, index)| self.reach[plan].contains(index))
                        .map(|(slot, &index)| (index, slot))
                        .collect();
                    let place = block.place(arm, visit);
                    match local.len() {
                        0..=8 => self.seeded::<8, W>(plan, place, position, &local),
                        9..=16 => self.seeded::<16, W>(plan, place, position, &local),
                        17..=24 => self.seeded::<24, W>(plan, place, position, &local),
                        25..=32 => self.seeded::<32, W>(plan, place, position, &local),
                        _ => self.seeded::<48, W>(plan, place, position, &local),
                    }
                })
                .collect();
            let weighed: Dual<W> = self.settle(block, rows);
            value = weighed.value;
            slopes.extend(held.iter().copied().zip(weighed.slope));
        }
        (value, slopes)
    }

    /// The log posterior at `position`, up to a constant, and its gradient.
    pub fn evaluate(&self, position: &[f64], gradient: &mut [f64]) -> f64 {
        let mut total = 0.0;
        let laws = self.model.laws().iter().chain([&self.discord]);
        for ((law, &coordinate), slope) in laws.zip(position).zip(gradient.iter_mut()) {
            let prior = law.log_prior(Dual::<1>::variable(coordinate, 0));
            total += prior.value;
            *slope = prior.slope[0];
        }
        let parts: Vec<(f64, Vec<(usize, f64)>)> = self
            .blocks
            .par_iter()
            .map(|block| match block.relevant.len() {
                0..=16 => self.slopes::<16>(block, position),
                17..=24 => self.slopes::<24>(block, position),
                25..=32 => self.slopes::<32>(block, position),
                _ => self.slopes::<48>(block, position),
            })
            .collect();
        for (value, slopes) in parts {
            total += value;
            for (index, slope) in slopes {
                gradient[index] += slope;
            }
        }
        total
    }
}
