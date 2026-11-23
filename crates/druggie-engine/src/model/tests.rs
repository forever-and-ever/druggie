use super::{Entrance, Episode, Intake, Model, Person, Scenario};
use crate::{
    kinetics::{Stepping, integrate},
    ledger::{Channel, Fault, Ledger},
};

const TIGHT: Stepping = Stepping::Adaptive {
    relative: 1e-10,
    absolute: 1e-12,
    longest: 50.0,
    most: u32::MAX,
};

/// The wiring from ledger to kinetics: a median reference adult clears an
/// intravenous dose at the ledger's clearance and forms each metabolite in
/// its route's share, and a labelled dose alone behaves as an unlabelled one.
#[test]
fn a_median_adult_clears_at_the_ledger_rate_and_forms_each_product_in_its_share()
-> Result<(), Fault> {
    let ledger = Ledger::embedded()?;
    let model = Model::compile(&ledger);
    let mut population = model.population(&vec![0.0; model.keys().len()]);
    population.half_occupancy = 1e12;
    let dose = 1000.0;
    for labelled in [false, true] {
        let intakes = [Intake {
            at: 0.0,
            substance: 0,
            labelled,
            micromoles: dose,
            entrance: Entrance::Vein { over_h: 0.5 },
        }];
        let scenario = Scenario {
            start: 0.0,
            weight_kg: ledger.reference.weight_kg,
            person: Person::MEDIAN,
            episodes: &[],
            intakes: &intakes,
        };
        let topology = model.topology(labelled).clone().gauged();
        let shadow = if labelled { model.substances() } else { 0 };
        let mut exposure = vec![0.0; model.substances()];
        integrate(
            &topology,
            &model.course(&population, &scenario),
            &[2000.0],
            TIGHT,
            |_, state| {
                for (substance, exposure) in exposure.iter_mut().enumerate() {
                    *exposure = state[topology.exposure(substance + shadow)];
                }
            },
        );
        for (index, route) in ledger.routes.iter().enumerate() {
            if ledger.substances.place(&route.source) != 0 {
                continue;
            }
            let Some(product) = &route.product else {
                continue;
            };
            let product = ledger.substances.place(product);
            let formed = exposure[product] * population.clearance[product] / dose;
            assert!(
                (formed - population.share[index]).abs() < 1e-7,
                "{} formed {formed}, share {}",
                route.id,
                population.share[index]
            );
        }
        let cleared = dose / exposure[0];
        assert!(
            (cleared / population.clearance[0] - 1.0).abs() < 1e-7,
            "clearance {cleared}"
        );
    }
    Ok(())
}

/// A course begun after Factors came and went starts with the enzyme where a
/// course run through that history leaves it.
#[test]
fn a_course_begun_late_inherits_the_enzyme_its_history_left() -> Result<(), Fault> {
    let ledger = Ledger::embedded()?;
    let model = Model::compile(&ledger);
    let population = model.population(&vec![0.3; model.keys().len()]);
    let Some(effect) = model
        .effects()
        .iter()
        .find(|effect| effect.channel == Channel::Abundance)
    else {
        unreachable!("the ledger models a Factor that moves how much enzyme there is")
    };
    let held = |from: f64, until: f64, share: f64| Episode {
        factor: effect.factor,
        level: effect.level,
        from,
        until,
        share,
    };
    let episodes = [held(-150.0, -40.0, 1.0), held(-10.0, f64::INFINITY, 0.4)];
    let scenario = |start: f64| Scenario {
        start,
        weight_kg: ledger.reference.weight_kg,
        person: Person::MEDIAN,
        episodes: &episodes,
        intakes: &[],
    };
    let topology = model.topology(false);
    let mut run = f64::NAN;
    integrate(
        topology,
        &model.course(&population, &scenario(-400.0)),
        &[0.0],
        TIGHT,
        |_, state| run = state[topology.enzyme()],
    );
    let inherited = model.course(&population, &scenario(0.0)).enzyme;
    assert!(
        (inherited - 1.0).abs() > 1e-3 && (run / inherited - 1.0).abs() < 1e-8,
        "run through {run}, inherited {inherited}"
    );
    Ok(())
}
