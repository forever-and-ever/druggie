//! The compiled model: the ledger's structure as coordinates, and the map
//! from coordinates, a person and a scenario to a course the kinetics can run.
//!
//! A coordinate is one unconstrained real number. Under its prior every
//! coordinate but a spread is standard normal, so a posterior is sampled and
//! stored in the space where the prior is a unit ball.

use std::{f64::consts::LN_2, iter};

use crate::{
    kinetics::{Course, Edge, Event, Regime, Topology},
    ledger::{Channel, Deviation, Exponent, Fraction, Ledger, Positive, Verdict},
    scalar::Real,
};

const CHANNELS: usize = 6;

/// What one coordinate stands for. Indices are ledger positions.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Key {
    Clearance(usize),
    Volume(usize),
    Bioavailability(usize),
    /// A route's unnormalised weight among the routes of its source.
    Share(usize),
    /// The fraction of a route the shared enzyme carries.
    Carriage(usize),
    HalfOccupancy,
    Turnover,
    Absorption(usize),
    Fed,
    /// The share of the sway's variance that is one person's drift from
    /// occasion to occasion.
    Drift,
    /// The power of weight over the reference weight that clearance follows.
    ClearanceExponent,
    /// The power of weight over the reference weight that volume follows.
    VolumeExponent,
    Spread(Latent),
    /// An effect, by its position in [`Model::effects`].
    Effect(usize),
}

/// A spread the ledger puts a prior on.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Latent {
    /// Enzyme capacity on one occasion: what persists in a person and what
    /// drifts, together.
    Sway,
    Private,
    Volume,
    Occasion,
    Cohort,
    Build,
}

/// How a coordinate becomes the quantity it stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Law {
    /// `median × exp(deviation × z)` with `z` standard normal.
    LogNormal { median: f64, deviation: f64 },
    /// `logistic(centre + deviation × z)` with `z` standard normal.
    LogitNormal { centre: f64, deviation: f64 },
    /// `mean + deviation × z` with `z` standard normal.
    Normal { mean: f64, deviation: f64 },
    /// `exp(u)`, half-normal with `scale` on the natural scale.
    HalfNormal { scale: f64 },
}

impl Law {
    pub fn value<R: Real>(self, coordinate: R) -> R {
        match self {
            Self::LogNormal { median, deviation } => {
                coordinate.scale(deviation).exp().scale(median)
            }
            Self::LogitNormal { centre, deviation } => {
                R::ONE / (R::ONE + (-(coordinate.scale(deviation) + R::lift(centre))).exp())
            }
            Self::Normal { mean, deviation } => coordinate.scale(deviation) + R::lift(mean),
            Self::HalfNormal { .. } => coordinate.exp(),
        }
    }

    /// Log prior density of the coordinate, up to a constant.
    pub fn log_prior<R: Real>(self, coordinate: R) -> R {
        match self {
            Self::LogNormal { .. } | Self::LogitNormal { .. } | Self::Normal { .. } => {
                (coordinate * coordinate).scale(-0.5)
            }
            Self::HalfNormal { scale } => {
                coordinate - coordinate.scale(2.0).exp().scale(0.5 / (scale * scale))
            }
        }
    }

