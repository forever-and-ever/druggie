//! What the model predicts a source would print.
//!
//! Each reading mirrors the arithmetic of the pharmacokineticist who produced
//! the printed number: areas are extrapolated beyond the last sample along
//! the terminal slope, and clearance is dose over that area.

use std::f64::consts::LN_2;

use druggie_engine::{
    kinetics::{Course, Event, Stepping, integrate},
    model::{Entrance, Intake, Model, Person, Population, Scenario},
    scalar::Real,
};

use crate::evidence::{Gauge, Plan};

const STEPPING: Stepping = Stepping::Adaptive {
    relative: 1e-6,
    absolute: 1e-8,
    longest: 4.0,
};

/// The model's account of one term.
#[derive(Clone, Copy, Debug)]
pub struct Reading<R> {
    /// The arm's median member, in the printed unit.
    pub value: R,
    /// Variance of the logarithm between people, where the model states one.
    pub between: Option<R>,
    /// Variance of the logarithm within a person between occasions.
    pub within: R,
}

struct Trace<'a, R> {
    plan: &'a Plan,
    course: &'a Course<R>,
    width: usize,
    states: Vec<R>,
}

impl<R: Real> Trace<'_, R> {
    fn concentration(&self, index: usize, species: usize) -> R {
        self.states[index * self.width + species]
            / self.course.regime_at(self.plan.grid[index]).volume[species]
    }

    fn exposure(&self, index: usize, species: usize) -> R {
        self.states[index * self.width + self.plan.topology.exposure(species)]
    }

    /// The terminal rate constant, per hour, and the grid position it ends at.
    fn terminal(&self, species: usize) -> (R, usize) {
        let Some((from, to)) = self.plan.terminal else {
            unreachable!("a term that reads the terminal phase has one planned")
        };
        let span = self.plan.grid[to] - self.plan.grid[from];
        let slope = (self.concentration(from, species).ln() - self.concentration(to, species).ln())
            .scale(span.recip());
        (slope, to)
    }

    /// Exposure from the course's start, extrapolated without end.
    fn endless(&self, species: usize) -> R {
        let (slope, end) = self.terminal(species);
        self.exposure(end, species) + self.concentration(end, species) / slope
    }

    /// Hours after the last dose of the greatest concentration, and that
    /// concentration, refined by the parabola through the three highest
    /// neighbouring readings.
    fn summit(&self, species: usize) -> (R, R) {
        let plan = self.plan;
        let heights: Vec<R> = plan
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
            return (R::lift(after(top)), heights[top]);
        }
        let (before, at, beyond) = (after(top - 1), after(top), after(top + 1));
        let (low, high, far) = (heights[top - 1], heights[top], heights[top + 1]);
        let (left, right) = (at - before, at - beyond);
        let (fall, rise) = (high - far, high - low);
        let curvature = fall.scale(left) - rise.scale(right);
        if curvature.span().0 <= 0.0 {
            return (R::lift(at), high);
        }
        let time = R::lift(at)
            - (fall.scale(left * left) - rise.scale(right * right)) / curvature.scale(2.0);
        let basis = |one: f64, other: f64, own: f64| {
            ((time - R::lift(one)) * (time - R::lift(other)))
                .scale(((own - one) * (own - other)).recip())
        };
        let height = low * basis(at, beyond, before)
            + high * basis(before, beyond, at)
            + far * basis(before, at, beyond);
        (time, height)
    }
}

