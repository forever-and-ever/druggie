//! The Ensemble: many Twins of one subject, each a joint draw of what the
//! evidence leaves uncertain, run through the same case.
//!
//! Every random number is a pure function of what it belongs to: the Twin,
//! the stream, and the thing drawn for. Editing one intake therefore leaves
//! the noise of every other intake where it was, and the picture does not
//! shimmer between edits.

use std::{array, f64::consts::TAU};

use rayon::prelude::*;

use crate::{
    kinetics::{Course, Event, Stepping, integrate, settled_load},
    model::{Entrance, Episode, Intake, Model, Person, Scenario},
    posterior::Posterior,
    scalar::{Lanes, Real},
};

/// Twins advanced per instruction.
const PACK: usize = 4;

const STEPPING: Stepping = Stepping::Adaptive {
    relative: 1e-5,
    absolute: 1e-6,
    longest: 6.0,
    most: 1_000_000,
};

/// The quantiles a band is drawn from.
pub const LEVELS: [f64; 5] = [0.05, 0.25, 0.5, 0.75, 0.95];

/// One subject's situation on a clock of hours.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    /// The hour the bodies start; no draught precedes it. They hold nothing
    /// unless `cycle_h` seats them.
    pub start: f64,
    pub weight_kg: f64,
    pub episodes: Vec<Episode>,
    pub draughts: Vec<Draught>,
    /// Ascending hours, none before `start`, at which the Twins are read.
    pub grid: Vec<f64>,
    /// The period, in hours from `start`, with which the draughts repeat. Each
    /// body then starts holding the settled load of its expected dosing over
    /// one period, so that it reaches its steady state sooner than from
    /// empty.
    pub cycle_h: Option<f64>,
}

/// Servings of one vehicle taken at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draught {
    /// What this draught's noise is keyed by; stable across edits.
    pub key: u64,
    pub at: f64,
    /// The vehicle, by ledger position.
    pub vehicle: usize,
    pub servings: f64,
    pub fed: bool,
}

/// Which realisation of each layer of uncertainty an ensemble draws. Two
/// ensembles that share a stream share that layer Twin for Twin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Streams {
    /// Who the subject is: enzyme capacity, private clearance, volume, and
    /// which population they come from.
    pub person: u64,
    /// What the vehicles carry: the product in hand and each serving of it.
    pub product: u64,
    /// What differs between occasions: absorption speed and the day's
    /// clearance.
    pub occasion: u64,
}

impl Streams {
    pub const BASE: Self = Self {
        person: 0,
        product: 0,
        occasion: 0,
    };
}

/// A standard normal variate that is a pure function of `key`.
pub fn normal(key: [u64; 3]) -> f64 {
    // SplitMix64's finaliser (Steele, Lea and Flood 2014), chained over the
    // key, feeding the Box-Muller transform.
    let mix = |state: u64| {
        let state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        state ^ (state >> 31)
    };
    let seed = key.iter().fold(0x9E37_79B9_7F4A_7C15_u64, |state, part| {
        mix(state
            .wrapping_add(*part)
            .wrapping_add(0x9E37_79B9_7F4A_7C15))
    });
    #[expect(
        clippy::cast_precision_loss,
        reason = "53 bits are kept, which a double holds exactly"
    )]
    let unit = |bits: u64| ((bits >> 11) as f64 + 0.5) / (1_u64 << 53) as f64;
    (-2.0 * unit(seed).ln()).sqrt() * (TAU * unit(mix(seed ^ 0xD6E8_FEB8_6659_FD93))).cos()
}

const fn stream(layer: u64, realisation: u64) -> u64 {
    (layer << 56) | realisation
}

/// Every Twin's amounts and concentrations at every grid time.
#[derive(Clone, Debug)]
pub struct Raw {
    twins: usize,
    times: usize,
    substances: usize,
    /// Milligrams in the body, indexed `[twin][time][substance]`.
    amount: Vec<f32>,
    /// Milligrams per litre of plasma, indexed alike.
    concentration: Vec<f32>,
}

/// Which of a Twin's two readings is meant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reading {
    /// Milligrams in the body.
    Amount,
    /// Milligrams per litre of plasma.
    Concentration,
}

/// Run `twins` Twins of `case`.
///
/// # Panics
///
/// Panics when the posterior is empty.
pub fn simulate(
    model: &Model,
    posterior: &Posterior,
    case: &Case,
    twins: usize,
    streams: Streams,
) -> Raw {
    assert!(!posterior.is_empty(), "an ensemble needs posterior draws");
    let (times, substances) = (case.grid.len(), model.substances());
    let stride = times * substances;
    let mut amount = vec![0.0_f32; twins * stride];
    let mut concentration = vec![0.0_f32; twins * stride];
    if stride > 0 {
        amount
            .par_chunks_mut(PACK * stride)
            .zip(concentration.par_chunks_mut(PACK * stride))
            .enumerate()
            .for_each(|(pack, (amount, concentration))| {
                run(
                    model,
                    posterior,
                    case,
                    streams,
                    pack * PACK,
                    amount,
                    concentration,
                );
            });
    }
    Raw {
        twins,
        times,
        substances,
        amount,
        concentration,
    }
}

