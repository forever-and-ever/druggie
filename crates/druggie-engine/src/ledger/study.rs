//! Sources and the study-level evidence extracted from them.

use serde::Deserialize;

use super::{
    factor::{Factor, Level},
    name::{Entry, Name},
    structure::{Absorption, Substance},
};

/// One publication.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub id: Name<Source>,
    /// The full bibliographic reference.
    pub citation: String,
    pub year: u16,
    pub doi: Option<String>,
    pub pmid: Option<String>,
    pub basis: Basis,
    /// SHA-256 of the inspected artifact.
    pub artifact: Option<String>,
}

impl Entry for Source {
    const KIND: &'static str = "source";

    fn name(&self) -> &Name<Self> {
        &self.id
    }
}

/// How much of a source its reading inspected.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    FullText,
    Abstract,
    /// Known only through another source's account of it.
    Secondary,
}

/// A study file: the source, then what it reports.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StudyFile {
    pub source: Source,
    design: String,
    audit: String,
    #[serde(default)]
    arm: Vec<Arm>,
    #[serde(default)]
    protocol: Vec<Protocol>,
    #[serde(default)]
    finding: Vec<Finding>,
    #[serde(default)]
    note: String,
}

impl StudyFile {
    pub fn part(self) -> (Source, Study) {
        let study = Study {
            source: self.source.id.clone(),
            design: self.design,
            audit: self.audit,
            arm: self.arm,
            protocol: self.protocol,
            finding: self.finding,
            note: self.note,
        };
        (self.source, study)
    }
}

/// What one source reports: who was studied, what they were given, and the
/// statistics printed.
#[derive(Debug)]
pub struct Study {
    pub source: Name<Source>,
    pub design: String,
    /// Whose extraction this is and how it was checked.
    pub audit: String,
    pub arm: Vec<Arm>,
    pub protocol: Vec<Protocol>,
    pub finding: Vec<Finding>,
    pub note: String,
}

/// A group of people measured together.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arm {
    pub id: Name<Arm>,
    pub n: u32,
    pub female: Option<u32>,
    pub age_years: Option<Spread>,
    pub weight_kg: Option<Spread>,
    /// Factor states that belong to the people.
    #[serde(default)]
    pub exposure: Vec<Exposure>,
    pub description: String,
}

/// What a paper prints about one covariate of an arm.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Spread {
    pub mean: Option<f64>,
    pub sd: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// A share of an arm, or everyone under a protocol, holds a Factor at a level.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exposure {
    pub factor: Name<Factor>,
    pub level: Name<Level>,
    /// Fraction of the people so exposed.
    #[serde(default = "everyone")]
    pub share: f64,
}

const fn everyone() -> f64 {
    1.0
}

/// One condition under which an arm was dosed and sampled. Its origin, hour
/// zero, is the first dose unless a dose says otherwise.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Protocol {
    pub id: Name<Protocol>,
    pub arm: Name<Arm>,
    pub dose: Vec<Dosing>,
    pub matrix: Matrix,
    /// Factor states the protocol imposes on its arm.
    #[serde(default)]
    pub exposure: Vec<Exposure>,
    /// Hours of exposure to the protocol's Factors before the origin.
    #[serde(default)]
    pub lead_h: f64,
    /// Hours after the origin of the last sample; bounds the window a
    /// terminal half-life was read from.
    pub sampled_h: Option<f64>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dosing {
    pub substance: Name<Substance>,
    pub amount: Amount,
    pub by: Entrance,
    /// Hours after the protocol's origin at which the first dose is given.
    #[serde(default)]
    pub at_h: f64,
    /// Further doses: how many in all, and the hours between them.
    pub repeat: Option<Repeat>,
    /// Whether the dose is isotopically labelled and measured apart from
    /// unlabelled substance.
    #[serde(default)]
    pub labelled: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Amount {
    Mg(f64),
    MgPerKg(f64),
}

/// How a dose enters the body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Entrance {
    Oral {
        absorption: Name<Absorption>,
        #[serde(default)]
        fed: bool,
    },
    /// Intravenous, over `over_h` hours; zero is a bolus.
    Intravenous {
        #[serde(default)]
        over_h: f64,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    pub doses: u32,
    pub every_h: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Matrix {
    Plasma,
    Serum,
    Saliva,
    Blood,
    Urine,
}

/// One printed statistic.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub protocol: Name<Protocol>,
    pub analyte: Name<Substance>,
    /// Whether the statistic describes isotopically labelled analyte, apart
    /// from unlabelled.
    #[serde(default)]
    pub labelled: bool,
    pub measure: Measure,
    pub statistic: Statistic,
    /// Subjects contributing, when it differs from the arm.
    pub n: Option<u32>,
    pub role: Role,
    /// Table, figure or page.
    pub at: String,
    /// The printed fragment that carries the number.
    pub quote: String,
}

/// What the synthesis does with a finding.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Enters the likelihood.
    Fit,
    /// Withheld from fitting and compared with predictions.
    Holdout,
    /// Recorded for the reader; redundant with, or unusable beside, fitted
    /// findings.
    Context,
}

