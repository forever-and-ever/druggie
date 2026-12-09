//! The flux law and its integration.
//!
//! Units are fixed: hours, micromoles, litres. Amounts are molar because a
//! demethylation conserves moles, not milligrams.
//!
//! The state is `[amount per substance.., enzyme, cleared, exposure per
//! substance.., optional pressor links, depot..]`. A depot is the unabsorbed remainder of one dose of
//! one substance; `cleared` sums every flux that leaves the modelled
//! substances, so the total of amounts, depots and `cleared` changes only by
//! dosing. An exposure is the time integral of one substance's concentration,
//! carried only by a gauged topology.

use crate::scalar::Real;

/// Which substances each route drains and feeds, and which substances occupy
/// the shared enzyme.
#[derive(Clone, Debug, PartialEq)]
pub struct Topology {
    species: usize,
    routes: Vec<Edge>,
    occupants: Vec<usize>,
    gauged: bool,
    pressor: Option<(usize, [f64; 2])>,
}

/// One route: a flux out of `source`, into `product` when the product is a
/// modelled substance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Edge {
    pub source: usize,
    pub product: Option<usize>,
}

impl Topology {
    /// # Panics
    ///
    /// Panics when a route or an occupant names a substance outside `species`.
    pub fn new(species: usize, routes: Vec<Edge>, occupants: &[usize]) -> Self {
        assert!(
            occupants.iter().all(|&occupant| occupant < species),
            "every occupant must be a modelled substance"
        );
        assert!(
            routes.iter().all(|edge| edge.source < species
                && edge.product.is_none_or(|product| product < species)),
            "every route must join modelled substances"
        );
        Self {
            species,
            routes,
            occupants: occupants.into(),
            gauged: false,
            pressor: None,
        }
    }

    /// The same topology, also integrating each substance's concentration.
    #[must_use]
    pub fn gauged(mut self) -> Self {
        self.gauged = true;
        self
    }

    /// Integrate two first-order links driven by plasma caffeine.
    pub(crate) const fn with_pressor(mut self, caffeine: usize, rates: [f64; 2]) -> Self {
        self.pressor = Some((caffeine, rates));
        self
    }
    pub(crate) const fn pressure_slots(&self) -> [usize; 2] {
        [self.fixed() - 2, self.fixed() - 1]
    }

    pub const fn species(&self) -> usize {
        self.species
    }

    pub fn routes(&self) -> &[Edge] {
        &self.routes
    }

    /// State index of the shared enzyme's activity.
    pub const fn enzyme(&self) -> usize {
        self.species
    }

    /// State index of the cumulative flux leaving the modelled substances.
    pub const fn cleared(&self) -> usize {
        self.species + 1
    }

    /// State index of the time integral of one substance's concentration,
    /// micromole hours per litre.
    ///
    /// # Panics
    ///
    /// Panics when the topology is not gauged.
    pub fn exposure(&self, substance: usize) -> usize {
        assert!(self.gauged, "only a gauged topology integrates exposure");
        self.species + 2 + substance
    }

    /// Number of states that precede the depots.
    pub const fn fixed(&self) -> usize {
        self.species
            + if self.gauged { 2 + self.species } else { 2 }
            + if self.pressor.is_some() { 2 } else { 0 }
    }
}

/// A view of a topology that keeps only the substances a question depends
/// on, and of any course over it.
#[derive(Clone, Debug, PartialEq)]
pub struct Lens {
    topology: Topology,
    /// Kept substances, ascending, by their index in the whole topology.
    species: Vec<usize>,
    /// Kept routes, ascending, by their index in the whole topology.
    routes: Vec<usize>,
}

