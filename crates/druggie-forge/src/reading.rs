//! What the model predicts a source would print.
//!
//! Each reading mirrors the arithmetic of the pharmacokineticist who produced
//! the printed number: areas are extrapolated beyond the last sample along
//! the terminal slope, and clearance is dose over that area.
//!
//! A term's lean is how the logarithm of its reading moves with the
//! logarithm of each thing that differs between people or occasions. It is
//! read off the same course, run in a scalar that differentiates along those
//! four directions.

use std::{
    f64::consts::LN_2,
    sync::atomic::{AtomicU64, Ordering},
};

use druggie_engine::{
    kinetics::{Course, Stepping, integrate},
    model::{Entrance, Intake, Model, Person, Population, Scenario},
    scalar::{Nest, Real},
};

use crate::evidence::{Gauge, Plan};

/// The directions of a lean: enzyme capacity, private clearance, volume, and
/// absorption haste.
pub const LATENTS: usize = 4;

// The gradient holds the sequence of steps fixed, while a moved coordinate
// moves it; value and gradient therefore agree only to the order of the
// stepping tolerance. One part in a million keeps them together where the
// likelihood is sharp, for a quarter more work than one in ten thousand.
const STEPPING: Stepping = Stepping::Adaptive {
    relative: 1e-6,
    absolute: 1e-8,
    longest: 500.0,
    most: STEPS,
};

// A course costs some hundreds of steps where the posterior lies. Far out,
// where a clearance a million times too fast makes the equations stiff, it
// would cost millions; the sampler is better told the place is unreadable.
const STEPS: u32 = 20_000;

/// Courses abandoned as too stiff since the process began.
static ABANDONED: AtomicU64 = AtomicU64::new(0);

pub fn abandoned() -> u64 {
    ABANDONED.load(Ordering::Relaxed)
}

struct Trace<'a, S> {
    plan: &'a Plan,
    course: &'a Course<S>,
    width: usize,
    states: Vec<S>,
}

impl<S: Real> Trace<'_, S> {
    fn concentration(&self, index: usize, species: usize) -> S {
        self.states[index * self.width + species]
            / self.course.regime_at(self.plan.grid[index]).volume[species]
    }

    fn exposure(&self, index: usize, species: usize) -> S {
        self.states[index * self.width + self.plan.lens.topology().exposure(species)]
    }

    /// The terminal rate constant, per hour, and the grid position it ends at.
    fn terminal(&self, species: usize, window: Option<(usize, usize)>) -> (S, usize) {
        let Some((from, to)) = window else {
            unreachable!("a term that reads the terminal phase has one planned")
        };
        let span = self.plan.grid[to] - self.plan.grid[from];
        let slope = (self.concentration(from, species).ln() - self.concentration(to, species).ln())
            .scale(span.recip());
        (slope, to)
    }

    /// Exposure from the course's start, extrapolated without end.
    fn endless(&self, species: usize, window: Option<(usize, usize)>) -> S {
        let (slope, end) = self.terminal(species, window);
        self.exposure(end, species) + self.concentration(end, species) / slope
    }

    /// Hours after the last dose of the greatest concentration, and that
    /// concentration, refined by the parabola through the highest reading
    /// and its neighbours.
    fn summit(&self, species: usize) -> (S, S) {
        let plan = self.plan;
        let heights: Vec<S> = plan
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
            return (S::lift(after(top)), heights[top]);
        }
        let (before, at, beyond) = (after(top - 1), after(top), after(top + 1));
        let (low, high, far) = (heights[top - 1], heights[top], heights[top + 1]);
        let (left, right) = (at - before, at - beyond);
        let (fall, rise) = (high - far, high - low);
        let curvature = fall.scale(left) - rise.scale(right);
        if curvature.span().0 <= 0.0 {
            return (S::lift(at), high);
        }
        let time = S::lift(at)
            - (fall.scale(left * left) - rise.scale(right * right)) / curvature.scale(2.0);
        let basis = |one: f64, other: f64, own: f64| {
            ((time - S::lift(one)) * (time - S::lift(other)))
                .scale(((own - one) * (own - other)).recip())
        };
        let height = low * basis(at, beyond, before)
            + high * basis(before, beyond, at)
            + far * basis(before, at, beyond);
        (time, height)
    }
}

/// Run a plan's course for one member of its arm, absorbing every oral dose
/// `haste` times as fast, and read every term in its printed unit.
fn gauge<S: Real>(
    model: &Model,
    plan: &Plan,
    population: &Population<S>,
    person: Person<S>,
    haste: S,
) -> Vec<S> {
    let intakes: Vec<Intake<S>> = plan
        .intakes
        .iter()
        .map(|intake| Intake {
            at: intake.at,
            substance: intake.substance,
            labelled: intake.labelled,
            micromoles: S::lift(intake.micromoles),
            entrance: match intake.entrance {
                Entrance::Oral { class, fed, .. } => Entrance::Oral { class, fed, haste },
                Entrance::Vein { over_h } => Entrance::Vein { over_h },
            },
        })
        .collect();
    let course = plan.lens.focus(&model.course(
        population,
        &Scenario {
            start: plan.start,
            weight_kg: plan.weight_kg,
            person,
            episodes: &plan.episodes,
            intakes: &intakes,
        },
    ));
    let topology = plan.lens.topology();
    let width = topology.fixed();
    let mut states = vec![S::ZERO; plan.grid.len() * width];
    let effort = integrate(topology, &course, &plan.grid, STEPPING, |index, state| {
        states[index * width..][..width].copy_from_slice(&state[..width]);
    });
    if effort.abandoned {
        let _before = ABANDONED.fetch_add(1, Ordering::Relaxed);
    }
    let trace = Trace {
        plan,
        course: &course,
        width,
        states,
    };
    plan.terms
        .iter()
        .map(|term| {
            let (species, window) = (term.species, term.terminal);
            match term.gauge {
                Gauge::Clearance { dose } => S::lift(dose) / trace.endless(species, window),
                Gauge::HalfLife => S::lift(LN_2) / trace.terminal(species, window).0,
                Gauge::Volume { dose } => {
                    S::lift(dose)
                        / trace.endless(species, window)
                        / trace.terminal(species, window).0
                }
                Gauge::Peak => trace.summit(species).1,
                Gauge::PeakTime => trace.summit(species).0,
                Gauge::Area { from, to } => {
                    to.map_or_else(
                        || trace.endless(species, window),
                        |to| trace.exposure(to, species),
                    ) - trace.exposure(from, species)
                }
                Gauge::Concentration { at } => trace.concentration(at, species),
                Gauge::Ratio { over, at } => {
                    trace.concentration(at, species) / trace.concentration(at, over)
                }
            }
            .scale(term.scale)
        })
        .collect()
}

/// What the median member of a plan's arm would have had printed for each
/// term.
pub fn read<R: Real>(model: &Model, plan: &Plan, population: &Population<R>) -> Vec<R> {
    gauge(model, plan, population, Person::MEDIAN, R::ONE)
}

/// Each term's lean under one population.
pub fn leans(model: &Model, plan: &Plan, population: &Population<f64>) -> Vec<[f64; LATENTS]> {
    let latent = |slot: usize| Nest::<f64, LATENTS>::variable(0.0, slot).exp();
    gauge(
        model,
        plan,
        &population.map(Nest::lift),
        Person {
            enzyme: latent(0),
            private: latent(1),
            volume: latent(2),
        },
        latent(3),
    )
    .into_iter()
    .map(|reading| reading.ln().slope)
    .collect()
}
