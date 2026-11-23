use super::{Entrance, Intake, Model, Person, Scenario};
use crate::{
    kinetics::{Stepping, integrate},
    ledger::{Fault, Ledger},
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
            Stepping::Adaptive {
                relative: 1e-10,
                absolute: 1e-12,
                longest: 50.0,
                most: u32::MAX,
            },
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