    /// The coordinate at which a standard normal variate places the prior.
    pub fn draw(self, variate: f64) -> f64 {
        match self {
            Self::LogNormal { .. } | Self::LogitNormal { .. } | Self::Normal { .. } => variate,
            Self::HalfNormal { scale } => (scale * variate.abs()).max(f64::MIN_POSITIVE).ln(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Quantity {
    Fixed(f64),
    Free(usize),
}

/// The spreads a population carries, each the standard deviation of a
/// logarithm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spreads<T> {
    pub enzyme: T,
    pub private: T,
    pub volume: T,
    pub occasion: T,
    pub wander: T,
    pub cohort: T,
    pub build: T,
}

/// A modelled multiplier: one Factor at one level acting through one channel.
#[derive(Clone, Copy, Debug)]
pub struct Effect {
    pub factor: usize,
    pub level: usize,
    pub channel: Channel,
    quantity: Quantity,
}

/// A vehicle, compiled: how it is absorbed and what one serving carries.
#[derive(Clone, Debug)]
pub struct Carrier {
    /// Absorption class, by ledger position.
    pub class: usize,
    pub cargo: Vec<Cargo>,
}

/// One substance a vehicle carries.
#[derive(Clone, Copy, Debug)]
pub struct Cargo {
    pub substance: usize,
    /// Median milligrams per serving across products of the kind.
    pub milligrams: f64,
    /// Standard deviation of the logarithm between products of the kind.
    pub product: f64,
    /// Standard deviation of the logarithm between servings of one product.
    pub serving: f64,
}

/// The spreads as the ledger holds them. Evidence fixes how far enzyme
/// capacity sits from the median on one occasion far better than it splits
/// that between the person and the day, so the two are held as their sum and
/// the day's share of it.
#[derive(Debug)]
struct Scatter {
    sway: Quantity,
    drift: Quantity,
    private: Quantity,
    volume: Quantity,
    occasion: Quantity,
    cohort: Quantity,
    build: Quantity,
}

#[derive(Debug)]
struct Passage {
    source: usize,
    renal: bool,
    weight: Quantity,
    carriage: Quantity,
}

#[derive(Default)]
struct Coordinates {
    keys: Vec<Key>,
    laws: Vec<Law>,
}

impl Coordinates {
    fn free(&mut self, key: Key, law: Law) -> Quantity {
        self.keys.push(key);
        self.laws.push(law);
        Quantity::Free(self.keys.len() - 1)
    }

    fn positive(&mut self, key: Key, prior: Positive) -> Quantity {
        let median = prior.median();
        prior
            .log_deviation()
            .map_or(Quantity::Fixed(median), |deviation| {
                self.free(key, Law::LogNormal { median, deviation })
            })
    }

    fn fraction(&mut self, key: Key, prior: Fraction) -> Quantity {
        let median = prior.median();
        prior
            .logit_deviation()
            .map_or(Quantity::Fixed(median), |deviation| {
                let centre = (median / (1.0 - median)).ln();
                self.free(key, Law::LogitNormal { centre, deviation })
            })
    }

    fn exponent(&mut self, key: Key, prior: Exponent) -> Quantity {
        let mean = prior.mean();
        prior
            .deviation()
            .map_or(Quantity::Fixed(mean), |deviation| {
                self.free(key, Law::Normal { mean, deviation })
            })
    }

    fn spread(&mut self, latent: Latent, deviation: Deviation) -> Quantity {
        self.free(
            Key::Spread(latent),
            Law::HalfNormal {
                scale: deviation.half_normal,
            },
        )
    }
}

/// The ledger's structure, compiled.
#[derive(Debug)]
pub struct Model {
    keys: Vec<Key>,
    laws: Vec<Law>,
    molar_mass: Vec<f64>,
    clearance: Vec<Quantity>,
    volume: Vec<Quantity>,
    bioavailability: Vec<Quantity>,
    passages: Vec<Passage>,
    half_occupancy: Quantity,
    turnover_half_life: Quantity,
    absorption: Vec<Quantity>,
    fed: Quantity,
    scatter: Scatter,
    effects: Vec<Effect>,
    carriers: Vec<Carrier>,
    reference_weight: f64,
    clearance_exponent: Quantity,
    volume_exponent: Quantity,
    plain: Topology,
    /// Runtime-only response observer; absent from the likelihood.
    pub(crate) pressor: Topology,
    pub(crate) caffeine: usize,
    pub(crate) calibration: crate::ledger::Calibration,
    traced: Topology,
}

/// The population's parameters under one set of coordinates.
#[derive(Clone, Debug)]
pub struct Population<R> {
    /// Per substance: clearance of the reference adult at unit enzyme
    /// activity and no occupancy, litres per hour.
    pub clearance: Vec<R>,
    /// Per substance: apparent volume of the reference adult, litres.
    pub volume: Vec<R>,
    /// Per substance: fraction of an oral dose reaching plasma.
    pub bioavailability: Vec<R>,
    /// Per route: fraction of its source's clearance.
    pub share: Vec<R>,
    /// Per route: fraction the shared enzyme carries.
    pub carriage: Vec<R>,
    /// Micromoles per litre.
    pub half_occupancy: R,
    /// Hours.
    pub turnover_half_life: R,
    /// Per absorption class: fasted rate constant, per hour.
    pub absorption: Vec<R>,
    /// Multiplier on the absorption rate of a dose taken with food.
    pub fed: R,
    /// The power of weight over the reference weight that clearance follows.
    pub clearance_exponent: R,
    /// The power of weight over the reference weight that volume follows.
    pub volume_exponent: R,
    pub spread: Spreads<R>,
    /// Per [`Model::effects`] entry: its multiplier.
    pub effect: Vec<R>,
}

impl<R: Copy> Population<R> {
    /// The same population in another scalar.
    pub fn map<S>(&self, lift: impl Fn(R) -> S) -> Population<S> {
        let each = |values: &[R]| values.iter().map(|&value| lift(value)).collect();
        Population {
            clearance: each(&self.clearance),
            volume: each(&self.volume),
            bioavailability: each(&self.bioavailability),
            share: each(&self.share),
            carriage: each(&self.carriage),
            half_occupancy: lift(self.half_occupancy),
            turnover_half_life: lift(self.turnover_half_life),
            absorption: each(&self.absorption),
            fed: lift(self.fed),
            clearance_exponent: lift(self.clearance_exponent),
            volume_exponent: lift(self.volume_exponent),
            spread: Spreads {
                enzyme: lift(self.spread.enzyme),
                private: lift(self.spread.private),
                volume: lift(self.spread.volume),
                occasion: lift(self.spread.occasion),
                wander: lift(self.spread.wander),
                cohort: lift(self.spread.cohort),
                build: lift(self.spread.build),
            },
            effect: each(&self.effect),
        }
    }
}

/// One person's departures from the population median, as multipliers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Person<R> {
    pub enzyme: R,
    pub private: R,
    pub volume: R,
}

impl<R: Real> Person<R> {
    /// The person at the population median.
    pub const MEDIAN: Self = Self {
        enzyme: R::ONE,
        private: R::ONE,
        volume: R::ONE,
    };
}

/// A span of hours over which a person holds a Factor at a level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Episode {
    pub factor: usize,
    pub level: usize,
    pub from: f64,
    pub until: f64,
    /// Fraction of a cohort so exposed; one for a person. The cohort's median
    /// member is given the effect raised to this power.
    pub share: f64,
}

/// One dose entering one body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Intake<R> {
    pub at: f64,
    pub substance: usize,
    /// Whether the dose is traced apart from unlabelled substance.
    pub labelled: bool,
    pub micromoles: R,
    pub entrance: Entrance<R>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entrance<R> {
    /// Swallowed. `haste` multiplies the absorption rate for this occasion.
    Oral { class: usize, fed: bool, haste: R },
    /// Into a vein over `over_h` hours; zero is a bolus.
    Vein { over_h: f64 },
}

/// Everything about one body the model needs to run it.
#[derive(Clone, Copy, Debug)]
pub struct Scenario<'a, R> {
    /// The hour the course starts; no intake precedes it.
    pub start: f64,
    pub weight_kg: f64,
    pub person: Person<R>,
    pub episodes: &'a [Episode],
    pub intakes: &'a [Intake<R>],
}

