//! What the ledger asserts about a quantity before the evidence is weighed.

use serde::Deserialize;
use std::fmt::Display;

use super::Fault;

/// Standard normal quantile bounding the central 95 %.
const CENTRAL: f64 = 1.959_963_984_540_054;

/// A positive quantity: known exactly, or known to within a fold range.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
pub enum Positive {
    /// An identity or a conditioned input; no uncertainty is invented for it.
    Exactly { exactly: f64 },
    /// Log-normal with 95 % of its mass between `median / fold` and
    /// `median × fold`.
    Within { median: f64, fold: f64 },
}

impl Positive {
    /// The centre on the natural scale.
    pub const fn median(self) -> f64 {
        match self {
            Self::Exactly { exactly } => exactly,
            Self::Within { median, .. } => median,
        }
    }

    /// Standard deviation of the logarithm; `None` for an exact quantity.
    pub fn log_deviation(self) -> Option<f64> {
        match self {
            Self::Exactly { .. } => None,
            Self::Within { fold, .. } => Some(fold.ln() / CENTRAL),
        }
    }

    pub(super) fn check(self, subject: impl Display) -> Result<(), Fault> {
        match self {
            Self::Exactly { exactly } if exactly.is_finite() && exactly > 0.0 => Ok(()),
            Self::Within { median, fold }
                if median.is_finite() && median > 0.0 && fold.is_finite() && fold > 1.0 =>
            {
                Ok(())
            }
            _ => Err(Fault::invalid(
                subject,
                "needs a positive value, and a fold above one when uncertain",
            )),
        }
    }
}

/// A fraction of a whole: known exactly, or logit-normal about a median.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
pub enum Fraction {
    Exactly {
        exactly: f64,
    },
    /// Logit-normal with the given median and logit-scale standard deviation.
    About {
        median: f64,
        spread: f64,
    },
}

impl Fraction {
    pub const fn median(self) -> f64 {
        match self {
            Self::Exactly { exactly } => exactly,
            Self::About { median, .. } => median,
        }
    }

    /// Standard deviation of the logit; `None` for an exact fraction.
    pub const fn logit_deviation(self) -> Option<f64> {
        match self {
            Self::Exactly { .. } => None,
            Self::About { spread, .. } => Some(spread),
        }
    }

    pub(super) fn check(self, subject: impl Display) -> Result<(), Fault> {
        match self {
            Self::Exactly { exactly } if (0.0..=1.0).contains(&exactly) => Ok(()),
            Self::About { median, spread }
                if median > 0.0 && median < 1.0 && spread.is_finite() && spread > 0.0 =>
            {
                Ok(())
            }
            _ => Err(Fault::invalid(
                subject,
                "needs a fraction: exact within [0, 1], or a median inside (0, 1) with a positive spread",
            )),
        }
    }
}

/// The standard deviation of a logarithm: a variability no evidence can make
/// negative. Half-normal with the given scale.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Deviation {
    pub half_normal: f64,
}

impl Deviation {
    pub(super) fn check(self, subject: impl Display) -> Result<(), Fault> {
        if self.half_normal.is_finite() && self.half_normal > 0.0 {
            Ok(())
        } else {
            Err(Fault::invalid(
                subject,
                "needs a positive half-normal scale",
            ))
        }
    }
}

/// The power to which a size ratio is raised: fixed, or normal about a mean.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
pub enum Exponent {
    Exactly { exactly: f64 },
    Normal { mean: f64, sd: f64 },
}

impl Exponent {
    pub const fn mean(self) -> f64 {
        match self {
            Self::Exactly { exactly } => exactly,
            Self::Normal { mean, .. } => mean,
        }
    }

    /// Standard deviation; `None` for a fixed exponent.
    pub const fn deviation(self) -> Option<f64> {
        match self {
            Self::Exactly { .. } => None,
            Self::Normal { sd, .. } => Some(sd),
        }
    }

    pub(super) fn check(self, subject: impl Display) -> Result<(), Fault> {
        match self {
            Self::Exactly { exactly } if exactly.is_finite() => Ok(()),
            Self::Normal { mean, sd } if mean.is_finite() && sd.is_finite() && sd > 0.0 => Ok(()),
            _ => Err(Fault::invalid(
                subject,
                "needs a finite exponent, and a positive deviation when uncertain",
            )),
        }
    }
}
