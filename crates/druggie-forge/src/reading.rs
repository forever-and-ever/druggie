//! What the model predicts a source would print.
//!
//! Each reading mirrors the arithmetic of the pharmacokineticist who produced
//! the printed number: areas are extrapolated beyond the last sample along
//! the terminal slope, and clearance is dose over that area.
//!
//! A reading also carries its lean: how its logarithm moves with the
//! logarithm of each thing that differs between people or occasions. The
//! course is run in a scalar nested over the caller's, differentiating along
//! those four directions, so a lean is itself a quantity of the caller's
//! scalar and carries whatever derivatives that scalar carries.

use std::f64::consts::LN_2;

use druggie_engine::{
    kinetics::{Course, Stepping, integrate},
    model::{Entrance, Intake, Model, Person, Population, Scenario},
    scalar::{Nest, Real},
};

use crate::evidence::{Gauge, Plan};

/// The directions of a lean: enzyme capacity, private clearance, volume, and
/// absorption haste.
pub const LATENTS: usize = 4;

type Jet<R> = Nest<R, LATENTS>;

const STEPPING: Stepping = Stepping::Adaptive {
    relative: 1e-6,
    absolute: 1e-8,
    longest: 500.0,
};

/// The model's account of one term.
#[derive(Clone, Copy, Debug)]
pub struct Reading<R> {
    /// The arm's median member, in the printed unit.
    pub value: R,
    /// Derivative of the logarithm of `value` by the logarithm of each
    /// latent.
    pub lean: [R; LATENTS],
}

struct Trace<'a, R> {
    plan: &'a Plan,
    course: &'a Course<Jet<R>>,
    width: usize,
    states: Vec<Jet<R>>,
}

impl<R: Real> Trace<'_, R> {
    fn concentration(&self, index: usize, species: usize) -> Jet<R> {
        self.states[index * self.width + species]
            / self.course.regime_at(self.plan.grid[index]).volume[species]
    }

    fn exposure(&self, index: usize, species: usize) -> Jet<R> {
        self.states[index * self.width + self.plan.lens.topology().exposure(species)]
    }

    /// The terminal rate constant, per hour, and the grid position it ends at.
    fn terminal(&self, species: usize) -> (Jet<R>, usize) {
        let Some((from, to)) = self.plan.terminal else {
            unreachable!("a term that reads the terminal phase has one planned")
        };
        let span = self.plan.grid[to] - self.plan.grid[from];
        let slope = (self.concentration(from, species).ln() - self.concentration(to, species).ln())
            .scale(span.recip());
        (slope, to)
    }

    /// Exposure from the course's start, extrapolated without end.
    fn endless(&self, species: usize) -> Jet<R> {
        let (slope, end) = self.terminal(species);
        self.exposure(end, species) + self.concentration(end, species) / slope
    }

    /// Hours after the last dose of the greatest concentration, and that
    /// concentration, refined by the parabola through the highest reading
    /// and its neighbours.
    fn summit(&self, species: usize) -> (Jet<R>, Jet<R>) {
        let plan = self.plan;
        let heights: Vec<Jet<R>> = plan
            .peak
            .iter()
            .map(|&index| self.concentration(index, species))
            .collect();
        let after = |slot: usize| plan.grid[plan.peak[slot]] - plan.last_dose;
        let Some(top) = (0..heights.len())
            .max_by(|&left, &right| heights[left].span().0.total_cmp(&heights[right].span().0))
        else {
            unreachable!("a term that reads a peak has a search planned")
        };
        if top == 0 || top + 1 == heights.len() {
            return (Jet::lift(after(top)), heights[top]);
        }
        let (before, at, beyond) = (after(top - 1), after(top), after(top + 1));
        let (low, high, far) = (heights[top - 1], heights[top], heights[top + 1]);
        let (left, right) = (at - before, at - beyond);
        let (fall, rise) = (high - far, high - low);
        let curvature = fall.scale(left) - rise.scale(right);
        if curvature.span().0 <= 0.0 {
            return (Jet::lift(at), high);
        }
        let time = Jet::lift(at)
            - (fall.scale(left * left) - rise.scale(right * right)) / curvature.scale(2.0);
        let basis = |one: f64, other: f64, own: f64| {
            ((time - Jet::lift(one)) * (time - Jet::lift(other)))
                .scale(((own - one) * (own - other)).recip())
        };
        let height = low * basis(at, beyond, before)
            + high * basis(before, beyond, at)
            + far * basis(before, at, beyond);
        (time, height)
    }
}

/// Run a plan's course for its arm's median member and read every term.
pub fn read<R: Real>(model: &Model, plan: &Plan, population: &Population<R>) -> Vec<Reading<R>> {
    let population = population.map(|value| Jet {
        value,
        slope: [R::ZERO; LATENTS],
    });
    let latent = |slot: usize| Jet::variable(R::ZERO, slot).exp();
    let haste = latent(3);
    let intakes: Vec<Intake<Jet<R>>> = plan
        .intakes
        .iter()
        .map(|intake| Intake {
            at: intake.at,
            substance: intake.substance,
            labelled: intake.labelled,
            micromoles: Jet::lift(intake.micromoles),
            entrance: match intake.entrance {
                Entrance::Oral { class, fed, .. } => Entrance::Oral { class, fed, haste },
                Entrance::Vein { over_h } => Entrance::Vein { over_h },
            },
        })
        .collect();
    let course = plan.lens.focus(&model.course(
        &population,
        &Scenario {
            start: plan.start,
            weight_kg: plan.weight_kg,
            person: Person {
                enzyme: latent(0),
                private: latent(1),
                volume: latent(2),
            },
            episodes: &plan.episodes,
            intakes: &intakes,
        },
    ));
    let topology = plan.lens.topology();
    let width = topology.fixed();
    let mut states = vec![Jet::ZERO; plan.grid.len() * width];
    integrate(topology, &course, &plan.grid, STEPPING, |index, state| {
        states[index * width..][..width].copy_from_slice(&state[..width]);
    });
    let trace = Trace {
        plan,
        course: &course,
        width,
        states,
    };
    plan.terms
        .iter()
        .map(|term| {
            let species = term.species;
            let value = match term.gauge {
                Gauge::Clearance { dose } => Jet::lift(dose) / trace.endless(species),
                Gauge::HalfLife => Jet::lift(LN_2) / trace.terminal(species).0,
                Gauge::Volume { dose } => {
                    Jet::lift(dose) / trace.endless(species) / trace.terminal(species).0
                }
                Gauge::Peak => trace.summit(species).1,
                Gauge::PeakTime => trace.summit(species).0,
                Gauge::Area { from, to } => {
                    to.map_or_else(|| trace.endless(species), |to| trace.exposure(to, species))
                        - trace.exposure(from, species)
                }
                Gauge::Concentration { at } => trace.concentration(at, species),
                Gauge::Ratio { over, at } => {
                    trace.concentration(at, species) / trace.concentration(at, over)
                }
            }
            .scale(term.scale);
            Reading {
                value: value.value,
                lean: value.ln().slope,
            }
        })
        .collect()
}