impl Model {
    pub fn compile(ledger: &Ledger) -> Self {
        let mut coordinates = Coordinates::default();
        let mut clearance = Vec::new();
        let mut volume = Vec::new();
        let mut bioavailability = Vec::new();
        for (index, substance) in ledger.substances.iter().enumerate() {
            clearance.push(coordinates.positive(Key::Clearance(index), substance.clearance));
            volume.push(coordinates.positive(Key::Volume(index), substance.volume));
            bioavailability
                .push(coordinates.fraction(Key::Bioavailability(index), substance.bioavailability));
        }
        let mut passages = Vec::new();
        let mut edges = Vec::new();
        for (index, route) in ledger.routes.iter().enumerate() {
            let source = ledger.substances.place(&route.source);
            let weight = if ledger.drains(&route.source).count() == 1 {
                Quantity::Fixed(1.0)
            } else {
                coordinates.free(
                    Key::Share(index),
                    Law::LogNormal {
                        median: route.share,
                        deviation: ledger.substances[source].share_spread,
                    },
                )
            };
            passages.push(Passage {
                source,
                renal: route.renal,
                weight,
                carriage: coordinates.fraction(Key::Carriage(index), route.enzyme),
            });
            edges.push(Edge {
                source,
                product: route
                    .product
                    .as_ref()
                    .map(|product| ledger.substances.place(product)),
            });
        }
        let half_occupancy = coordinates.positive(Key::HalfOccupancy, ledger.enzyme.half_occupancy);
        let turnover_half_life =
            coordinates.positive(Key::Turnover, ledger.enzyme.turnover_half_life);
        let absorption = ledger
            .absorptions
            .iter()
            .enumerate()
            .map(|(index, class)| coordinates.positive(Key::Absorption(index), class.rate))
            .collect();
        let fed = coordinates.positive(Key::Fed, ledger.fed.multiplier);
        let clearance_exponent =
            coordinates.exponent(Key::ClearanceExponent, ledger.size.clearance.exponent);
        let volume_exponent =
            coordinates.exponent(Key::VolumeExponent, ledger.size.volume.exponent);
        let scatter = Scatter {
            sway: coordinates.spread(Latent::Sway, ledger.variability.sway),
            drift: coordinates.fraction(Key::Drift, ledger.variability.drift),
            private: coordinates.spread(Latent::Private, ledger.variability.private),
            volume: coordinates.spread(Latent::Volume, ledger.variability.volume),
            occasion: coordinates.spread(Latent::Occasion, ledger.variability.occasion),
            cohort: coordinates.spread(Latent::Cohort, ledger.variability.cohort),
            build: coordinates.spread(Latent::Build, ledger.variability.build),
        };
        let mut effects = Vec::new();
        for (factor, entry) in ledger.factors.iter().enumerate() {
            for ruling in &entry.ruling {
                let Verdict::Modelled { effect } = &ruling.verdict else {
                    continue;
                };
                for (level, held) in entry.level.iter().enumerate() {
                    let quantity =
                        coordinates.positive(Key::Effect(effects.len()), effect[&held.id]);
                    effects.push(Effect {
                        factor,
                        level,
                        channel: ruling.on,
                        quantity,
                    });
                }
            }
        }
        let species = ledger.substances.len();
        let caffeine = ledger.substances.place(&ledger.response.driver);
        let occupant = ledger.substances.place(&ledger.enzyme.occupant);
        let shadows = edges.iter().map(|edge| Edge {
            source: edge.source + species,
            product: edge.product.map(|product| product + species),
        });
        let traced = Topology::new(
            2 * species,
            edges.iter().copied().chain(shadows).collect(),
            &[occupant, occupant + species],
        );
        Self {
            keys: coordinates.keys,
            laws: coordinates.laws,
            molar_mass: ledger
                .substances
                .iter()
                .map(|substance| substance.molar_mass)
                .collect(),
            clearance,
            volume,
            bioavailability,
            passages,
            half_occupancy,
            turnover_half_life,
            absorption,
            fed,
            scatter,
            effects,
            carriers: ledger
                .vehicles
                .iter()
                .map(|vehicle| Carrier {
                    class: ledger.absorptions.place(&vehicle.absorption),
                    cargo: vehicle
                        .content
                        .iter()
                        .map(|content| Cargo {
                            substance: ledger.substances.place(&content.substance),
                            milligrams: content.milligrams.median(),
                            product: content.milligrams.log_deviation().unwrap_or(0.0),
                            serving: content.serving_deviation,
                        })
                        .collect(),
                })
                .collect(),
            reference_weight: ledger.reference.weight_kg,
            clearance_exponent,
            volume_exponent,
            pressor: Topology::new(species, edges.clone(), &[occupant])
                .with_pressor(caffeine, ledger.response.calibration.rates_per_hour),
            caffeine,
            calibration: ledger.response.calibration,
            plain: Topology::new(species, edges, &[occupant]),
            traced,
        }
    }

