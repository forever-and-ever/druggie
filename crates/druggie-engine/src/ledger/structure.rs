//! The structural dossier: substances, routes, the shared enzyme, absorption
//! and size laws, and the variability the population carries.

use serde::Deserialize;

use super::{
    Source,
    name::{Entry, Name},
    prior::{Deviation, Exponent, Fraction, Positive},
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Structure {
    pub reference: Reference,
    pub enzyme: Enzyme,
    pub size: Size,
    pub variability: Variability,
    pub synthesis: Synthesis,
    pub fed: Modifier,
    pub substance: Vec<Substance>,
    pub route: Vec<Route>,
    pub absorption: Vec<Absorption>,
}

/// The adult every reference parameter describes.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub sex: Sex,
    pub age_years: f64,
    pub weight_kg: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Sex {
    Female,
    Male,
}

/// The one enzyme whose activity several routes share.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enzyme {
    pub name: String,
    /// One direct definition, shown beside the enzyme.
    pub glossary: String,
    /// The substance whose plasma concentration occupies the enzyme.
    pub occupant: Name<Substance>,
    /// Total plasma concentration of the occupant that halves shared flux,
    /// micromoles per litre.
    pub half_occupancy: Positive,
    /// Half-life with which activity approaches a changed target, hours.
    pub turnover_half_life: Positive,
    pub because: String,
    #[serde(default)]
    pub sources: Vec<Name<Source>>,
}

/// A measure of body size.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Descriptor {
    Weight,
}

/// A parameter scales as (descriptor ÷ reference descriptor) raised to `exponent`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Allometry {
    pub descriptor: Descriptor,
    pub exponent: Exponent,
    pub because: String,
    #[serde(default)]
    pub sources: Vec<Name<Source>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    pub clearance: Allometry,
    pub volume: Allometry,
}

/// Standard deviations of log parameters, and how one of them divides.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variability {
    /// Of shared-enzyme capacity on one occasion: what persists in a person
    /// and what drifts from one occasion to another, together.
    pub sway: Deviation,
    /// The share of the sway's variance that is one person's drift from
    /// occasion to occasion.
    pub drift: Fraction,
    /// Between people, in clearance the enzyme does not carry.
    pub private: Deviation,
    /// Between people, in apparent volume.
    pub volume: Deviation,
    /// Between intakes, in absorption rate.
    pub occasion: Deviation,
    /// Between the populations studies draw from, in clearance.
    pub cohort: Deviation,
    /// Between the populations studies draw from, in apparent volume.
    pub build: Deviation,
    pub because: String,
    #[serde(default)]
    pub sources: Vec<Name<Source>>,
}

/// What the evidence synthesis assumes beyond the model.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Synthesis {
    /// Standard deviation of the logarithm by which a printed statistic may
    /// miss the model beyond sampling error: assay calibration, protocol
    /// detail the ledger does not carry, and the model's own inadequacy.
    pub discord: Deviation,
}

/// A multiplier some condition applies to a rate.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modifier {
    pub multiplier: Positive,
    pub because: String,
    #[serde(default)]
    pub sources: Vec<Name<Source>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Substance {
    pub id: Name<Substance>,
    pub name: String,
    /// One direct definition, shown beside the substance.
    pub glossary: String,
    /// The short label instruments use.
    pub abbreviation: String,
    /// Grams per mole.
    pub molar_mass: f64,
    /// Total plasma clearance of the reference adult at low concentration,
    /// litres per hour.
    pub clearance: Positive,
    /// Apparent volume of the reference adult, litres.
    pub volume: Positive,
    /// Fraction of an oral dose reaching plasma unchanged.
    pub bioavailability: Fraction,
    /// Logit-scale standard deviation shared by this substance's route shares.
    pub share_spread: f64,
    pub because: String,
    #[serde(default)]
    pub sources: Vec<Name<Source>>,
}

impl Entry for Substance {
    const KIND: &'static str = "substance";

    fn name(&self) -> &Name<Self> {
        &self.id
    }
}

/// One way a substance leaves plasma.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub id: Name<Route>,
    pub name: String,
    /// One direct definition, shown beside the route.
    pub glossary: String,
    pub source: Name<Substance>,
    /// The modelled substance this route forms; absent when its product leaves
    /// the model.
    pub product: Option<Name<Substance>>,
    /// Prior median share of the source's reference clearance.
    pub share: f64,
    /// Fraction of this route's flux the shared enzyme carries.
    pub enzyme: Fraction,
    /// Whether the route is excretion of the unchanged substance in urine.
    #[serde(default)]
    pub renal: bool,
    pub because: String,
    #[serde(default)]
    pub sources: Vec<Name<Source>>,
}

impl Entry for Route {
    const KIND: &'static str = "route";

    fn name(&self) -> &Name<Self> {
        &self.id
    }
}

/// A class of oral input with its own first-order absorption rate.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Absorption {
    pub id: Name<Absorption>,
    pub name: String,
    /// Fasted absorption rate constant, per hour.
    pub rate: Positive,
    pub because: String,
    #[serde(default)]
    pub sources: Vec<Name<Source>>,
}

impl Entry for Absorption {
    const KIND: &'static str = "absorption class";

    fn name(&self) -> &Name<Self> {
        &self.id
    }
}