/// Advance one pack of Twins, the first of them `first`, and write as many
/// as the output slices hold.
fn run(
    model: &Model,
    posterior: &Posterior,
    case: &Case,
    streams: Streams,
    first: usize,
    amount: &mut [f32],
    concentration: &mut [f32],
) {
    type Pack = Lanes<PACK>;
    let (times, substances) = (case.grid.len(), model.substances());
    let twin = |lane: usize| (first + lane) as u64;
    // Posterior rows are taken in a fixed scrambled order, so that any
    // number of Twins spans every chain.
    let row = |lane: usize| {
        let scrambled = twin(lane).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 11;
        (scrambled % posterior.len() as u64) as usize
    };
    let coordinates: Vec<Pack> = (0..model.keys().len())
        .map(|index| {
            Lanes(array::from_fn(|lane| {
                f64::from(posterior.draw(row(lane))[index])
            }))
        })
        .collect();
    let population = model.population(&coordinates);
    let spread = population.spread;
    let draw =
        |stream: u64, thing: u64| Lanes(array::from_fn(|lane| normal([twin(lane), stream, thing])));
    let person = stream(1, streams.person);
    let product = stream(2, streams.product);
    let occasion = stream(3, streams.occasion);
    let shared = spread.cohort * draw(person, 3) + spread.wander * draw(occasion, u64::MAX);
    let body = Person {
        enzyme: (spread.enzyme * draw(person, 0) + shared).exp(),
        private: (spread.private * draw(person, 1) + shared).exp(),
        volume: (spread.volume * draw(person, 2) + spread.build * draw(person, 4)).exp(),
    };
    let mut intakes = Vec::new();
    // Micromoles per hour each substance is expected to reach plasma at, over
    // one period of a repeating case.
    let mut inflow = vec![Pack::ZERO; substances];
    let period = case
        .cycle_h
        .map(|cycle_h| (case.start + cycle_h, cycle_h.recip()));
    for draught in &case.draughts {
        let carrier = &model.carriers()[draught.vehicle];
        let haste = (spread.occasion * draw(occasion, draught.key)).exp();
        for cargo in &carrier.cargo {
            let substance = cargo.substance as u64;
            let held =
                draw(product, ((draught.vehicle as u64) << 8) | substance).scale(cargo.product);
            let strength = held
                + draw(product, draught.key.rotate_left(8) ^ substance ^ (1 << 63))
                    .scale(cargo.serving);
            let micromoles = model.micromoles(cargo.substance, cargo.milligrams * draught.servings);
            if let Some((end, rate)) = period
                && draught.at < end
            {
                // Over a steady state one serving's noise averages to its
                // mean, e^{σ²/2}; the product in hand does not.
                let expected = (held + Pack::lift(0.5 * cargo.serving * cargo.serving)).exp();
                inflow[cargo.substance] +=
                    expected.scale(micromoles * rate) * population.bioavailability[cargo.substance];
            }
            intakes.push(Intake {
                at: draught.at,
                substance: cargo.substance,
                labelled: false,
                micromoles: strength.exp().scale(micromoles),
                entrance: Entrance::Oral {
                    class: carrier.class,
                    fed: draught.fed,
                    haste,
                },
            });
        }
    }
    let mut course = model.course(
        &population,
        &Scenario {
            start: case.start,
            weight_kg: case.weight_kg,
            person: body,
            episodes: &case.episodes,
            intakes: &intakes,
        },
    );
    if period.is_some() {
        seat(model, &mut course, &inflow);
    }
    let held = amount.len() / (times * substances);
    integrate(
        model.topology(false),
        &course,
        &case.grid,
        STEPPING,
        |time, state| {
            let regime = course.regime_at(case.grid[time]);
            for (substance, &micromoles) in state[..substances].iter().enumerate() {
                let molar = micromoles / regime.volume[substance];
                for lane in 0..held {
                    let slot = (lane * times + time) * substances + substance;
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "readings are kept at single precision, ample for drawing"
                    )]
                    {
                        amount[slot] = model.milligrams(substance, micromoles.0[lane]) as f32;
                        concentration[slot] = model.milligrams(substance, molar.0[lane]) as f32;
                    }
                }
            }
        },
    );
}