    /// What each coordinate stands for, in coordinate order.
    pub fn keys(&self) -> &[Key] {
        &self.keys
    }

    /// How each coordinate becomes its quantity, in coordinate order.
    pub fn laws(&self) -> &[Law] {
        &self.laws
    }

    pub fn effects(&self) -> &[Effect] {
        &self.effects
    }

    /// The ledger's vehicles, in ledger order.
    pub fn carriers(&self) -> &[Carrier] {
        &self.carriers
    }

    pub fn substances(&self) -> usize {
        self.molar_mass.len()
    }

    /// Grams per mole.
    pub fn molar_mass(&self, substance: usize) -> f64 {
        self.molar_mass[substance]
    }

    /// Micromoles in `milligrams` of a substance.
    pub fn micromoles(&self, substance: usize, milligrams: f64) -> f64 {
        1000.0 * milligrams / self.molar_mass[substance]
    }

    /// Milligrams in `micromoles` of a substance.
    pub fn milligrams(&self, substance: usize, micromoles: f64) -> f64 {
        micromoles * self.molar_mass[substance] / 1000.0
    }

    /// The topology a course runs on. A traced course carries a labelled
    /// shadow of every substance, at the substance's index plus
    /// [`Self::substances`].
    pub const fn topology(&self, traced: bool) -> &Topology {
        if traced { &self.traced } else { &self.plain }
    }

