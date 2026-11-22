//! The ledger's fitted and withheld findings, each bound to the simulation
//! that predicts it.

use std::fmt::{self, Display, Formatter};

use druggie_engine::{
    kinetics::Lens,
    ledger::{
        Amount, AreaUnit, Arm, ClearanceUnit, ConcentrationUnit, Entrance as Door, Exposure,
        Finding, Implication, Ledger, Measure, Protocol, RatioUnit, Role, Sex, Spread, Statistic,
        Study, TimeUnit, VolumeUnit,
    },
    model::{Entrance, Episode, Intake, Model},
};

/// Hours after a dose at which the search for a peak begins, and the ratio
/// between its successive times.
const PEAK_ONSET: f64 = 0.04;
const PEAK_RATIO: f64 = 1.18;
/// Hours after a dose beyond which no peak is sought.
const PEAK_HORIZON: f64 = 24.0;

/// Why a finding cannot be weighed as the ledger asks.
#[derive(Debug)]
pub struct Refusal {
    subject: String,
    reason: &'static str,
}

impl Display for Refusal {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.subject, self.reason)
    }
}

impl std::error::Error for Refusal {}

/// A printed statistic on the scale it is weighed on.
#[derive(Clone, Copy, Debug)]
pub struct Observed {
    /// The mean of the logarithm, before any skew correction.
    pub centre: f64,
    /// Whether `centre` is the logarithm of an arithmetic mean printed
    /// without a dispersion, and so still owes half the modelled variance.
    pub skewed: bool,
    /// The variance of the logarithm across subjects.
    pub variance: Option<f64>,
    pub n: f64,
}

impl Observed {
    fn of(statistic: Statistic, n: u32) -> Self {
        let n = f64::from(n);
        let moments = |mean: f64, sd: f64| {
            let variance = (sd / mean).powi(2).ln_1p();
            Self {
                centre: mean.ln() - variance / 2.0,
                skewed: false,
                variance: (variance > 0.0).then_some(variance),
                n,
            }
        };
        let bare = |centre: f64, skewed: bool| Self {
            centre: centre.ln(),
            skewed,
            variance: None,
            n,
        };
        match statistic {
            Statistic::MeanSd { mean, sd } => moments(mean, sd),
            Statistic::MeanSem { mean, sem } => moments(mean, sem * n.sqrt()),
            Statistic::Geometric {
                geometric_mean,
                cv_percent,
            } => {
                let variance = (cv_percent / 100.0).powi(2).ln_1p();
                Self {
                    centre: geometric_mean.ln(),
                    skewed: false,
                    variance: (variance > 0.0).then_some(variance),
                    n,
                }
            }
            Statistic::GeometricInterval {
                geometric_mean,
                low,
                high,
            } => {
                // The interval's half-width on the log scale is the standard
                // error times Student's quantile, here by the Cornish-Fisher
                // expansion about the normal quantile.
                let freedom = (n - 1.0).max(1.0);
                let normal: f64 = 1.959_963_984_540_054;
                let student = normal
                    + (normal.powi(3) + normal) / (4.0 * freedom)
                    + (5.0 * normal.powi(5) + 16.0 * normal.powi(3) + 3.0 * normal)
                        / (96.0 * freedom * freedom);
                let error = (high / low).ln() / (2.0 * student);
                Self {
                    centre: geometric_mean.ln(),
                    skewed: false,
                    variance: Some(error * error * n),
                    n,
                }
            }
            Statistic::MeanRange { mean, .. } | Statistic::Mean { mean } => bare(mean, true),
            Statistic::MedianRange { median, .. } | Statistic::Median { median } => {
                bare(median, false)
            }
        }
    }
}

/// What a term reads off a simulated course. Grid positions index
/// [`Plan::grid`]; doses are nominal micromoles.
#[derive(Clone, Copy, Debug)]
pub enum Gauge {
    Clearance { dose: f64 },
    HalfLife,
    Volume { dose: f64 },
    Peak,
    PeakTime,
    Area { from: usize, to: Option<usize> },
    Concentration { at: usize },
    Ratio { over: usize, at: usize },
}

/// One finding the synthesis weighs or withholds.
#[derive(Debug)]
pub struct Term {
    pub label: String,
    /// The analyte's substance index under the plan's lens.
    pub species: usize,
    pub gauge: Gauge,
    /// Multiplier from the model's units to the printed unit.
    pub scale: f64,
    pub observed: Observed,
    pub role: Role,
}

