use std::error::Error;

use super::Posterior;
use crate::{ledger::Ledger, model::Model};

/// The gate on staleness: the posterior this build carries was forged from
/// the ledger this build carries, and survives its own encoding.
#[test]
fn the_embedded_posterior_was_forged_from_the_embedded_ledger() -> Result<(), Box<dyn Error>> {
    let ledger = Ledger::embedded()?;
    let posterior = Posterior::embedded(ledger.seal, &Model::compile(&ledger))?;
    assert_eq!(Posterior::decode(&posterior.encode())?, posterior);
    Ok(())
}
