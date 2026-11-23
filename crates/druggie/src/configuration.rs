//! What the user sets about the instrument, as against the subject.

use brass_poolrooms::chrome::FontScale;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Configuration {
    pub font_scale: FontScale,
    pub living_water: bool,
    /// Hours of the past the Scope shows.
    pub hours_back: f64,
    /// Hours of the future the Scope shows.
    pub hours_ahead: f64,
}

impl Default for Configuration {
    fn default() -> Self {
        Self {
            font_scale: FontScale::Standard,
            living_water: true,
            hours_back: 12.0,
            hours_ahead: 24.0,
        }
    }
}

pub const BACK: std::ops::RangeInclusive<f64> = 1.0..=96.0;
pub const AHEAD: std::ops::RangeInclusive<f64> = 1.0..=96.0;

impl eternalist_apps::configuration::Configuration for Configuration {
    fn validate(&self) -> Result<(), String> {
        if BACK.contains(&self.hours_back) && AHEAD.contains(&self.hours_ahead) {
            Ok(())
        } else {
            Err("hours_back and hours_ahead must each lie between 1 and 96".to_owned())
        }
    }
}