/// One protocol: the course its arm's median member runs, and what the
/// source printed about it.
#[derive(Debug)]
pub struct Plan {
    pub label: String,
    /// Position among the studies that contribute plans.
    pub study: usize,
    /// Position among the arms that contribute plans.
    pub arm: usize,
    /// Subjects in the arm.
    pub cohort: f64,
    pub weight_kg: f64,
    pub start: f64,
    pub episodes: Vec<Episode>,
    pub intakes: Vec<Intake<f64>>,
    /// The substances the terms depend on, out of the model's topology.
    pub lens: Lens,
    /// Ascending hours at which the course is read.
    pub grid: Vec<f64>,
    pub last_dose: f64,
    /// Grid positions bounding the terminal phase.
    pub terminal: Option<(usize, usize)>,
    /// Grid positions searched for a peak.
    pub peak: Vec<usize>,
    pub terms: Vec<Term>,
}

/// Everything the ledger offers the synthesis.
#[derive(Debug)]
pub struct Evidence {
    pub plans: Vec<Plan>,
    /// Source of each contributing study.
    pub studies: Vec<String>,
    pub arms: usize,
}

impl Evidence {
    pub fn gather(ledger: &Ledger, model: &Model) -> Result<Self, Refusal> {
        let mut plans = Vec::new();
        let mut studies = Vec::new();
        let mut arms = 0;
        for study in &ledger.studies {
            let mut contributes = false;
            for arm in &study.arm {
                let mut enrolled = false;
                for protocol in study.protocol.iter().filter(|held| held.arm == arm.id) {
                    let findings: Vec<&Finding> = study
                        .finding
                        .iter()
                        .filter(|held| held.protocol == protocol.id && held.role != Role::Context)
                        .collect();
                    if findings.is_empty() {
                        continue;
                    }
                    enrolled = true;
                    plans.push(plan(
                        ledger,
                        model,
                        study,
                        (studies.len(), arms),
                        arm,
                        protocol,
                        &findings,
                    )?);
                }
                arms += usize::from(enrolled);
                contributes |= enrolled;
            }
            if contributes {
                studies.push(study.source.to_string());
            }
        }
        Ok(Self {
            plans,
            studies,
            arms,
        })
    }
}

fn centre(spread: Option<Spread>) -> Option<f64> {
    let spread = spread?;
    spread.mean.or(match (spread.min, spread.max) {
        (Some(min), Some(max)) => Some(f64::midpoint(min, max)),
        _ => None,
    })
}

