//! The evidence ledger: the cited record of what the model is, what moves it,
//! what carries substances into a body, and what the literature printed.
//!
//! The ledger is authored as TOML under this crate's `ledger/` directory
//! and embedded whole. Nothing here estimates anything: priors and printed
//! statistics are read, cross-checked and handed on.

mod audit;
mod factor;
mod name;
mod prior;
mod structure;
mod study;
mod vehicle;

use serde::{Deserialize, de::DeserializeOwned};
use sha2::{Digest as _, Sha256};
use std::fmt::{self, Display, Formatter};

pub use factor::{Channel, Class, Factor, Implication, Level, Ruling, Verdict};
pub use name::{Entry, Name, Table};
pub use prior::{Deviation, Exponent, Fraction, Positive};
pub use structure::{
    Absorption, Allometry, Descriptor, Enzyme, Modifier, Reference, Route, Sex, Size, Substance,
    Synthesis, Variability,
};
pub use study::{
    Amount, AreaUnit, Arm, Basis, ClearanceUnit, ConcentrationUnit, Dosing, Entrance, Exposure,
    Finding, FractionUnit, Matrix, Measure, Protocol, RatioUnit, Repeat, Role, Source, Spread,
    Statistic, Study, TimeUnit, VolumeUnit,
};
pub use vehicle::{Content, Serving, Vehicle};

const LEAVES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/leaves.rs"));

const STRUCTURE: &str = "structure.toml";
const FACTORS: &str = "factors.toml";
const VEHICLES: &str = "vehicles.toml";
const SOURCES: &str = "sources.toml";
const ASSUMPTIONS: &str = "assumptions.toml";
const RESPONSE: &str = "response.toml";
const STUDIES: &str = "studies/";

/// Why a ledger cannot be used.
#[derive(Debug)]
pub enum Fault {
    /// A leaf is not the TOML its place in the ledger requires.
    Malformed {
        path: String,
        detail: String,
    },
    /// A leaf the ledger cannot do without is not there.
    Absent {
        path: &'static str,
    },
    /// A leaf sits where the ledger keeps nothing.
    Stray {
        path: String,
    },
    Duplicate {
        kind: &'static str,
        name: String,
    },
    Missing {
        kind: &'static str,
        name: String,
        referrer: String,
    },
    Invalid {
        subject: String,
        reason: String,
    },
}

impl Fault {
    pub(crate) fn invalid(subject: impl Display, reason: impl Into<String>) -> Self {
        Self::Invalid {
            subject: subject.to_string(),
            reason: reason.into(),
        }
    }
}

impl Display for Fault {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed { path, detail } => write!(formatter, "ledger leaf {path}: {detail}"),
            Self::Absent { path } => write!(formatter, "the ledger has no {path}"),
            Self::Stray { path } => write!(formatter, "the ledger keeps nothing at {path}"),
            Self::Duplicate { kind, name } => {
                write!(formatter, "the ledger names {kind} {name} twice")
            }
            Self::Missing {
                kind,
                name,
                referrer,
            } => write!(
                formatter,
                "{referrer} cites {kind} {name}, which the ledger lacks"
            ),
            Self::Invalid { subject, reason } => write!(formatter, "{subject}: {reason}"),
        }
    }
}

impl std::error::Error for Fault {}

/// Something the model takes to be true without the evidence deciding it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assumption {
    pub id: Name<Assumption>,
    pub title: String,
    pub domain: Domain,
    /// What is taken to be true.
    pub statement: String,
    /// What a reader should expect to be wrong where it fails.
    pub stake: String,
    #[serde(default)]
    pub sources: Vec<Name<Source>>,
}

impl Entry for Assumption {
    const KIND: &'static str = "assumption";

    fn name(&self) -> &Name<Self> {
        &self.id
    }
}

/// What an assumption is about.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Domain {
    /// What a body is taken to be.
    Physiology,
    /// How printed evidence is weighed.
    Inference,
    /// What the model declines to describe.
    Remit,
}

/// The revision of the kinetics, the model and the forge's likelihood. Raise
/// it with any change to them that changes what a posterior means: the seal
/// covers it, so every posterior forged before turns stale.
const SYNTHESIS: &[u8] = b"synthesis/4";

/// SHA-256 over what decides a posterior: the structure, the factors, the
/// studies, and the revision of the synthesis. A posterior forged under one
/// seal is void under another.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct Seal([u8; 32]);

impl Seal {
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    fn impress(leaves: &[(&str, &str)]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(SYNTHESIS);
        for (path, text) in leaves {
            if *path == STRUCTURE || *path == FACTORS || path.starts_with(STUDIES) {
                hasher.update((path.len() as u64).to_le_bytes());
                hasher.update(path.as_bytes());
                hasher.update((text.len() as u64).to_le_bytes());
                hasher.update(text.as_bytes());
            }
        }
        Self(hasher.finalize().into())
    }
}