    /// # Panics
    ///
    /// Panics when `coordinates` is not one value per coordinate.
    pub fn population<R: Real>(&self, coordinates: &[R]) -> Population<R> {
        assert_eq!(
            coordinates.len(),
            self.laws.len(),
            "a population needs one value per coordinate"
        );
        let value = |quantity: Quantity| match quantity {
            Quantity::Fixed(value) => R::lift(value),
            Quantity::Free(index) => self.laws[index].value(coordinates[index]),
        };
        let values = |quantities: &[Quantity]| quantities.iter().map(|&q| value(q)).collect();
        let (sway, drift) = (value(self.scatter.sway), value(self.scatter.drift));
        let mut totals = vec![R::ZERO; self.substances()];
        for passage in &self.passages {
            totals[passage.source] += value(passage.weight);
        }
        Population {
            clearance: values(&self.clearance),
            volume: values(&self.volume),
            bioavailability: values(&self.bioavailability),
            share: self
                .passages
                .iter()
                .map(|passage| value(passage.weight) / totals[passage.source])
                .collect(),
            carriage: self
                .passages
                .iter()
                .map(|passage| value(passage.carriage))
                .collect(),
            half_occupancy: value(self.half_occupancy),
            turnover_half_life: value(self.turnover_half_life),
            absorption: values(&self.absorption),
            fed: value(self.fed),
            clearance_exponent: value(self.clearance_exponent),
            volume_exponent: value(self.volume_exponent),
            spread: Spreads {
                enzyme: sway * (R::ONE - drift).sqrt(),
                private: value(self.scatter.private),
                volume: value(self.scatter.volume),
                occasion: value(self.scatter.occasion),
                wander: sway * drift.sqrt(),
                cohort: value(self.scatter.cohort),
                build: value(self.scatter.build),
            },
            effect: self
                .effects
                .iter()
                .map(|effect| value(effect.quantity))
                .collect(),
        }
    }