fn plan(
    ledger: &Ledger,
    model: &Model,
    study: &Study,
    (study_index, arm_index): (usize, usize),
    arm: &Arm,
    protocol: &Protocol,
    findings: &[&Finding],
) -> Result<Plan, Refusal> {
    let label = format!("{}/{}", study.source, protocol.id);
    let weight_kg = centre(arm.weight_kg).unwrap_or(ledger.reference.weight_kg);

    let mut intakes = Vec::new();
    for dose in &protocol.dose {
        let substance = ledger.substances.place(&dose.substance);
        let milligrams = match dose.amount {
            Amount::Mg(milligrams) => milligrams,
            Amount::MgPerKg(per) => per * weight_kg,
        };
        let entrance = match &dose.by {
            Door::Oral { absorption, fed } => Entrance::Oral {
                class: ledger.absorptions.place(absorption),
                fed: *fed,
                haste: 1.0,
            },
            Door::Intravenous { over_h } => Entrance::Vein { over_h: *over_h },
        };
        let (doses, every) = dose
            .repeat
            .map_or((1, 0.0), |repeat| (repeat.doses, repeat.every_h));
        for turn in 0..doses {
            intakes.push(Intake {
                at: dose.at_h + f64::from(turn) * every,
                substance,
                labelled: dose.labelled,
                micromoles: model.micromoles(substance, milligrams),
                entrance,
            });
        }
    }
    intakes.sort_by(|earlier, later| earlier.at.total_cmp(&later.at));
    let traced = intakes.iter().any(|intake| intake.labelled);
    let first_dose = intakes.first().map_or(0.0, |intake| intake.at);
    let last_dose = intakes.last().map_or(0.0, |intake| intake.at);

    let mut episodes = Vec::new();
    let mut hold = |exposure: &Exposure, from: f64| {
        let factor = ledger.factors.place(&exposure.factor);
        let Some(level) = ledger.factors[factor]
            .level
            .iter()
            .position(|level| level.id == exposure.level)
        else {
            unreachable!("an audited ledger exposes only to levels it holds")
        };
        episodes.push(Episode {
            factor,
            level,
            from,
            until: f64::INFINITY,
            share: exposure.share,
        });
    };
    for exposure in &arm.exposure {
        hold(exposure, f64::NEG_INFINITY);
    }
    for exposure in &protocol.exposure {
        hold(exposure, -protocol.lead_h);
    }
    // An arm whose sexes the source does not count is taken as evenly mixed.
    let female = arm
        .female
        .map_or(0.5, |female| f64::from(female) / f64::from(arm.n));
    for (factor, entry) in ledger.factors.iter().enumerate() {
        for (level, held) in entry.level.iter().enumerate() {
            let share = match held.implied {
                Some(Implication::Sex(Sex::Female)) => female,
                Some(Implication::Sex(Sex::Male)) => 1.0 - female,
                Some(Implication::AgeFrom(bound)) => f64::from(u8::from(
                    centre(arm.age_years).is_some_and(|age| age >= bound),
                )),
                None => 0.0,
            };
            if share > 0.0 {
                episodes.push(Episode {
                    factor,
                    level,
                    from: f64::NEG_INFINITY,
                    until: f64::INFINITY,
                    share,
                });
            }
        }
    }

    let refuse = |finding: &Finding, reason| Refusal {
        subject: format!("{label} at {}", finding.at),
        reason,
    };
    let terminal = protocol
        .sampled_h
        .filter(|sampled| *sampled > last_dose)
        .map(|sampled| (last_dose + (sampled - last_dose) / 3.0, sampled));
    let mut grid = Vec::new();
    for finding in findings {
        let tail = |grid: &mut Vec<f64>| {
            let (from, to) = terminal
                .ok_or_else(|| refuse(finding, "needs a sampling span past the last dose"))?;
            grid.extend([from, to]);
            Ok::<_, Refusal>(())
        };
        match &finding.measure {
            Measure::Clearance(_) | Measure::HalfLife(_) | Measure::Volume(_) => tail(&mut grid)?,
            Measure::Peak(_) | Measure::PeakTime(_) => {
                let horizon = terminal.map_or(PEAK_HORIZON, |(_, sampled)| {
                    (sampled - last_dose).min(PEAK_HORIZON)
                });
                let mut after = PEAK_ONSET;
                while after < horizon {
                    grid.push(last_dose + after);
                    after *= PEAK_RATIO;
                }
                grid.push(last_dose + horizon);
                if terminal.is_some() {
                    tail(&mut grid)?;
                }
            }
            Measure::Area { from_h, to_h, .. } => {
                grid.push(*from_h);
                match to_h {
                    Some(to_h) => grid.push(*to_h),
                    None => tail(&mut grid)?,
                }
            }
            Measure::Concentration { at_h, .. } | Measure::Ratio { at_h, .. } => grid.push(*at_h),
            Measure::Formation { .. } => {
                return Err(refuse(
                    finding,
                    "a formation fraction cannot be weighed; enter the areas it was computed from",
                ));
            }
        }
    }
    grid.sort_by(f64::total_cmp);
    grid.dedup();
    let position = |time: f64| {
        let Ok(position) = grid.binary_search_by(|held| held.total_cmp(&time)) else {
            unreachable!("every time a term reads was placed on the grid")
        };
        position
    };
    let peak = grid
        .iter()
        .enumerate()
        .filter(|(_, time)| **time > last_dose && **time <= last_dose + PEAK_HORIZON)
        .map(|(index, _)| index)
        .collect();

    let species = model.substances();
    let mut terms = Vec::new();
    for finding in findings {
        let substance = ledger.substances.place(&finding.analyte);
        if finding.labelled && !traced {
            return Err(refuse(finding, "reads a labelled analyte no dose supplies"));
        }
        let shadow = if finding.labelled { species } else { 0 };
        let mass = model.molar_mass(substance);
        let dose = || {
            let mut given = intakes.iter().filter(|intake| {
                intake.substance == substance && intake.labelled == finding.labelled
            });
            match (given.next(), given.next()) {
                (Some(only), None) => Ok(only.micromoles),
                _ => Err(refuse(
                    finding,
                    "needs exactly one dose of its analyte; enter an area for repeated dosing",
                )),
            }
        };
        let concentration = |unit: ConcentrationUnit| match unit {
            ConcentrationUnit::MilligramsPerLitre => mass / 1000.0,
            ConcentrationUnit::MicrogramsPerLitre => mass,
            ConcentrationUnit::MicromolesPerLitre => 1.0,
        };
        let hours = |unit: TimeUnit| match unit {
            TimeUnit::Hours => 1.0,
            TimeUnit::Minutes => 60.0,
        };
        let (gauge, scale) = match &finding.measure {
            Measure::Clearance(unit) => (
                Gauge::Clearance { dose: dose()? },
                match unit {
                    ClearanceUnit::LitresPerHour => 1.0,
                    ClearanceUnit::MillilitresPerMinute => 1000.0 / 60.0,
                    ClearanceUnit::LitresPerHourPerKilogram => 1.0 / weight_kg,
                    ClearanceUnit::MillilitresPerMinutePerKilogram => 1000.0 / 60.0 / weight_kg,
                },
            ),
            Measure::HalfLife(unit) => (Gauge::HalfLife, hours(*unit)),
            Measure::Volume(unit) => (
                Gauge::Volume { dose: dose()? },
                match unit {
                    VolumeUnit::Litres => 1.0,
                    VolumeUnit::LitresPerKilogram => 1.0 / weight_kg,
                },
            ),
            Measure::Peak(unit) => (Gauge::Peak, concentration(*unit)),
            Measure::PeakTime(unit) => (Gauge::PeakTime, hours(*unit)),
            Measure::Area { from_h, to_h, unit } => (
                Gauge::Area {
                    from: position(*from_h),
                    to: to_h.map(position),
                },
                match unit {
                    AreaUnit::MilligramHoursPerLitre => mass / 1000.0,
                    AreaUnit::MicromoleHoursPerLitre => 1.0,
                },
            ),
            Measure::Concentration { at_h, unit } => (
                Gauge::Concentration {
                    at: position(*at_h),
                },
                concentration(*unit),
            ),
            Measure::Ratio { over, at_h, unit } => {
                let over = ledger.substances.place(over);
                (
                    Gauge::Ratio {
                        over: over + shadow,
                        at: position(*at_h),
                    },
                    match unit {
                        RatioUnit::Molar => 1.0,
                        RatioUnit::Mass => mass / model.molar_mass(over),
                    },
                )
            }
            Measure::Formation { .. } => unreachable!("formation fractions were refused above"),
        };
        terms.push(Term {
            label: format!("{label} {} {:?}", finding.analyte, finding.measure),
            species: substance + shadow,
            gauge,
            scale,
            observed: Observed::of(finding.statistic, finding.n.unwrap_or(arm.n)),
            role: finding.role,
        });
    }

    let dosed: Vec<usize> = intakes
        .iter()
        .map(|intake| intake.substance + if intake.labelled { species } else { 0 })
        .collect();
    let wanted: Vec<usize> = terms
        .iter()
        .flat_map(|term| match term.gauge {
            Gauge::Ratio { over, .. } => vec![term.species, over],
            _ => vec![term.species],
        })
        .collect();
    let lens = model
        .topology(traced)
        .clone()
        .gauged()
        .focused(&wanted, &dosed);
    for term in &mut terms {
        let place = |substance: usize| {
            lens.place(substance).ok_or(Refusal {
                subject: term.label.clone(),
                reason: "reads a substance no dose of the protocol can form",
            })
        };
        if let Gauge::Ratio { over, .. } = &mut term.gauge {
            *over = place(*over)?;
        }
        term.species = place(term.species)?;
    }

    Ok(Plan {
        label,
        study: study_index,
        arm: arm_index,
        cohort: f64::from(arm.n),
        weight_kg,
        start: (-protocol.lead_h).min(first_dose).min(0.0),
        episodes,
        intakes,
        lens,
        terminal: terminal.map(|(from, to)| (position(from), position(to))),
        peak,
        grid,
        last_dose,
        terms,
    })
}