impl Display for Seal {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}

impl fmt::Debug for Seal {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(formatter, "Seal({self})")
    }
}

/// The whole ledger, cross-checked.
#[derive(Debug)]
pub struct Ledger {
    pub reference: Reference,
    pub response: Response,
    pub enzyme: Enzyme,
    pub size: Size,
    pub variability: Variability,
    pub synthesis: Synthesis,
    pub fed: Modifier,
    pub substances: Table<Substance>,
    pub routes: Table<Route>,
    pub absorptions: Table<Absorption>,
    pub factors: Table<Factor>,
    pub vehicles: Table<Vehicle>,
    pub sources: Table<Source>,
    pub studies: Vec<Study>,
    pub assumptions: Table<Assumption>,
    pub seal: Seal,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Factors {
    #[serde(default)]
    factor: Vec<Factor>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Vehicles {
    #[serde(default)]
    vehicle: Vec<Vehicle>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sources {
    #[serde(default)]
    source: Vec<Source>,
}

/// Published response parameters, not part of the kinetics likelihood.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub driver: Name<Substance>,
    pub source: Name<Source>,
    pub at: String,
    pub quote: String,
    pub calibration: Calibration,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Calibration {
    pub rates_per_hour: [f64; 2],
    pub slope_mmhg_per_mg_l: f64,
    pub half_mg_l: f64,
}

impl Calibration {
    /// Change in mean arterial pressure (mmHg) from linked concentrations in mg/L.
    pub(crate) fn change(self, effect: f64, tolerance: f64) -> f64 {
        self.slope_mmhg_per_mg_l * effect / (1.0 + tolerance / self.half_mg_l)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assumptions {
    #[serde(default)]
    assumption: Vec<Assumption>,
}

impl Ledger {
    /// The ledger this build carries.
    pub fn embedded() -> Result<Self, Fault> {
        Self::read(LEAVES)
    }

    /// Reads a ledger from its leaves: each a path relative to the ledger
    /// root, with `/` separators, and that file's text.
    pub fn read(leaves: &[(&str, &str)]) -> Result<Self, Fault> {
        let structure: structure::Structure = required(leaves, STRUCTURE)?;
        let factors: Factors = required(leaves, FACTORS)?;
        let vehicles: Vehicles = required(leaves, VEHICLES)?;
        let sources: Sources = required(leaves, SOURCES)?;
        let assumptions: Assumptions = required(leaves, ASSUMPTIONS)?;
        let mut sources = sources.source;
        let mut studies = Vec::new();
        for &(path, text) in leaves {
            if let Some(stem) = path
                .strip_prefix(STUDIES)
                .and_then(|file| file.strip_suffix(".toml"))
            {
                let file: study::StudyFile = parse(path, text)?;
                if file.source.id.as_str() != stem {
                    return Err(Fault::invalid(
                        path,
                        format!("a study file is named for its source, {}", file.source.id),
                    ));
                }
                let (source, study) = file.part();
                sources.push(source);
                studies.push(study);
            } else if ![STRUCTURE, FACTORS, VEHICLES, SOURCES, ASSUMPTIONS, RESPONSE]
                .contains(&path)
            {
                return Err(Fault::Stray { path: path.into() });
            }
        }
        let ledger = Self {
            reference: structure.reference,
            response: required(leaves, RESPONSE)?,
            enzyme: structure.enzyme,
            size: structure.size,
            variability: structure.variability,
            synthesis: structure.synthesis,
            fed: structure.fed,
            substances: Table::gather(structure.substance)?,
            routes: Table::gather(structure.route)?,
            absorptions: Table::gather(structure.absorption)?,
            factors: Table::gather(factors.factor)?,
            vehicles: Table::gather(vehicles.vehicle)?,
            sources: Table::gather(sources)?,
            studies,
            assumptions: Table::gather(assumptions.assumption)?,
            seal: Seal::impress(leaves),
        };
        audit::audit(&ledger)?;
        Ok(ledger)
    }

    /// The routes that drain one substance, in ledger order.
    pub fn drains<'a>(&'a self, substance: &'a Name<Substance>) -> impl Iterator<Item = &'a Route> {
        self.routes
            .iter()
            .filter(move |route| route.source == *substance)
    }
}

fn required<T: DeserializeOwned>(leaves: &[(&str, &str)], path: &'static str) -> Result<T, Fault> {
    let (_, text) = leaves
        .iter()
        .find(|(leaf, _)| *leaf == path)
        .ok_or(Fault::Absent { path })?;
    parse(path, text)
}

fn parse<T: DeserializeOwned>(path: &str, text: &str) -> Result<T, Fault> {
    toml::from_str(text).map_err(|error| Fault::Malformed {
        path: path.into(),
        detail: error.to_string(),
    })
}

#[cfg(test)]
mod tests;
