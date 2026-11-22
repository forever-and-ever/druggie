//! Vehicles: the things a subject ingests, and what they carry.

use serde::Deserialize;

use super::{
    Source,
    name::{Entry, Name},
    prior::Positive,
    structure::{Absorption, Substance},
};

/// Something ingested that carries one or more substances.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vehicle {
    pub id: Name<Vehicle>,
    pub name: String,
    pub absorption: Name<Absorption>,
    pub serving: Serving,
    pub content: Vec<Content>,
    pub because: String,
    #[serde(default)]
    pub sources: Vec<Name<Source>>,
}

impl Entry for Vehicle {
    const KIND: &'static str = "vehicle";

    fn name(&self) -> &Name<Self> {
        &self.id
    }
}

/// How an intake of this vehicle is counted.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Serving {
    /// What one unit is called: a cup, a shot, a tablet, a milligram.
    pub noun: String,
    /// The count an entry starts from.
    pub usual: f64,
    /// The smallest sensible change of count.
    pub step: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub substance: Name<Substance>,
    /// Milligrams per serving, across products of this kind.
    pub milligrams: Positive,
    /// Standard deviation of the logarithm between servings of one product.
    #[serde(default)]
    pub serving_deviation: f64,
}
