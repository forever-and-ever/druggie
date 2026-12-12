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
    /// If present, the first half-open interval of this length at `start`
    /// contains only the repeating schedule. Its periodic boundary state
    /// initializes the course; later draughts may include one-offs.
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
    /// Original Twin positions, including holes left by a failed course.
    complete: Vec<bool>,
    times: usize,
    substances: usize,
    /// Milligrams in the body, indexed `[twin][time][substance]`.
    amount: Vec<f32>,
    /// Milligrams per litre of plasma, indexed alike.
    concentration: Vec<f32>,
    /// Caffeine-associated change in MAP, indexed [twin][time].
    pressure: Vec<f32>,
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
    let mut complete = vec![stride > 0; twins];
    let mut amount = vec![0.0_f32; twins * stride];
    let mut concentration = vec![0.0_f32; twins * stride];
    let mut pressure = vec![0.0; twins * times];
    if stride > 0 {
        amount
            .par_chunks_mut(PACK * stride)
            .zip(concentration.par_chunks_mut(PACK * stride))
            .zip(pressure.par_chunks_mut(PACK * times))
            .zip(complete.par_chunks_mut(PACK))
            .enumerate()
            .for_each(|(pack, (((amount, concentration), pressure), complete))| {
                run(
                    model,
                    posterior,
                    case,
                    streams,
                    pack * PACK,
                    [amount, concentration, pressure],
                    complete,
                );
            });
    }
    Raw {
        complete,
        times,
        substances,
        amount,
        concentration,
        pressure,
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
    [amount, concentration, pressure]: [&mut [f32]; 3],
    complete: &mut [bool],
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
                inflow[cargo.substance] += strength.exp().scale(micromoles * rate)
                    * population.bioavailability[cargo.substance];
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
    if let Some(cycle) = case.cycle_h
        && !seat(model, &mut course, &inflow, cycle)
    {
        complete.fill(false);
        for values in [amount, concentration, pressure] {
            values.fill(f32::NAN);
        }
        return;
    }
    let effort = integrate(
        &model.pressor,
        &course,
        &case.grid,
        STEPPING,
        |time, state| {
            let regime = course.regime_at(case.grid[time]);
            let [fast, slow] = model.pressor.pressure_slots().map(|slot| state[slot]);
            for (lane, valid) in complete.iter_mut().enumerate() {
                #[expect(clippy::cast_possible_truncation, reason = "display precision")]
                {
                    let slot = lane * times + time;
                    pressure[slot] = model.calibration.change(
                        model.milligrams(model.caffeine, fast.0[lane]),
                        model.milligrams(model.caffeine, slow.0[lane]),
                    ) as f32;
                    *valid &= pressure[slot].is_finite();
                }
            }
            for (substance, &micromoles) in state[..substances].iter().enumerate() {
                let molar = micromoles / regime.volume[substance];
                for (lane, valid) in complete.iter_mut().enumerate() {
                    let slot = (lane * times + time) * substances + substance;
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "readings are kept at single precision, ample for drawing"
                    )]
                    {
                        amount[slot] = model.milligrams(substance, micromoles.0[lane]) as f32;
                        concentration[slot] = model.milligrams(substance, molar.0[lane]) as f32;
                        *valid &= amount[slot].is_finite() && concentration[slot].is_finite();
                    }
                }
            }
        },
    );
    if effort.abandoned {
        complete.fill(false);
    }
}