impl Topology {
    /// The part of this topology that determines the `wanted` substances when
    /// only the `dosed` substances ever enter the body: the wanted, every
    /// occupant that can be present, and all they are formed from.
    pub fn focused(&self, wanted: &[usize], dosed: &[usize]) -> Lens {
        let mut present = vec![false; self.species];
        for &substance in dosed {
            present[substance] = true;
        }
        let mut kept = vec![false; self.species];
        for &substance in wanted {
            kept[substance] = true;
        }
        loop {
            let mut grew = false;
            for edge in &self.routes {
                if let Some(product) = edge.product {
                    if present[edge.source] && !present[product] {
                        present[product] = true;
                        grew = true;
                    }
                    if kept[product] && present[edge.source] && !kept[edge.source] {
                        kept[edge.source] = true;
                        grew = true;
                    }
                }
            }
            for &occupant in &self.occupants {
                if present[occupant] && !kept[occupant] {
                    kept[occupant] = true;
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        let species: Vec<usize> = (0..self.species)
            .filter(|&substance| kept[substance])
            .collect();
        let place = |substance: usize| species.iter().position(|&held| held == substance);
        let routes: Vec<usize> = (0..self.routes.len())
            .filter(|&route| kept[self.routes[route].source])
            .collect();
        let topology = Self {
            species: species.len(),
            routes: routes
                .iter()
                .filter_map(|&route| {
                    let edge = self.routes[route];
                    Some(Edge {
                        source: place(edge.source)?,
                        product: edge.product.and_then(place),
                    })
                })
                .collect(),
            occupants: self
                .occupants
                .iter()
                .filter_map(|&held| place(held))
                .collect(),
            gauged: self.gauged,
            pressor: self
                .pressor
                .and_then(|(driver, rates)| Some((place(driver)?, rates))),
        };
        Lens {
            topology,
            species,
            routes,
        }
    }
}

impl Lens {
    pub const fn topology(&self) -> &Topology {
        &self.topology
    }

    /// A kept substance's index in the focused topology.
    pub fn place(&self, substance: usize) -> Option<usize> {
        self.species.iter().position(|&held| held == substance)
    }

    /// The same course, over the focused topology.
    pub fn focus<R: Copy>(&self, course: &Course<R>) -> Course<R> {
        let regimes = course
            .regimes
            .iter()
            .map(|regime| Regime {
                volume: self
                    .species
                    .iter()
                    .map(|&held| regime.volume[held])
                    .collect(),
                shared: self
                    .routes
                    .iter()
                    .map(|&held| regime.shared[held])
                    .collect(),
                private: self
                    .routes
                    .iter()
                    .map(|&held| regime.private[held])
                    .collect(),
                ..*regime
            })
            .collect();
        let events = course
            .events
            .iter()
            .filter_map(|&(due, event)| {
                let event = match event {
                    Event::Dose {
                        species,
                        amount,
                        rate,
                    } => Event::Dose {
                        species: self.place(species)?,
                        amount,
                        rate,
                    },
                    Event::Bolus { species, amount } => Event::Bolus {
                        species: self.place(species)?,
                        amount,
                    },
                    Event::Infusion { species, rate } => Event::Infusion {
                        species: self.place(species)?,
                        rate,
                    },
                    Event::Regime(index) => Event::Regime(index),
                    Event::Pressor(links) => {
                        self.topology.pressor?;
                        Event::Pressor(links)
                    }
                };
                Some((due, event))
            })
            .collect();
        Course {
            start: course.start,
            enzyme: course.enzyme,
            regimes,
            events,
        }
    }
}

/// Coefficients held constant between events.
#[derive(Clone, Debug, PartialEq)]
pub struct Regime<R> {
    /// Apparent plasma-referenced volume per substance, litres.
    pub volume: Vec<R>,
    /// Per route, clearance carried by the shared enzyme at unit activity and
    /// no occupancy, litres per hour.
    pub shared: Vec<R>,
    /// Per route, clearance independent of the shared enzyme, litres per hour.
    pub private: Vec<R>,
    /// Reciprocal of the summed occupant concentration that halves shared
    /// flux, litres per micromole. Zero makes the kinetics linear.
    pub occupancy: R,
    /// Fractional turnover rate of the shared enzyme, per hour.
    pub turnover: R,
    /// Enzyme activity that synthesis alone would sustain.
    pub target: R,
    /// Multiplier on shared flux from reversible effects that track their
    /// cause without delay.
    pub catalysis: R,
    /// Rate at which the enzyme is destroyed beyond its turnover, per hour.
    pub inactivation: R,
}

/// A discontinuity in the inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event<R> {
    /// `amount` micromoles of `species` begin first-order absorption at `rate`
    /// per hour.
    Dose { species: usize, amount: R, rate: R },
    /// `amount` micromoles of `species` enter plasma at once.
    Bolus { species: usize, amount: R },
    /// `species` enters plasma at `rate` micromoles per hour until a later
    /// infusion of the same substance replaces that rate.
    Infusion { species: usize, rate: R },
    /// The coefficients become those of the indexed regime.
    Regime(usize),
    /// Initial effect and tolerance site concentrations, in micromoles per litre.
    Pressor([R; 2]),
}

/// Everything that happens to one body: its regimes and its dated events.
/// The body starts at `start` in regime zero, holding nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Course<R> {
    pub start: f64,
    /// Activity of the shared enzyme at `start`.
    pub enzyme: R,
    pub regimes: Vec<Regime<R>>,
    /// Ascending in time.
    pub events: Vec<(f64, Event<R>)>,
}

impl<R: Copy> Course<R> {
    /// The regime in force at `time`.
    pub fn regime_at(&self, time: f64) -> &Regime<R> {
        let index = self
            .events
            .iter()
            .take_while(|(due, _)| *due <= time)
            .filter_map(|(_, event)| match event {
                Event::Regime(index) => Some(*index),
                _ => None,
            })
            .last()
            .unwrap_or(0);
        &self.regimes[index]
    }
}

/// How step lengths are chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stepping {
    /// Embedded error control. Each step keeps every state's error estimate
    /// below `absolute + relative × magnitude`.
    Adaptive {
        relative: f64,
        absolute: f64,
        longest: f64,
        /// Steps, kept or discarded, after which a course too stiff to finish
        /// is abandoned: every later reading is not a number.
        most: u32,
    },
    /// Steps of at most this length whose boundaries depend only on the event
    /// times, making the result a smooth function of every coefficient.
    Fixed(f64),
}