/// Run a plan's course for one arm and read every term off it.
pub fn read<R: Real>(
    model: &Model,
    plan: &Plan,
    population: &Population<R>,
    person: Person<R>,
) -> Vec<Reading<R>> {
    let intakes: Vec<Intake<R>> = plan
        .intakes
        .iter()
        .map(|intake| Intake {
            at: intake.at,
            substance: intake.substance,
            labelled: intake.labelled,
            micromoles: R::lift(intake.micromoles),
            entrance: match intake.entrance {
                Entrance::Oral { class, fed, haste } => Entrance::Oral {
                    class,
                    fed,
                    haste: R::lift(haste),
                },
                Entrance::Vein { over_h } => Entrance::Vein { over_h },
            },
        })
        .collect();
    let course = model.course(
        population,
        &Scenario {
            start: plan.start,
            weight_kg: plan.weight_kg,
            person,
            episodes: &plan.episodes,
            intakes: &intakes,
        },
    );
    let width = plan.topology.fixed();
    let mut states = vec![R::ZERO; plan.grid.len() * width];
    integrate(
        &plan.topology,
        &course,
        &plan.grid,
        STEPPING,
        |index, state| states[index * width..][..width].copy_from_slice(&state[..width]),
    );
    let trace = Trace {
        plan,
        course: &course,
        width,
        states,
    };

    let square = |value: R| value * value;
    let spread = population.spread;
    let wander = square(spread.wander);
    let last = course.regime_at(plan.grid[plan.grid.len() - 1]);
    // Variance of the logarithm of a substance's clearance between people:
    // the enzyme's spread on the part the enzyme carries, the private spread
    // on the rest.
    let clearance = |species: usize| {
        let (mut carried, mut total) = (R::ZERO, R::ZERO);
        for (route, edge) in plan.topology.routes().iter().enumerate() {
            if edge.source == species {
                let shared = last.shared[route] * last.target * last.relief;
                carried += shared;
                total += shared + last.private[route];
            }
        }
        let carried = carried / total;
        square(carried * spread.enzyme) + square((R::ONE - carried) * spread.private)
    };

    plan.terms
        .iter()
        .map(|term| {
            let species = term.species;
            let swallowed = course.events.iter().rev().find_map(|(_, event)| match event {
                Event::Dose {
                    species: dosed,
                    rate,
                    ..
                } if *dosed == species => Some(*rate),
                _ => None,
            });
            let given = swallowed.is_some()
                || course.events.iter().any(|(_, event)| {
                    matches!(event, Event::Bolus { species: dosed, .. } | Event::Infusion { species: dosed, .. } if *dosed == species)
                });
            let (value, between, within) = match term.gauge {
                Gauge::Clearance { dose } => (
                    R::lift(dose) / trace.endless(species),
                    Some(clearance(species)),
                    wander,
                ),
                Gauge::HalfLife => (
                    R::lift(LN_2) / trace.terminal(species).0,
                    given.then(|| clearance(species) + square(spread.volume)),
                    wander,
                ),
                Gauge::Volume { dose } => (
                    R::lift(dose) / trace.endless(species) / trace.terminal(species).0,
                    Some(square(spread.volume)),
                    R::ZERO,
                ),
                Gauge::Peak | Gauge::PeakTime => {
                    let (time, height) = trace.summit(species);
                    let peak = matches!(term.gauge, Gauge::Peak);
                    let value = if peak { height } else { time };
                    match swallowed.filter(|_| plan.terminal.is_some()) {
                        // Sensitivities of the one-compartment oral curve to
                        // its absorption and elimination rate constants.
                        Some(rate) => {
                            let ratio = rate / trace.terminal(species).0;
                            let ratio = if (ratio.span().0 - 1.0).abs() < 1e-3 {
                                ratio + R::lift(2e-3)
                            } else {
                                ratio
                            };
                            let excess = ratio - R::ONE;
                            let log = ratio.ln();
                            let eliminated = clearance(species) + square(spread.volume);
                            if peak {
                                let lean = (ratio * log - excess) / square(excess);
                                (
                                    value,
                                    Some(
                                        square((lean - R::ONE) * spread.volume)
                                            + square(lean) * clearance(species),
                                    ),
                                    square(lean) * (square(spread.occasion) + wander),
                                )
                            } else {
                                let quick = R::ONE / log - ratio / excess;
                                let slow = R::ONE / excess - R::ONE / log;
                                (
                                    value,
                                    Some(square(slow) * eliminated),
                                    square(quick * spread.occasion) + square(slow) * wander,
                                )
                            }
                        }
                        None => (value, None, wander),
                    }
                }
                Gauge::Area { from, to } => {
                    let until = to.map_or_else(
                        || trace.endless(species),
                        |to| trace.exposure(to, species),
                    );
                    (
                        until - trace.exposure(from, species),
                        given.then(|| clearance(species)),
                        wander,
                    )
                }
                Gauge::Concentration { at } => (trace.concentration(at, species), None, wander),
                Gauge::Ratio { over, at } => (
                    trace.concentration(at, species) / trace.concentration(at, over),
                    None,
                    wander,
                ),
            };
            Reading {
                value: value.scale(term.scale),
                between,
                within,
            }
        })
        .collect()
}
