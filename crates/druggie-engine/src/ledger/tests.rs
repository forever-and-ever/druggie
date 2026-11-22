use super::{Fault, Ledger};

/// The gate on ledger content: every leaf parses, every citation resolves,
/// every number is admissible.
#[test]
fn the_embedded_ledger_is_sound() -> Result<(), Fault> {
    let ledger = Ledger::embedded()?;
    assert!(!ledger.substances.is_empty());
    Ok(())
}
