use super::*;
use crate::scalar::{Dual, Lanes};
use proptest::prelude::*;

const TIGHT: Stepping = Stepping::Adaptive {
    relative: 1e-10,
    absolute: 1e-10,
    longest: 4.0,
    most: u32::MAX,
};

fn regime<R: Real>(volume: &[f64], shared: &[f64], private: &[f64]) -> Regime<R> {
    let lift = |values: &[f64]| values.iter().copied().map(R::lift).collect();
    Regime {
        volume: lift(volume),
        shared: lift(shared),
        private: lift(private),
        occupancy: R::ZERO,
        turnover: R::lift(0.018),
        target: R::ONE,
        catalysis: R::ONE,
        inactivation: R::ZERO,
    }
}

fn hourly(hours: u32) -> Vec<f64> {
    (0..=hours * 4).map(|tick| f64::from(tick) / 4.0).collect()
}

fn trace<R: Real>(
    topology: &Topology,
    course: &Course<R>,
    grid: &[f64],
    stepping: Stepping,
) -> Vec<Vec<R>> {
    let mut states = Vec::new();
    integrate(topology, course, grid, stepping, |_, state| {
        states.push(state.to_vec());
    });
    assert_eq!(states.len(), grid.len());
    states
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} differs from {expected} by more than {tolerance}"
    );
}

/// A body seated at its settled load under a steady inflow of the same mean
/// stays where it was seated, with the enzyme well crowded.
#[test]
fn a_settled_body_under_its_mean_inflow_stays_put() {
    let topology = Topology::new(
        2,
        vec![
            Edge {
                source: 0,
                product: Some(1),
            },
            Edge {
                source: 0,
                product: None,
            },
            Edge {
                source: 1,
                product: None,
            },
        ],
        &[0],
    );
    let mut regime = regime::<f64>(&[42.0, 50.0], &[6.0, 0.0, 3.0], &[0.4, 1.1, 2.0]);
    regime.occupancy = 0.15;
    let inflow = [40.0, 5.0];
    let load = settled_load(&topology, &regime, 1.0, &inflow);
    assert!(
        regime.occupancy * load[0] / 42.0 > 0.5,
        "the enzyme must be crowded for the case to test anything"
    );
    let seated = load
        .iter()
        .enumerate()
        .map(|(species, &amount)| (0.0, Event::Bolus { species, amount }));
    let fed = inflow
        .iter()
        .enumerate()
        .map(|(species, &rate)| (0.0, Event::Infusion { species, rate }));
    let course = Course {
        enzyme: 1.0,
        start: 0.0,
        regimes: vec![regime],
        events: seated.chain(fed).collect(),
    };
    for state in trace(&topology, &course, &hourly(48), TIGHT) {
        for (held, settled) in state.iter().zip(&load) {
            close(*held, *settled, 1e-6 * settled);
        }
    }
}

/// At a step in plasma caffeine the two links have independent analytic
/// solutions. This checks their order, units and the published MAP transform.
#[test]
fn a_step_in_plasma_separates_the_acute_effect_from_tolerance() -> Result<(), crate::ledger::Fault>
{
    let ledger = crate::ledger::Ledger::embedded()?;
    let fit = ledger.response.calibration;
    let topology = Topology::new(1, vec![], &[]).with_pressor(0, fit.rates_per_hour);
    let volume = 40.0;
    let mg_per_umol =
        ledger.substances[ledger.substances.place(&ledger.response.driver)].molar_mass / 1000.0;
    let course = Course {
        start: 0.0,
        enzyme: 1.0,
        regimes: vec![regime(&[volume], &[], &[])],
        events: vec![(
            0.0,
            Event::Bolus {
                species: 0,
                amount: 3.0 * volume / mg_per_umol,
            },
        )],
    };
    let grid = [0.0_f64, 0.5, 1.0, 24.0];
    for (t, state) in grid
        .into_iter()
        .zip(trace(&topology, &course, &grid, TIGHT))
    {
        let [effect, tolerance] = topology
            .pressure_slots()
            .map(|slot| state[slot] * mg_per_umol);
        let want = 20.60 * 3.0 * (1.0 - (-1.73 * t).exp())
            / (1.0 + 3.0 * (1.0 - (-0.72 * t).exp()) / 0.24);
        close(fit.change(effect, tolerance), want, 1e-8);
    }
    Ok(())
}