/// Seat a body at the settled load of `inflow`, micromoles per hour of each
/// substance reaching plasma.
fn seat<R: Real>(model: &Model, course: &mut Course<R>, inflow: &[R], cycle: f64) -> bool {
    let topology = &model.pressor;
    let start = course.start;
    let end = start + cycle;
    let mut load = settled_load(topology, &course.regimes[0], course.enzyme, inflow);
    // The remnant of each earlier matching depot is a geometric series.
    // Retain its absorption rate: a gut remnant is not a bolus into plasma.
    let mut orbit = Course {
        start,
        enzyme: course.enzyme,
        regimes: vec![course.regimes[0].clone()],
        events: Vec::new(),
    };
    let doses: Vec<_> = course
        .events
        .iter()
        .copied()
        .take_while(|(t, _)| *t < end)
        .filter(|(_, event)| matches!(event, Event::Dose { .. }))
        .collect();
    for &(at, event) in &doses {
        if let Event::Dose {
            species,
            amount,
            rate,
        } = event
        {
            let residual =
                amount * rate.scale(at - end).exp() / (R::ONE - rate.scale(-cycle).exp());
            orbit.events.push((
                start,
                Event::Dose {
                    species,
                    amount: residual,
                    rate,
                },
            ));
        }
    }
    let depots = orbit.events.len();
    orbit.events.extend(
        load.iter()
            .enumerate()
            .map(|(species, &amount)| (start, Event::Bolus { species, amount })),
    );
    orbit.events.extend(doses);
    // Solve the cycle boundary condition rather than assuming a number of days.
    for iteration in 0..2048 {
        let mut next = load.clone();
        let effort = integrate(topology, &orbit, &[end], STEPPING, |_, state| {
            next.copy_from_slice(&state[..load.len()]);
        });
        if effort.abandoned {
            return false;
        }
        let converged = next
            .iter()
            .zip(&load)
            .all(|(&a, &b)| ((a - b) / (R::ONE + a)).magnitude() < 1e-7);
        for (slot, &value) in next.iter().enumerate() {
            orbit.events[depots + slot].1 = Event::Bolus {
                species: slot,
                amount: value,
            };
        }
        load = next;
        if converged {
            break;
        }
        if iteration == 2047 || load.iter().any(|x| !x.magnitude().is_finite()) {
            return false;
        }
    }
    // For a periodic driving concentration the one-cycle map of each link
    // is x ↦ exp(-kP) x + b. One pass from zero yields b.
    let mut links = [R::ZERO; 2];
    let effort = integrate(topology, &orbit, &[end], STEPPING, |_, state| {
        links = array::from_fn(|i| {
            state[topology.pressure_slots()[i]]
                .scale(-1.0 / (-model.calibration.rates_per_hour[i] * cycle).exp_m1())
        });
    });
    if effort.abandoned {
        return false;
    }
    course.events = std::iter::once((start, Event::Pressor(links)))
        .chain(
            orbit
                .events
                .drain(..depots + load.len())
                .chain(course.events.drain(..)),
        )
        .collect();
    true
}

impl Raw {
    /// Number of Twins requested, including unfinished courses.
    pub const fn twins(&self) -> usize {
        self.complete.len()
    }

    /// Number of Twins that produced finite readings across the entire course.
    pub fn completed(&self) -> usize {
        self.survivors().count()
    }

    fn survivors(&self) -> impl Iterator<Item = usize> {
        self.complete
            .iter()
            .enumerate()
            .filter_map(|(index, &ok)| ok.then_some(index))
    }

    // Every time, substance and reading must describe the same population.
    fn reduce<T: Send>(
        &self,
        at: impl Fn(usize, usize) -> f32 + Sync,
        summarize: fn(&mut [f32]) -> T,
    ) -> Vec<T> {
        let twins: Vec<_> = self.survivors().collect();
        if twins.is_empty() {
            return Vec::new();
        }
        (0..self.times)
            .into_par_iter()
            .map_init(
                || Vec::with_capacity(twins.len()),
                |values, time| {
                    values.clear();
                    values.extend(twins.iter().map(|&twin| at(twin, time)));
                    summarize(values)
                },
            )
            .collect()
    }

    /// Population-model ΔMAP summary, not an individual pressure interval.
    /// Empty if no Twin completed the course.
    pub fn pressure_curve(&self) -> Vec<f32> {
        self.reduce(
            |twin, time| self.pressure[twin * self.times + time],
            |values| {
                *values
                    .select_nth_unstable_by(values.len() / 2, f32::total_cmp)
                    .1
            },
        )
    }

