use super::{Case, Draught, Raw, Reading, Streams, simulate};
use crate::{
    ledger::{Fault, Ledger},
    model::Model,
    posterior::Posterior,
};

/// The keyed noise law: a rerun reproduces every Twin exactly, and a draught
/// added later leaves every earlier reading where it was, to the integrator's
/// tolerance, while raising what follows it.
#[test]
fn an_added_draught_moves_nothing_before_it_and_no_other_noise() -> Result<(), Fault> {
    let ledger = Ledger::embedded()?;
    let model = Model::compile(&ledger);
    let posterior = Posterior::prior(ledger.seal, &model, 64, 7);
    let first = Draught {
        key: 1,
        at: 0.0,
        vehicle: 0,
        servings: 1.0,
        fed: false,
    };
    let alone = Case {
        start: 0.0,
        weight_kg: 70.0,
        episodes: Vec::new(),
        draughts: vec![first],
        grid: (0..=24).map(|half| f64::from(half) * 0.5).collect(),
        cycle_h: None,
    };
    let mut joined = alone.clone();
    joined.draughts.push(Draught {
        key: 2,
        at: 6.0,
        ..first
    });
    let twins = 30;
    let before = simulate(&model, &posterior, &alone, twins, Streams::BASE);
    let again = simulate(&model, &posterior, &alone, twins, Streams::BASE);
    let after = simulate(&model, &posterior, &joined, twins, Streams::BASE);
    for twin in 0..twins {
        for (time, hour) in alone.grid.iter().enumerate() {
            let read = |raw: &Raw| raw.at(Reading::Amount, twin, time, 0);
            assert_eq!(read(&before).to_bits(), read(&again).to_bits());
            if *hour <= 6.0 {
                assert!(
                    (read(&before) - read(&after)).abs() <= 1e-3 * (1.0 + read(&before)),
                    "twin {twin} at {hour} h: {} against {}",
                    read(&before),
                    read(&after)
                );
            } else {
                assert!(read(&after) > read(&before), "twin {twin} at {hour} h");
            }
        }
    }
    Ok(())
}
