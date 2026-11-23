//! The Casebook: one subject's record, as the subject keeps it.
//!
//! It names ledger records by their identifiers. A name the ledger no longer
//! holds is a stray: it is reported and left out of the case, never silently
//! dropped from the record.

use std::{fs, path::Path};

use anyhow::{Context as _, Result};
use druggie_engine::{
    ensemble::{Case, Draught},
    ledger::{self, Implication, Ledger, Name},
    model::Episode,
};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};

/// Hours before the Scope's left edge from which intakes still count: long
/// enough for a blocked enzyme's half-life of days.
const MEMORY_H: f64 = 480.0;
/// Hours between readings of the Twins.
const STEP_H: f64 = 1.0 / 12.0;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sex {
    Female,
    Male,
}

impl From<ledger::Sex> for Sex {
    fn from(sex: ledger::Sex) -> Self {
        match sex {
            ledger::Sex::Female => Self::Female,
            ledger::Sex::Male => Self::Male,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    pub sex: Sex,
    /// Year of birth.
    pub born: i16,
    pub weight_kg: f64,
}

/// A Factor the subject holds at a level, from the start of `since` until
/// the start of `until`; an absent bound is unbounded.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Holding {
    pub factor: String,
    pub level: String,
    pub since: Option<Date>,
    pub until: Option<Date>,
}

/// Servings of one vehicle taken at one instant.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// What the intake's noise is keyed by; never reused.
    pub key: u64,
    pub at: Timestamp,
    pub vehicle: String,
    pub servings: f64,
    #[serde(default)]
    pub fed: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Casebook {
    /// The key the last intake took.
    #[serde(default)]
    minted: u64,
    pub subject: Subject,
    #[serde(default)]
    pub holding: Vec<Holding>,
    #[serde(default)]
    pub intake: Vec<Entry>,
}

/// The span of time a case is read over, in hours about an anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub anchor: Timestamp,
    pub back_h: f64,
    pub ahead_h: f64,
}

impl Window {
    /// Hours from the anchor to `instant`.
    pub fn hours(self, instant: Timestamp) -> f64 {
        instant.duration_since(self.anchor).as_secs_f64() / 3600.0
    }
}

impl Casebook {
    /// The record at `path`, or a fresh one for the ledger's reference adult.
    pub fn open(path: &Path, ledger: &Ledger, today: Date) -> Result<Self> {
        if !path.is_file() {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "an adult's age in years is far below 2^15"
            )]
            let age = ledger.reference.age_years.round() as i16;
            return Ok(Self {
                minted: 0,
                subject: Subject {
                    sex: ledger.reference.sex.into(),
                    born: today.year() - age,
                    weight_kg: ledger.reference.weight_kg,
                },
                holding: Vec::new(),
                intake: Vec::new(),
            });
        }
        let text = fs::read_to_string(path)
            .with_context(|| format!("read the casebook at {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parse the casebook at {}", path.display()))
    }

    /// Write the record to `path`, replacing it whole or not at all.
    pub fn inscribe(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).context("serialise the casebook")?;
        let scratch = path.with_extension("toml.partial");
        fs::write(&scratch, text)
            .with_context(|| format!("write the casebook beside {}", path.display()))?;
        fs::rename(&scratch, path)
            .with_context(|| format!("replace the casebook at {}", path.display()))
    }

    /// Log an intake and return its key.
    pub fn log(&mut self, at: Timestamp, vehicle: &str, servings: f64) -> u64 {
        self.minted += 1;
        self.intake.push(Entry {
            key: self.minted,
            at,
            vehicle: vehicle.to_owned(),
            servings,
            fed: false,
        });
        self.minted
    }

    /// Whole years the subject has lived by `today`, as closely as a birth
    /// year tells.
    pub fn age(&self, today: Date) -> f64 {
        f64::from(today.year() - self.subject.born)
    }

    /// The case the engine runs for `window`, and every stray name met.
    pub fn case(&self, ledger: &Ledger, window: Window, zone: &TimeZone) -> (Case, Vec<String>) {
        let mut strays = Vec::new();
        let midnight = |date: Date| {
            date.to_zoned_datetime(zone.clone())
                .map_or(f64::NAN, |zoned| window.hours(zoned.timestamp()))
        };
        let mut episodes = Vec::new();
        for holding in &self.holding {
            let Some(factor) = ledger.factors.position(&Name::new(&holding.factor)) else {
                strays.push(format!("factor {}", holding.factor));
                continue;
            };
            let Some(level) = ledger.factors[factor]
                .level
                .iter()
                .position(|level| level.id.as_str() == holding.level)
            else {
                strays.push(format!("level {} of {}", holding.level, holding.factor));
                continue;
            };
            let from = holding.since.map_or(f64::NEG_INFINITY, midnight);
            let until = holding.until.map_or(f64::INFINITY, midnight);
            if from.is_nan() || until.is_nan() {
                strays.push(format!("the dates of {}", holding.factor));
                continue;
            }
            episodes.push(Episode {
                factor,
                level,
                from,
                until,
                share: 1.0,
            });
        }
        let today = window.anchor.to_zoned_datetime(zone.clone()).date();
        let age = self.age(today);
        for (factor, entry) in ledger.factors.iter().enumerate() {
            for (level, held) in entry.level.iter().enumerate() {
                let implied = match held.implied {
                    Some(Implication::Sex(sex)) => Sex::from(sex) == self.subject.sex,
                    Some(Implication::AgeFrom(bound)) => age >= bound,
                    None => false,
                };
                if implied {
                    episodes.push(Episode {
                        factor,
                        level,
                        from: f64::NEG_INFINITY,
                        until: f64::INFINITY,
                        share: 1.0,
                    });
                }
            }
        }

        let left = -window.back_h;
        let mut draughts = Vec::new();
        for entry in &self.intake {
            let at = window.hours(entry.at);
            if at < left - MEMORY_H || at > window.ahead_h {
                continue;
            }
            let Some(vehicle) = ledger.vehicles.position(&Name::new(&entry.vehicle)) else {
                strays.push(format!("vehicle {}", entry.vehicle));
                continue;
            };
            draughts.push(Draught {
                key: entry.key,
                at,
                vehicle,
                servings: entry.servings,
                fed: entry.fed,
            });
        }
        let start = draughts
            .iter()
            .map(|draught| draught.at)
            .fold(left, f64::min);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a window of at most some hundred hours holds a few thousand readings"
        )]
        let readings = ((window.back_h + window.ahead_h) / STEP_H).round() as u32;
        let case = Case {
            start,
            weight_kg: self.subject.weight_kg,
            episodes,
            draughts,
            grid: (0..=readings)
                .map(|reading| left + f64::from(reading) * STEP_H)
                .collect(),
        };
        (case, strays)
    }
}