/// Seat a body at the settled load of `inflow`, micromoles per hour of each
/// substance reaching plasma.
fn seat<R: Real>(model: &Model, course: &mut Course<R>, inflow: &[R]) {
    let load = settled_load(
        model.topology(false),
        &course.regimes[0],
        course.enzyme,
        inflow,
    );
    let start = course.start;
    let seated = load
        .into_iter()
        .enumerate()
        .map(|(species, amount)| (start, Event::Bolus { species, amount }));
    course.events = seated.chain(course.events.drain(..)).collect();
}

impl Raw {
    pub const fn twins(&self) -> usize {
        self.twins
    }

    fn values(&self, reading: Reading) -> &[f32] {
        match reading {
            Reading::Amount => &self.amount,
            Reading::Concentration => &self.concentration,
        }
    }

    /// One Twin's reading of one substance at one grid time.
    pub fn at(&self, reading: Reading, twin: usize, time: usize, substance: usize) -> f32 {
        self.values(reading)[(twin * self.times + time) * self.substances + substance]
    }

    /// Per grid time, the [`LEVELS`] quantiles of one substance's reading
    /// across the Twins.
    pub fn bands(&self, reading: Reading, substance: usize) -> Vec<[f32; 5]> {
        (0..self.times)
            .into_par_iter()
            .map(|time| {
                let mut across: Vec<f32> = (0..self.twins)
                    .map(|twin| self.at(reading, twin, time, substance))
                    .collect();
                across.sort_unstable_by(f32::total_cmp);
                LEVELS.map(|level| {
                    #[expect(
                        clippy::cast_precision_loss,
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "a Twin count is far below 2^52 and the position lies within it"
                    )]
                    let place = (level * (across.len() - 1) as f64).round() as usize;
                    across[place]
                })
            })
            .collect()
    }
}

/// The share of a reading's variance each layer of uncertainty owns; the
/// four sum to one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// What the studies leave undetermined about people in general.
    pub evidence: f32,
    /// Who this subject is among people.
    pub person: f32,
    /// What the vehicles actually carried.
    pub product: f32,
    /// What differs from one occasion to the next.
    pub occasion: f32,
}

/// The streams of the three ensembles that, beside a base ensemble, apportion
/// its variance: each shares one more layer with the base than the last.
pub const fn companions() -> [Streams; 3] {
    [
        Streams {
            person: 1,
            product: 1,
            occasion: 1,
        },
        Streams {
            person: 0,
            product: 1,
            occasion: 1,
        },
        Streams {
            person: 0,
            product: 0,
            occasion: 1,
        },
    ]
}

/// Per grid time, the budget of one substance's reading, or none where the
/// Twins agree and leave no variance to share out. `base` and the
/// `companions` share posterior draws Twin for Twin and were run under
/// [`Streams::BASE`] and [`companions`]; the covariance between the base and
/// a companion is the variance owned by the layers they share.
///
/// # Panics
///
/// Panics when the ensembles differ in shape.
pub fn budget(
    base: &Raw,
    companions: &[Raw; 3],
    reading: Reading,
    substance: usize,
) -> Vec<Option<Budget>> {
    assert!(
        companions
            .iter()
            .all(|raw| raw.twins == base.twins && raw.times == base.times),
        "ensembles compared for a budget must share their shape"
    );
    #[expect(clippy::cast_precision_loss, reason = "a Twin count is far below 2^52")]
    let count = base.twins as f64;
    (0..base.times)
        .map(|time| {
            let column = |raw: &Raw| -> Vec<f64> {
                (0..raw.twins)
                    .map(|twin| f64::from(raw.at(reading, twin, time, substance)))
                    .collect()
            };
            let own = column(base);
            let mean = |values: &[f64]| values.iter().sum::<f64>() / count;
            let centre = mean(&own);
            let shared = |other: &Raw| {
                let other = column(other);
                let other_centre = mean(&other);
                own.iter()
                    .zip(&other)
                    .map(|(left, right)| (left - centre) * (right - other_centre))
                    .sum::<f64>()
                    / count
            };
            let total = shared(base);
            // Sampling noise can order the cumulative shares wrongly; each
            // is held between its predecessor and the whole.
            let mut rungs = [0.0; 4];
            let mut floor = 0.0_f64;
            for (rung, companion) in rungs.iter_mut().zip(companions) {
                floor = shared(companion).clamp(floor, total.max(floor));
                *rung = floor;
            }
            rungs[3] = total.max(floor);
            let share = |upper: f64, lower: f64| {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a share lies within the unit interval"
                )]
                let share = ((upper - lower) / total) as f32;
                share
            };
            (total > 0.0).then(|| Budget {
                evidence: share(rungs[0], 0.0),
                person: share(rungs[1], rungs[0]),
                product: share(rungs[2], rungs[1]),
                occasion: share(rungs[3], rungs[2]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