/// Depot to parent to metabolite with first-order steps has a closed form.
/// The second dose arrives after the first depot is spent, so the course also
/// crosses a depot retirement.
#[test]
fn an_absorbed_parent_and_its_metabolite_follow_the_triexponential_chain() {
    let topology = Topology::new(
        2,
        vec![
            Edge {
                source: 0,
                product: Some(1),
            },
            Edge {
                source: 0,
                product: None,
            },
            Edge {
                source: 1,
                product: None,
            },
        ],
        &[0],
    );
    let (parent_volume, metabolite_volume) = (42.0, 50.0);
    let (formed, other, removed) = (5.0, 1.2, 7.5);
    let absorption = 3.1;
    let doses = [(0.0, 515.0), (30.0, 260.0)];
    let course = Course {
        enzyme: 1.0,
        start: 0.0,
        regimes: vec![regime::<f64>(
            &[parent_volume, metabolite_volume],
            &[0.0; 3],
            &[formed, other, removed],
        )],
        events: doses
            .iter()
            .map(|&(time, amount)| {
                (
                    time,
                    Event::Dose {
                        species: 0,
                        amount,
                        rate: absorption,
                    },
                )
            })
            .collect(),
    };
    let grid = hourly(72);
    let states = trace(&topology, &course, &grid, TIGHT);
    let parent_rate = (formed + other) / parent_volume;
    let forming = formed / parent_volume;
    let metabolite_rate = removed / metabolite_volume;
    for (time, state) in grid.iter().zip(&states) {
        let mut parent = 0.0;
        let mut metabolite = 0.0;
        for &(given, amount) in &doses {
            let age = time - given;
            if age < 0.0 {
                continue;
            }
            let (a, p, m) = (absorption, parent_rate, metabolite_rate);
            parent += amount * a / (a - p) * ((-p * age).exp() - (-a * age).exp());
            metabolite += amount
                * a
                * forming
                * ((-a * age).exp() / ((p - a) * (m - a))
                    + (-p * age).exp() / ((a - p) * (m - p))
                    + (-m * age).exp() / ((a - m) * (p - m)));
        }
        close(state[0], parent, 1e-6);
        close(state[1], metabolite, 1e-6);
        let given: f64 = doses
            .iter()
            .filter(|&&(at, _)| at <= *time)
            .map(|&(_, amount)| amount)
            .sum();
        let enzyme = topology.enzyme();
        let held: f64 = state[..enzyme].iter().chain(&state[enzyme + 1..]).sum();
        close(held, given, 1e-6);
    }
}

/// With every flux carried by an occupied enzyme, the concentration after a
/// bolus satisfies (C₀ − C)/K + ln(C₀/C) = (CL/V)·t.
#[test]
fn occupancy_slows_clearance_as_the_integrated_saturable_law_requires() {
    let topology = Topology::new(
        1,
        vec![Edge {
            source: 0,
            product: None,
        }],
        &[0],
    );
    let (volume, clearance, half_occupancy) = (40.0, 6.0, 55.0_f64);
    let initial = 4000.0;
    let course = Course {
        enzyme: 1.0,
        start: 0.0,
        regimes: vec![Regime {
            occupancy: half_occupancy.recip(),
            ..regime::<f64>(&[volume], &[clearance], &[0.0])
        }],
        events: vec![(
            0.0,
            Event::Bolus {
                species: 0,
                amount: initial,
            },
        )],
    };
    let grid = hourly(48);
    for (time, state) in grid.iter().zip(trace(&topology, &course, &grid, TIGHT)) {
        let (start, now) = (initial / volume, state[0] / volume);
        close(
            (start - now) / half_occupancy + (start / now).ln(),
            clearance / volume * time,
            1e-7,
        );
    }
}

