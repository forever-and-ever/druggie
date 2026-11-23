//! Factors and their rulings: the census of everything that may move a
//! parameter, each adjudicated against the literature.

use serde::Deserialize;
use std::collections::BTreeMap;

use super::{
    Source,
    name::{Entry, Name},
    prior::Positive,
    structure::Sex,
};

/// Anything about a subject or their week that may move a model parameter.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Factor {
    pub id: Name<Factor>,
    pub name: String,
    pub class: Class,
    /// One direct definition, shown beside the Factor.
    pub glossary: String,
    /// The states a subject may hold; absence of the Factor is not a level.
    pub level: Vec<Level>,
    pub ruling: Vec<Ruling>,
    /// What the literature search covered and when it ran.
    pub searched: String,
}

impl Entry for Factor {
    const KIND: &'static str = "factor";

    fn name(&self) -> &Name<Self> {
        &self.id
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Fixed for the person: sex, genotype, ancestry.
    Trait,
    /// A disease or physiological state.
    Condition,
    /// Something the person does repeatedly.
    Habit,
    /// Another substance taken as a medicine. An Interaction.
    Medication,
    /// Food or drink that is not itself modelled.
    Diet,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub id: Name<Level>,
    pub name: String,
    /// The demographic that places a subject at this level without a
    /// declaration; a level without one is declared.
    pub implied: Option<Implication>,
}

impl Entry for Level {
    const KIND: &'static str = "level";

    fn name(&self) -> &Name<Self> {
        &self.id
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Implication {
    Sex(Sex),
    /// Age in years at or above the bound.
    AgeFrom(f64),
}

/// The ledger's judgment of one Factor's action through one channel.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ruling {
    pub on: Channel,
    pub verdict: Verdict,
    pub because: String,
    #[serde(default)]
    pub sources: Vec<Name<Source>>,
}

/// Where in the model a Factor acts.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// How much of the shared enzyme the body keeps: the level its activity
    /// settles at, reached through turnover.
    Abundance,
    /// How fast the shared enzyme works: its flux, at once and for as long
    /// as the Factor holds.
    Catalysis,
    /// Clearance the shared enzyme does not carry, other than renal.
    Private,
    /// Renal excretion of unchanged substance.
    Renal,
    /// Apparent volume.
    Volume,
    /// Absorption rate.
    Absorption,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Verdict {
    /// A multiplier per level, estimated from the cited evidence.
    Modelled {
        effect: BTreeMap<Name<Level>, Positive>,
    },
    /// Studied; any effect lies within `margin`-fold, which the ledger treats
    /// as immaterial.
    Null { margin: f64 },
    /// Studied, with conflicting or unusable results.
    Inconclusive,
    /// A known mechanism with no usable human magnitude.
    Unquantified,
    /// No study found by the stated search.
    Unstudied,
}