    /// The course one body runs under one population. Episodes may open or
    /// close before it starts: the enzyme enters where they left it.
    ///
    /// # Panics
    ///
    /// Panics when an intake precedes the scenario's start.
    pub fn course<R: Real>(
        &self,
        population: &Population<R>,
        scenario: &Scenario<'_, R>,
    ) -> Course<R> {
        assert!(
            scenario
                .intakes
                .iter()
                .all(|intake| intake.at >= scenario.start),
            "no intake may precede the course"
        );
        let traced = scenario.intakes.iter().any(|intake| intake.labelled);
        let mut past: Vec<f64> = scenario
            .episodes
            .iter()
            .flat_map(|episode| [episode.from, episode.until])
            .filter(|bound| bound.is_finite())
            .collect();
        past.sort_by(f64::total_cmp);
        past.dedup();
        let mut bounds = past.split_off(past.partition_point(|&bound| bound < scenario.start));
        bounds.retain(|&bound| bound > scenario.start);
        // Between two bounds of its past the enzyme closes on its target
        // exponentially, at its turnover rate.
        let turnover = R::lift(LN_2) / population.turnover_half_life;
        let poise =
            |time: f64| self.gain(population, scenario.episodes, time)[Channel::Abundance as usize];
        let mut enzyme = poise(f64::NEG_INFINITY);
        for (index, &bound) in past.iter().enumerate() {
            let until = past.get(index + 1).copied().unwrap_or(scenario.start);
            let target = poise(bound);
            enzyme = target + (enzyme - target) * turnover.scale(bound - until).exp();
        }
        let mut regimes = Vec::with_capacity(bounds.len() + 1);
        let mut haste = Vec::with_capacity(bounds.len() + 1);
        for opening in iter::once(scenario.start).chain(bounds.iter().copied()) {
            let gain = self.gain(population, scenario.episodes, opening);
            haste.push(gain[Channel::Absorption as usize]);
            regimes.push(self.regime(population, scenario, &gain, traced));
        }
        let mut events: Vec<(f64, Event<R>)> = bounds
            .iter()
            .enumerate()
            .map(|(index, &bound)| (bound, Event::Regime(index + 1)))
            .collect();
        for intake in scenario.intakes {
            let species = if intake.labelled {
                intake.substance + self.substances()
            } else {
                intake.substance
            };
            match intake.entrance {
                Entrance::Oral {
                    class,
                    fed,
                    haste: occasion,
                } => {
                    let interval = bounds.partition_point(|&bound| bound <= intake.at);
                    let fasted = population.absorption[class] * haste[interval] * occasion;
                    events.push((
                        intake.at,
                        Event::Dose {
                            species,
                            amount: intake.micromoles
                                * population.bioavailability[intake.substance],
                            rate: if fed { fasted * population.fed } else { fasted },
                        },
                    ));
                }
                Entrance::Vein { over_h } if over_h > 0.0 => {
                    let rate = intake.micromoles.scale(over_h.recip());
                    events.push((intake.at, Event::Infusion { species, rate }));
                    events.push((
                        intake.at + over_h,
                        Event::Infusion {
                            species,
                            rate: R::ZERO,
                        },
                    ));
                }
                Entrance::Vein { .. } => events.push((
                    intake.at,
                    Event::Bolus {
                        species,
                        amount: intake.micromoles,
                    },
                )),
            }
        }
        events.sort_by(|(earlier, _), (later, _)| earlier.total_cmp(later));
        Course {
            start: scenario.start,
            enzyme,
            regimes,
            events,
        }
    }

    /// Per channel, the product of every effect the episodes hold at `time`.
    fn gain<R: Real>(
        &self,
        population: &Population<R>,
        episodes: &[Episode],
        time: f64,
    ) -> [R; CHANNELS] {
        let mut gain = [R::ONE; CHANNELS];
        for episode in episodes
            .iter()
            .filter(|episode| episode.from <= time && time < episode.until)
        {
            for (effect, multiplier) in self.effects.iter().zip(&population.effect) {
                if effect.factor == episode.factor && effect.level == episode.level {
                    let channel = effect.channel as usize;
                    gain[channel] = gain[channel] * multiplier.ln().scale(episode.share).exp();
                }
            }
        }
        gain
    }

    fn regime<R: Real>(
        &self,
        population: &Population<R>,
        scenario: &Scenario<'_, R>,
        gain: &[R; CHANNELS],
        traced: bool,
    ) -> Regime<R> {
        let size = (scenario.weight_kg / self.reference_weight).ln();
        let grown = |exponent: R| exponent.scale(size).exp();
        let (roomier, faster) = (
            grown(population.volume_exponent),
            grown(population.clearance_exponent),
        );
        let person = scenario.person;
        let mut volume: Vec<R> = population
            .volume
            .iter()
            .map(|&volume| volume * roomier * person.volume * gain[Channel::Volume as usize])
            .collect();
        let mut shared = Vec::with_capacity(self.passages.len());
        let mut private = Vec::with_capacity(self.passages.len());
        for (index, passage) in self.passages.iter().enumerate() {
            let flow = population.clearance[passage.source] * faster * population.share[index];
            let carriage = population.carriage[index];
            let channel = if passage.renal {
                Channel::Renal
            } else {
                Channel::Private
            };
            shared.push(flow * carriage * person.enzyme);
            private.push(flow * (R::ONE - carriage) * person.private * gain[channel as usize]);
        }
        if traced {
            volume.extend_from_within(..);
            shared.extend_from_within(..);
            private.extend_from_within(..);
        }
        Regime {
            volume,
            shared,
            private,
            occupancy: R::ONE / population.half_occupancy,
            turnover: R::lift(LN_2) / population.turnover_half_life,
            target: gain[Channel::Abundance as usize],
            catalysis: gain[Channel::Catalysis as usize],
            inactivation: R::ZERO,
        }
    }
}

#[cfg(test)]
mod tests;
