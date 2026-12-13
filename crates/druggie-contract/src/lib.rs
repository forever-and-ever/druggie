//! Tester-independent names crossing Druggie's native UI boundary.

/// Reverse-DNS product identifier; the sole source of Druggie's platform identity.
pub const PRODUCT_IDENTIFIER: &str = "moe.eternalist.druggie";
/// Product display name.
pub const PRODUCT_NAME: &str = "Druggie";
/// Native UI contract revision.
pub const UI_FINGERPRINT: &str = "druggie.ui/2";

/// Native controls and painter-owned surfaces. Intake rows follow their
/// Casebook keys rather than their positions in the newest-first list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Intake(u64),
    WithFood,
    AddFactor,
    FactorSearch,
    Plot,
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Intake(key) => write!(f, "druggie.intake/{key}"),
            Self::WithFood => f.write_str("druggie.with-food"),
            Self::AddFactor => f.write_str("druggie.factor.add"),
            Self::FactorSearch => f.write_str("druggie.factor.search"),
            Self::Plot => f.write_str("druggie.scope.plot"),
        }
    }
}