/// Work one integration cost.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Effort {
    pub accepted: u32,
    pub rejected: u32,
    /// Whether the step allowance ran out before the grid did.
    pub abandoned: bool,
}

struct Depot<R> {
    species: usize,
    rate: R,
    born: f64,
}

/// A depot this many absorption time constants old is emptied into plasma.
const SPENT: f64 = 36.0;

// Dormand and Prince (1980), J Comput Appl Math 6:19, with the continuous
// extension of Hairer, Nørsett and Wanner, Solving Ordinary Differential
// Equations I, II.6.
const A: [[f64; 6]; 6] = [
    [1.0 / 5.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [3.0 / 40.0, 9.0 / 40.0, 0.0, 0.0, 0.0, 0.0],
    [44.0 / 45.0, -56.0 / 15.0, 32.0 / 9.0, 0.0, 0.0, 0.0],
    [
        19372.0 / 6561.0,
        -25360.0 / 2187.0,
        64448.0 / 6561.0,
        -212.0 / 729.0,
        0.0,
        0.0,
    ],
    [
        9017.0 / 3168.0,
        -355.0 / 33.0,
        46732.0 / 5247.0,
        49.0 / 176.0,
        -5103.0 / 18656.0,
        0.0,
    ],
    [
        35.0 / 384.0,
        0.0,
        500.0 / 1113.0,
        125.0 / 192.0,
        -2187.0 / 6784.0,
        11.0 / 84.0,
    ],
];
const ERROR: [f64; 7] = [
    71.0 / 57600.0,
    0.0,
    -71.0 / 16695.0,
    71.0 / 1920.0,
    -17253.0 / 339_200.0,
    22.0 / 525.0,
    -1.0 / 40.0,
];
const DENSE: [f64; 7] = [
    -12_715_105_075.0 / 11_282_082_432.0,
    0.0,
    87_487_479_700.0 / 32_700_410_799.0,
    -10_690_763_975.0 / 1_880_347_072.0,
    701_980_252_875.0 / 199_316_789_632.0,
    -1_453_857_185.0 / 822_651_844.0,
    69_997_945.0 / 29_380_423.0,
];

struct Body<'a, R> {
    topology: &'a Topology,
    regime: &'a Regime<R>,
    /// Reciprocal of each substance's volume under `regime`; the flux law
    /// multiplies by it many times a step.
    dilution: Vec<R>,
    infusion: Vec<R>,
    depots: Vec<Depot<R>>,
}