/// A new target and an inactivator move the enzyme exponentially, at the sum
/// of turnover and inactivation, toward the level where synthesis balances loss.
#[test]
fn the_enzyme_relaxes_to_its_new_poise_at_the_combined_loss_rate() {
    let topology = Topology::new(1, Vec::new(), &[0]);
    let rested = regime::<f64>(&[1.0], &[], &[]);
    let driven = Regime {
        target: 2.3,
        inactivation: 0.05,
        ..rested.clone()
    };
    let (turnover, loss) = (0.018, 0.018 + 0.05);
    let course = Course {
        enzyme: 1.0,
        start: -10.0,
        regimes: vec![rested, driven],
        events: vec![(0.0, Event::Regime(1))],
    };
    let grid: Vec<f64> = (-10..200).map(f64::from).collect();
    for (time, state) in grid.iter().zip(trace(&topology, &course, &grid, TIGHT)) {
        let poise = turnover * 2.3 / loss;
        let expected = if *time <= 0.0 {
            1.0
        } else {
            poise + (1.0 - poise) * (-loss * time).exp()
        };
        close(state[topology.enzyme()], expected, 1e-8);
    }
}

fn saturable<R: Real>(clearance: R, half_occupancy: R, amount: R) -> (Topology, Course<R>) {
    let topology = Topology::new(
        2,
        vec![
            Edge {
                source: 0,
                product: Some(1),
            },
            Edge {
                source: 1,
                product: None,
            },
        ],
        &[0],
    );
    let course = Course {
        enzyme: R::ONE,
        start: 0.0,
        regimes: vec![Regime {
            shared: vec![clearance, R::lift(1.5)],
            occupancy: R::ONE / half_occupancy,
            ..regime(&[38.0, 44.0], &[0.0, 0.0], &[0.4, 2.0])
        }],
        events: vec![
            (
                0.0,
                Event::Dose {
                    species: 0,
                    amount,
                    rate: R::lift(2.4),
                },
            ),
            (
                5.0,
                Event::Dose {
                    species: 0,
                    amount: amount.scale(0.5),
                    rate: R::lift(1.1),
                },
            ),
        ],
    };
    (topology, course)
}

/// The same code differentiates itself: under fixed stepping the result is a
/// smooth function of every coefficient, and `Dual` must carry its gradient.
#[test]
fn dual_slopes_equal_finite_differences_of_the_scalar_model() {
    let point = [5.5, 60.0, 900.0];
    let grid = [2.0, 9.0, 26.0];
    let stepping = Stepping::Fixed(0.05);
    let run = |[clearance, half_occupancy, amount]: [f64; 3]| {
        let (topology, course) = saturable(clearance, half_occupancy, amount);
        trace(&topology, &course, &grid, stepping)
    };
    let (topology, course) = saturable(
        Dual::<3>::variable(point[0], 0),
        Dual::variable(point[1], 1),
        Dual::variable(point[2], 2),
    );
    let dual = trace(&topology, &course, &grid, stepping);
    for direction in 0..3 {
        let nudge = point[direction] * 1e-5;
        let (mut above, mut below) = (point, point);
        above[direction] += nudge;
        below[direction] -= nudge;
        let (above, below) = (run(above), run(below));
        for sample in 0..grid.len() {
            for species in 0..2 {
                let slope = (above[sample][species] - below[sample][species]) / (2.0 * nudge);
                let carried = dual[sample][species].slope[direction];
                close(carried, slope, 1e-6 * (1.0 + slope.abs()));
            }
        }
    }
}