/// The subject-level quantity a statistic summarises, with its printed unit.
/// Hours count from the protocol's origin.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Measure {
    /// Dose divided by the area under the concentration curve.
    Clearance(ClearanceUnit),
    /// Terminal half-life.
    HalfLife(TimeUnit),
    /// Apparent volume of distribution.
    Volume(VolumeUnit),
    /// Greatest concentration.
    Peak(ConcentrationUnit),
    /// Time of the greatest concentration.
    PeakTime(TimeUnit),
    /// Area under the concentration curve from `from_h`; without `to_h`,
    /// extrapolated without end.
    Area {
        #[serde(default)]
        from_h: f64,
        to_h: Option<f64>,
        unit: AreaUnit,
    },
    /// Fraction of the analyte's clearance that forms `product`.
    Formation {
        product: Name<Substance>,
        unit: FractionUnit,
    },
    /// Concentration of the analyte over that of `over`, at `at_h`.
    Ratio {
        over: Name<Substance>,
        at_h: f64,
        unit: RatioUnit,
    },
    /// Concentration at `at_h`.
    Concentration { at_h: f64, unit: ConcentrationUnit },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub enum ClearanceUnit {
    #[serde(rename = "L/h")]
    LitresPerHour,
    #[serde(rename = "mL/min")]
    MillilitresPerMinute,
    #[serde(rename = "L/h/kg")]
    LitresPerHourPerKilogram,
    #[serde(rename = "mL/h/kg")]
    MillilitresPerHourPerKilogram,
    #[serde(rename = "mL/min/kg")]
    MillilitresPerMinutePerKilogram,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub enum VolumeUnit {
    #[serde(rename = "L")]
    Litres,
    #[serde(rename = "L/kg")]
    LitresPerKilogram,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub enum TimeUnit {
    #[serde(rename = "h")]
    Hours,
    #[serde(rename = "min")]
    Minutes,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub enum ConcentrationUnit {
    #[serde(rename = "mg/L")]
    MilligramsPerLitre,
    #[serde(rename = "ug/L")]
    MicrogramsPerLitre,
    #[serde(rename = "umol/L")]
    MicromolesPerLitre,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub enum AreaUnit {
    #[serde(rename = "mg.h/L")]
    MilligramHoursPerLitre,
    #[serde(rename = "umol.h/L")]
    MicromoleHoursPerLitre,
}

/// Whether a ratio of concentrations compares moles or mass.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub enum RatioUnit {
    #[serde(rename = "mol/mol")]
    Molar,
    #[serde(rename = "g/g")]
    Mass,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub enum FractionUnit {
    #[serde(rename = "%")]
    Percent,
    #[serde(rename = "1")]
    Unit,
}

/// The shape in which a paper summarises its subjects.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
pub enum Statistic {
    MeanSd {
        mean: f64,
        sd: f64,
    },
    MeanSem {
        mean: f64,
        sem: f64,
    },
    Geometric {
        geometric_mean: f64,
        cv_percent: f64,
    },
    /// A geometric mean with the 95 % confidence interval of that mean.
    GeometricInterval {
        geometric_mean: f64,
        low: f64,
        high: f64,
    },
    MeanRange {
        mean: f64,
        min: f64,
        max: f64,
    },
    MedianRange {
        median: f64,
        min: f64,
        max: f64,
    },
    Mean {
        mean: f64,
    },
    Median {
        median: f64,
    },
}

impl Statistic {
    /// Whether the printed numbers can describe a positive quantity.
    pub(super) fn admissible(self) -> bool {
        let positive = |value: f64| value.is_finite() && value > 0.0;
        let spread = |value: f64| value.is_finite() && value >= 0.0;
        match self {
            Self::MeanSd { mean, sd } => positive(mean) && spread(sd),
            Self::MeanSem { mean, sem } => positive(mean) && spread(sem),
            Self::Geometric {
                geometric_mean,
                cv_percent,
            } => positive(geometric_mean) && spread(cv_percent),
            Self::GeometricInterval {
                geometric_mean,
                low,
                high,
            } => positive(low) && low < geometric_mean && geometric_mean < high,
            Self::MeanRange { mean, min, max } => positive(min) && min <= mean && mean <= max,
            Self::MedianRange { median, min, max } => {
                positive(min) && min <= median && median <= max
            }
            Self::Mean { mean } => positive(mean),
            Self::Median { median } => positive(median),
        }
    }
}