impl<'a, R: Real> Body<'a, R> {
    fn enter(&mut self, regime: &'a Regime<R>) {
        self.regime = regime;
        self.dilution.clear();
        self.dilution
            .extend(regime.volume.iter().map(|volume| R::ONE / *volume));
    }

    fn flux(&self, state: &[R], rate: &mut [R]) {
        let Topology {
            species,
            routes,
            occupants,
            gauged,
            pressor,
        } = self.topology;
        let regime = self.regime;
        let enzyme = self.topology.enzyme();
        rate.fill(R::ZERO);
        let concentration = |substance: usize| state[substance] * self.dilution[substance];
        let crowd = occupants
            .iter()
            .fold(R::ZERO, |crowd, &occupant| crowd + concentration(occupant));
        let activity = state[enzyme] * regime.catalysis / (R::ONE + regime.occupancy * crowd);
        let mut cleared = R::ZERO;
        for (route, edge) in routes.iter().enumerate() {
            let flux = (regime.shared[route] * activity + regime.private[route])
                * concentration(edge.source);
            rate[edge.source] -= flux;
            match edge.product {
                Some(product) => rate[product] += flux,
                None => cleared += flux,
            }
        }
        rate[enzyme] =
            regime.turnover * (regime.target - state[enzyme]) - regime.inactivation * state[enzyme];
        rate[self.topology.cleared()] = cleared;
        for (rate, infusion) in rate.iter_mut().zip(&self.infusion) {
            *rate += *infusion;
        }
        if let Some((driver, rates)) = *pressor {
            let plasma = concentration(driver);
            for (slot, speed) in self.topology.pressure_slots().into_iter().zip(rates) {
                rate[slot] = (plasma - state[slot]).scale(speed);
            }
        }
        if *gauged {
            for substance in 0..*species {
                rate[species + 2 + substance] = concentration(substance);
            }
        }
        for (depot, slot) in self.depots.iter().zip(self.topology.fixed()..) {
            let absorbed = depot.rate * state[slot];
            rate[slot] = -absorbed;
            rate[depot.species] += absorbed;
        }
    }
}