/// Lanes are independent people: each must reproduce its own scalar course.
#[test]
fn each_lane_reproduces_its_scalar_course() {
    let people = [
        [5.5, 60.0, 900.0],
        [2.0, 15.0, 400.0],
        [9.0, 300.0, 1200.0],
        [4.0, 45.0, 50.0],
    ];
    let grid = hourly(30);
    let stepping = Stepping::Fixed(0.1);
    let column = |index: usize| Lanes(people.map(|person| person[index]));
    let (topology, course) = saturable(column(0), column(1), column(2));
    let together = trace(&topology, &course, &grid, stepping);
    for (lane, [clearance, half_occupancy, amount]) in people.into_iter().enumerate() {
        let (topology, course) = saturable(clearance, half_occupancy, amount);
        let alone = trace(&topology, &course, &grid, stepping);
        for (joint, single) in together.iter().zip(&alone) {
            for (joint, single) in joint.iter().zip(single) {
                close(joint.0[lane], *single, 1e-12 * (1.0 + single.abs()));
            }
        }
    }
}

/// Between step ends the state is read from a quartic. Halving the step must
/// shrink its error about thirty-twofold; a cubic would manage sixteen.
#[test]
fn readings_between_steps_converge_at_fifth_order() {
    let topology = Topology::new(
        1,
        vec![Edge {
            source: 0,
            product: None,
        }],
        &[0],
    );
    let course = Course {
        enzyme: 1.0,
        start: 0.0,
        regimes: vec![regime::<f64>(&[1.0], &[0.0], &[1.0])],
        events: vec![(
            0.0,
            Event::Bolus {
                species: 0,
                amount: 1.0,
            },
        )],
    };
    let grid: Vec<f64> = (1..160).map(|tick| f64::from(tick) / 40.0).collect();
    let worst = |step: f64| {
        grid.iter()
            .zip(trace(&topology, &course, &grid, Stepping::Fixed(step)))
            .map(|(time, state)| (state[0] - (-time).exp()).abs())
            .fold(0.0, f64::max)
    };
    let ratio = worst(1.0) / worst(0.5);
    assert!(ratio > 24.0, "error ratio {ratio}");
}

fn coefficient() -> impl Strategy<Value = f64> {
    0.05..20.0_f64
}

proptest! {
    /// Whatever the network and the regimen, matter is conserved and no
    /// amount turns negative.
    #[test]
    fn every_course_conserves_moles_and_stays_nonnegative(
        edges in prop::collection::vec((0..3_usize, prop::option::of(0..3_usize)), 1..7),
        volumes in prop::array::uniform3(5.0..80.0_f64),
        clearances in prop::collection::vec((coefficient(), coefficient()), 7),
        half_occupancy in 5.0..500.0_f64,
        inputs in prop::collection::vec(
            (0.0..40.0_f64, 0..3_usize, 1.0..2000.0_f64, 0.3..8.0_f64, any::<bool>()),
            1..9,
        ),
    ) {
        let routes: Vec<Edge> = edges
            .into_iter()
            .filter(|&(source, product)| product != Some(source))
            .map(|(source, product)| Edge { source, product })
            .collect();
        let (shared, private): (Vec<f64>, Vec<f64>) =
            clearances.into_iter().take(routes.len()).unzip();
        let topology = Topology::new(3, routes, &[0]);
        let mut events: Vec<(f64, Event<f64>)> = inputs
            .iter()
            .map(|&(time, species, amount, rate, oral)| {
                let event = if oral {
                    Event::Dose { species, amount, rate }
                } else {
                    Event::Bolus { species, amount }
                };
                (time, event)
            })
            .collect();
        events.sort_by(|left, right| left.0.total_cmp(&right.0));
        let given: f64 = inputs.iter().map(|input| input.2).sum();
        let course = Course {
            enzyme: 1.0,
            start: 0.0,
            regimes: vec![Regime {
                occupancy: half_occupancy.recip(),
                ..regime(&volumes, &shared, &private)
            }],
            events,
        };
        let stepping = Stepping::Adaptive { relative: 1e-7, absolute: 1e-7, longest: 2.0, most: u32::MAX };
        let states = trace(&topology, &course, &[45.0, 90.0], stepping);
        for state in states {
            let enzyme = topology.enzyme();
            let held: f64 = state[..enzyme].iter().chain(&state[enzyme + 1..]).sum();
            prop_assert!((held - given).abs() <= 1e-4 * given);
            prop_assert!(state.iter().all(|&amount| amount >= -1e-6));
        }
    }
}