    fn values(&self, reading: Reading) -> &[f32] {
        match reading {
            Reading::Amount => &self.amount,
            Reading::Concentration => &self.concentration,
        }
    }

    /// One original Twin's unfiltered reading. An abandoned course may
    /// contain non-finite values; use the summaries for presentation.
    pub fn at(&self, reading: Reading, twin: usize, time: usize, substance: usize) -> f32 {
        self.values(reading)[(twin * self.times + time) * self.substances + substance]
    }

    /// Per grid time, the [`LEVELS`] quantiles of one substance's reading
    /// across completed Twins. Empty if none finished.
    pub fn bands(&self, reading: Reading, substance: usize) -> Vec<[f32; 5]> {
        self.reduce(
            |twin, time| self.at(reading, twin, time, substance),
            |across| {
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
            },
        )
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

/// The same original Twins in all four streams, never independently
/// compacted. A longer base can supply the prefix the companions drew.
pub struct Pairing<'a> {
    streams: [&'a Raw; 4],
    twins: Vec<usize>,
}

impl<'a> Pairing<'a> {
    /// # Panics
    ///
    /// Panics for unequal companion shapes, a shorter base, or different grid lengths
    /// or substance counts.
    pub fn new(base: &'a Raw, companions: &'a [Raw; 3]) -> Self {
        let count = companions[0].twins();
        assert!(
            base.twins() >= count
                && companions.iter().all(|raw| raw.twins() == count
                    && raw.times == base.times
                    && raw.substances == base.substances),
            "budget companions must match the base or a prefix of it"
        );
        let [a, b, c] = companions;
        let streams = [base, a, b, c];
        let twins = (0..count)
            .filter(|&twin| streams.iter().all(|raw| raw.complete[twin]))
            .collect();
        Self { streams, twins }
    }

    /// Twins with a complete course in every stream.
    pub const fn completed(&self) -> usize {
        self.twins.len()
    }

    /// Per grid time, the budget of one reading, absent when fewer than two
    /// matched Twins remain or when they agree.
    pub fn budget(&self, reading: Reading, substance: usize) -> Vec<Option<Budget>> {
        let times = self.streams[0].times;
        if self.completed() < 2 {
            return vec![None; times];
        }
        #[expect(clippy::cast_precision_loss, reason = "a Twin count is far below 2^52")]
        let count = self.completed() as f64;
        (0..times)
            .map(|time| {
                // Centre first: cancellation in E[XY] - E[X]E[Y] can overwhelm
                // the variation between almost identical courses.
                let rows = self.twins.iter().map(|&twin| {
                    self.streams
                        .map(|raw| f64::from(raw.at(reading, twin, time, substance)))
                });
                let sums = rows
                    .clone()
                    .fold([0.0; 4], |sums, row| array::from_fn(|i| sums[i] + row[i]));
                let means = sums.map(|sum| sum / count);
                let products = rows.fold([0.0; 4], |sums, row| {
                    let base = row[0] - means[0];
                    array::from_fn(|i| sums[i] + base * (row[i] - means[i]))
                });
                let [total, evidence, person, product] = products.map(|sum| sum / count);
                if total == 0.0 {
                    return None;
                }
                // Sampling noise can reverse successive cumulative shares.
                let evidence = evidence.clamp(0.0, total);
                let person = person.clamp(evidence, total);
                let product = product.clamp(person, total);
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a share lies within the unit interval"
                )]
                let share = |variance: f64| (variance / total) as f32;
                Some(Budget {
                    evidence: share(evidence),
                    person: share(person - evidence),
                    product: share(product - person),
                    occasion: share(total - product),
                })
            })
            .collect()
    }
}

/// Per grid time, the budget of one substance's reading, or none where the
/// matched Twins are too few or leave no variance to share out. `base` and the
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
    assert_eq!(
        base.twins(),
        companions[0].twins(),
        "ensembles compared for a budget must share their shape"
    );
    Pairing::new(base, companions).budget(reading, substance)
}

#[cfg(test)]
mod tests;