/// The amount of each substance, micromoles, at which its elimination
/// balances a steady `inflow` of micromoles per hour, under `regime` with the
/// shared enzyme's activity at `enzyme`: the mean load of a body that has
/// long kept the same average intake.
///
/// The occupant's own balance fixes how crowded the enzyme is; the rest is
/// then linear along the routes.
///
/// # Panics
///
/// Panics when more than one substance occupies the enzyme, when a route
/// forms the occupant, or when a substance has no route out.
pub fn settled_load<R: Real>(
    topology: &Topology,
    regime: &Regime<R>,
    enzyme: R,
    inflow: &[R],
) -> Vec<R> {
    let Topology {
        species,
        routes,
        occupants,
        ..
    } = topology;
    assert!(
        occupants.len() <= 1
            && routes.iter().all(|edge| edge
                .product
                .is_none_or(|product| !occupants.contains(&product))),
        "a settled load needs at most one occupant, fed by inflow alone"
    );
    assert!(
        (0..*species).all(|substance| routes.iter().any(|edge| edge.source == substance)),
        "every substance must have a route out"
    );
    let capacity = enzyme * regime.catalysis;
    // The occupant's concentration c balances its inflow u against shared
    // clearance S, crowded by c itself, and private clearance P:
    // u = c (S a / (1 + q c) + P), the positive root of
    // P q c² + (S a + P − u q) c − u = 0.
    let crowd = occupants.first().map_or(R::ZERO, |&occupant| {
        let (shared, private) = routes
            .iter()
            .zip(regime.shared.iter().zip(&regime.private))
            .filter(|(edge, _)| edge.source == occupant)
            .fold((R::ZERO, R::ZERO), |(shared, private), (_, (s, p))| {
                (shared + *s, private + *p)
            });
        let (inflow, occupancy) = (inflow[occupant], regime.occupancy);
        let linear = shared * capacity + private - inflow * occupancy;
        (inflow + inflow)
            / (linear + (linear * linear + (private * occupancy * inflow).scale(4.0)).sqrt())
    });
    let activity = capacity / (R::ONE + regime.occupancy * crowd);
    // Given the activity each balance is linear; as many sweeps as there are
    // substances settle every one along an acyclic route graph.
    let mut load = vec![R::ZERO; *species];
    for _ in 0..*species {
        for substance in 0..*species {
            let (mut gained, mut cleared) = (inflow[substance], R::ZERO);
            for (route, edge) in routes.iter().enumerate() {
                let clearance = regime.shared[route] * activity + regime.private[route];
                if edge.source == substance {
                    cleared += clearance;
                }
                if edge.product == Some(substance) {
                    gained += clearance * load[edge.source] / regime.volume[edge.source];
                }
            }
            load[substance] = gained * regime.volume[substance] / cleared;
        }
    }
    load
}

