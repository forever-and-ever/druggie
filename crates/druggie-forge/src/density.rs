//! The log posterior over the model's coordinates and the synthesis's own
//! nuisance coordinates, with its gradient.
//!
//! Layout: the model's coordinates; the discord; one offset per study; three
//! latents per arm, the arm's realised mean enzyme capacity, private
//! clearance and volume. Every nuisance coordinate but the discord is
//! standard normal under its prior.

use druggie_engine::{
    ledger::Role,
    model::{Law, Model, Person},
    scalar::{Dual, Real},
};
use rayon::prelude::*;

use crate::{
    evidence::{Evidence, Observed, Plan},
    reading::{Reading, read},
};

/// Directions one simulation differentiates along.
const WIDTH: usize = 32;

pub struct Density<'a> {
    pub model: &'a Model,
    pub evidence: &'a Evidence,
    discord: Law,
    /// Per plan, the coordinates its likelihood depends on.
    relevant: Vec<Vec<usize>>,
}

/// Log likelihood of one printed statistic given the model's reading of it:
/// the mean of logarithms is normal about the reading, and where the model
/// states a spread the variance of logarithms is its scaled chi-square.
pub fn likelihood<R: Real>(observed: Observed, reading: &Reading<R>, discord: R) -> R {
    let spread = reading.between.map(|between| between + reading.within);
    let mut centre = R::lift(observed.centre);
    if observed.skewed
        && let Some(spread) = spread
    {
        centre -= spread.scale(0.5);
    }
    let variance = reading.within.scale(observed.n.recip()) + discord * discord;
    let miss = centre - reading.value.ln();
    let mut log = -(miss * miss / variance + variance.ln()).scale(0.5);
    if let (Some(printed), Some(spread)) = (observed.variance, spread)
        && observed.n > 1.0
    {
        log -= (spread.ln() + R::lift(printed) / spread).scale(0.5 * (observed.n - 1.0));
    }
    log
}

impl<'a> Density<'a> {
    pub fn new(model: &'a Model, evidence: &'a Evidence, discord: f64) -> Self {
        let mut density = Self {
            model,
            evidence,
            discord: Law::HalfNormal { scale: discord },
            relevant: Vec::new(),
        };
        // A coordinate is relevant to a plan when moving it alone moves the
        // plan's likelihood from either of two unrelated base points.
        density.relevant = evidence
            .plans
            .par_iter()
            .map(|plan| {
                let arm = density.arm(plan.arm);
                let candidates = (0..=density.discord_at())
                    .chain([density.study(plan.study)])
                    .chain(arm..arm + 3);
                let bases = [0.3, -0.45].map(|base| (base, density.weigh(plan, |_| base)));
                candidates
                    .filter(|&index| {
                        bases.iter().any(|&(base, rest)| {
                            let moved = density
                                .weigh(plan, |at| if at == index { base + 0.25 } else { base });
                            moved.to_bits() != rest.to_bits()
                        })
                    })
                    .collect()
            })
            .collect();
        density
    }

    pub fn dimension(&self) -> usize {
        self.arm(self.evidence.arms)
    }

    pub fn discord_at(&self) -> usize {
        self.model.keys().len()
    }

    /// Coordinate of a study's offset, in units of the cohort spread.
    pub fn study(&self, study: usize) -> usize {
        self.discord_at() + 1 + study
    }

    /// First of an arm's three latent coordinates.
    pub fn arm(&self, arm: usize) -> usize {
        self.study(self.evidence.studies.len()) + 3 * arm
    }

    pub fn discord<R: Real>(&self, coordinate: R) -> R {
        self.discord.value(coordinate)
    }

    /// The readings of one plan under the given coordinates, and the discord.
    pub fn readings<R: Real>(
        &self,
        plan: &Plan,
        coordinate: impl Fn(usize) -> R,
    ) -> (Vec<Reading<R>>, R) {
        let coordinates: Vec<R> = (0..self.discord_at()).map(&coordinate).collect();
        let population = self.model.population(&coordinates);
        let offset = population.spread.cohort * coordinate(self.study(plan.study));
        let arm = self.arm(plan.arm);
        let shrink = plan.cohort.sqrt().recip();
        let latent = |slot: usize, spread: R| (spread * coordinate(arm + slot)).scale(shrink);
        let person = Person {
            enzyme: (latent(0, population.spread.enzyme) + offset).exp(),
            private: (latent(1, population.spread.private) + offset).exp(),
            volume: latent(2, population.spread.volume).exp(),
        };
        (
            read(self.model, plan, &population, person),
            self.discord(coordinate(self.discord_at())),
        )
    }

    /// Log likelihood of one plan's fitted terms.
    fn weigh<R: Real>(&self, plan: &Plan, coordinate: impl Fn(usize) -> R) -> R {
        let (readings, discord) = self.readings(plan, coordinate);
        let mut total = R::ZERO;
        for (term, reading) in plan.terms.iter().zip(&readings) {
            if term.role == Role::Fit {
                total += likelihood(term.observed, reading, discord);
            }
        }
        total
    }

    /// The coordinates one plan's likelihood depends on.
    pub fn relevant(&self, plan: usize) -> &[usize] {
        &self.relevant[plan]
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
        for (&coordinate, slope) in position.iter().zip(gradient.iter_mut()).skip(self.study(0)) {
            total -= 0.5 * coordinate * coordinate;
            *slope = -coordinate;
        }
        let parts: Vec<(f64, Vec<(usize, f64)>)> = self
            .evidence
            .plans
            .par_iter()
            .zip(&self.relevant)
            .map(|(plan, relevant)| {
                let mut value = 0.0;
                let mut slopes = Vec::with_capacity(relevant.len());
                for held in relevant.chunks(WIDTH) {
                    let weighed: Dual<WIDTH> = self.weigh(plan, |index| {
                        held.iter().position(|&seeded| seeded == index).map_or_else(
                            || Dual::lift(position[index]),
                            |slot| Dual::variable(position[index], slot),
                        )
                    });
                    value = weighed.value;
                    slopes.extend(held.iter().copied().zip(weighed.slope));
                }
                (value, slopes)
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