/// Integrate `course` and report the state at each time of `grid`, which is
/// ascending and does not precede the course's start.
///
/// `emit` receives the grid index and the state, laid out as the module
/// describes; depots follow the fixed states in dosing order and their number
/// varies along the course.
///
/// # Panics
///
/// Panics when the grid precedes the course, when an event names a regime or
/// substance the course lacks, or when the step length collapses, which a
/// finite course cannot cause.
pub fn integrate<R: Real>(
    topology: &Topology,
    course: &Course<R>,
    grid: &[f64],
    stepping: Stepping,
    mut emit: impl FnMut(usize, &[R]),
) -> Effort {
    let Some(&end) = grid.last() else {
        return Effort::default();
    };
    assert!(
        grid[0] >= course.start,
        "the grid must not precede the course"
    );
    let fixed = topology.fixed();
    let mut body = Body {
        topology,
        regime: &course.regimes[0],
        dilution: Vec::new(),
        infusion: vec![R::ZERO; topology.species],
        depots: Vec::new(),
    };
    body.enter(&course.regimes[0]);
    let mut state = vec![R::ZERO; fixed];
    state[topology.enzyme()] = course.enzyme;
    let mut stage: [Vec<R>; 7] = std::array::from_fn(|_| vec![R::ZERO; fixed]);
    let mut probe = vec![R::ZERO; fixed];
    let mut next = vec![R::ZERO; fixed];
    let mut time = course.start;
    let mut events = course.events.iter().peekable();
    let mut wanted = 0;
    let mut effort = Effort::default();
    let mut step = match stepping {
        Stepping::Adaptive { longest, .. } => longest.min(1.0 / 64.0),
        Stepping::Fixed(length) => length,
    };
    let mut fresh = true;
    while wanted < grid.len() {
        while let Some(&&(due, event)) = events.peek()
            && due <= time
        {
            events.next();
            retire(&mut body, &mut state, time);
            match event {
                Event::Dose {
                    species,
                    amount,
                    rate,
                } => {
                    assert!(
                        species < topology.species,
                        "a dose names an unknown substance"
                    );
                    body.depots.push(Depot {
                        species,
                        rate,
                        born: time,
                    });
                    state.push(amount);
                }
                Event::Bolus { species, amount } => state[species] += amount,
                Event::Infusion { species, rate } => body.infusion[species] = rate,
                Event::Regime(regime) => body.enter(&course.regimes[regime]),
                Event::Pressor(links) => {
                    for (slot, value) in topology.pressure_slots().into_iter().zip(links) {
                        state[slot] = value;
                    }
                }
            }
            for buffer in stage.iter_mut().chain([&mut probe, &mut next]) {
                buffer.resize(state.len(), R::ZERO);
            }
            fresh = true;
        }
        while wanted < grid.len() && grid[wanted] <= time {
            emit(wanted, &state);
            wanted += 1;
        }
        if wanted == grid.len() {
            break;
        }
        if let Stepping::Adaptive { most, .. } = stepping
            && effort.accepted + effort.rejected >= most
        {
            effort.abandoned = true;
            state.fill(R::lift(f64::NAN));
            for index in wanted..grid.len() {
                emit(index, &state);
            }
            break;
        }
        let horizon = events.peek().map_or(end, |&&(due, _)| due.min(end));
        if fresh {
            body.flux(&state, &mut stage[0]);
            fresh = false;
        }
        let length = step.min(horizon - time);
        for index in 1..7 {
            for (slot, value) in probe.iter_mut().enumerate() {
                let mut sum = R::ZERO;
                for (weight, slope) in A[index - 1].iter().zip(&stage[..index]) {
                    sum += slope[slot].scale(*weight);
                }
                *value = state[slot] + sum.scale(length);
            }
            if index == 6 {
                next.copy_from_slice(&probe);
            }
            let (earlier, later) = stage.split_at_mut(index);
            let _ = earlier;
            body.flux(&probe, &mut later[0]);
        }
        if let Stepping::Adaptive {
            relative,
            absolute,
            longest,
            ..
        } = stepping
        {
            let excess = (0..state.len())
                .map(|slot| {
                    let mut error = R::ZERO;
                    for (weight, slope) in ERROR.iter().zip(&stage) {
                        error += slope[slot].scale(*weight);
                    }
                    let scale =
                        absolute + relative * state[slot].magnitude().max(next[slot].magnitude());
                    error.magnitude() * length / scale
                })
                .fold(0.0, f64::max);
            let growth = if excess > 0.0 {
                (0.9 * excess.powf(-0.2)).clamp(0.2, 5.0)
            } else {
                5.0
            };
            if excess > 1.0 {
                effort.rejected += 1;
                step = length * growth;
                assert!(time + step > time, "the step length collapsed at {time} h");
                continue;
            }
            step = (length * growth).min(longest);
        }
        effort.accepted += 1;
        let arrival = time + length;
        // A step that ends at the horizon lands on it exactly, so events and
        // the last grid time are met rather than approached.
        let landed = if horizon - arrival <= f64::EPSILON * horizon.abs() {
            horizon
        } else {
            arrival
        };
        while wanted < grid.len() && grid[wanted] < landed {
            let fraction = (grid[wanted] - time) / length;
            let complement = 1.0 - fraction;
            for (slot, value) in probe.iter_mut().enumerate() {
                let difference = next[slot] - state[slot];
                let bend = stage[0][slot].scale(length) - difference;
                let twist = difference - stage[6][slot].scale(length) - bend;
                let mut quartic = R::ZERO;
                for (weight, slope) in DENSE.iter().zip(&stage) {
                    quartic += slope[slot].scale(*weight);
                }
                let quartic = quartic.scale(length);
                *value = state[slot]
                    + (difference
                        + (bend + (twist + quartic.scale(complement)).scale(fraction))
                            .scale(complement))
                    .scale(fraction);
            }
            emit(wanted, &probe);
            wanted += 1;
        }
        time = landed;
        std::mem::swap(&mut state, &mut next);
        stage.swap(0, 6);
    }
    effort
}

/// Empty every spent depot into plasma, conserving its remainder.
fn retire<R: Real>(body: &mut Body<'_, R>, state: &mut Vec<R>, time: f64) {
    let fixed = body.topology.fixed();
    let mut slot = fixed;
    body.depots.retain(|depot| {
        let spent = depot.rate.span().0 * (time - depot.born) > SPENT;
        if spent {
            let remainder = state.remove(slot);
            state[depot.species] += remainder;
        } else {
            slot += 1;
        }
        !spent
    });
}

#[cfg(test)]
mod tests;
