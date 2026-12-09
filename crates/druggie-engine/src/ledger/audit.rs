//! Cross-checks: every citation resolves and every number is admissible.

use std::{collections::BTreeSet, fmt::Display};

use super::{
    Amount, Arm, Assumption, Channel, Entrance, Entry, Exposure, Factor, Fault, Fraction,
    Implication, Ledger, Level, Measure, Name, Protocol, Reference, Role, Route, Source, Study,
    Variability, Vehicle, Verdict,
};

pub(super) fn audit(ledger: &Ledger) -> Result<(), Fault> {
    structure(ledger)?;
    let response = &ledger.response;
    ledger
        .substances
        .require(&response.driver, "pressor response")?;
    ledger
        .sources
        .require(&response.source, "pressor response")?;
    let calibration = response.calibration;
    demand(
        calibration
            .rates_per_hour
            .into_iter()
            .chain([calibration.slope_mmhg_per_mg_l, calibration.half_mg_l])
            .all(positive)
            && said(&response.at)
            && said(&response.quote),
        "pressor response",
        "requires positive response parameters and a printed location and fragment",
    )?;
    ledger.sources.iter().try_for_each(source)?;
    ledger
        .factors
        .iter()
        .try_for_each(|entry| factor(ledger, entry))?;
    ledger
        .vehicles
        .iter()
        .try_for_each(|entry| vehicle(ledger, entry))?;
    ledger
        .studies
        .iter()
        .try_for_each(|entry| study(ledger, entry))?;
    ledger
        .assumptions
        .iter()
        .try_for_each(|entry| assumption(ledger, entry))
}

fn demand(holds: bool, subject: impl Display, reason: &str) -> Result<(), Fault> {
    if holds {
        Ok(())
    } else {
        Err(Fault::invalid(subject, reason))
    }
}

fn cited(ledger: &Ledger, sources: &[Name<Source>], referrer: impl Display) -> Result<(), Fault> {
    sources
        .iter()
        .try_for_each(|name| ledger.sources.require(name, &referrer).map(drop))
}

fn said(text: &str) -> bool {
    !text.trim().is_empty()
}

fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

fn structure(ledger: &Ledger) -> Result<(), Fault> {
    let Reference {
        age_years,
        weight_kg,
        ..
    } = ledger.reference;
    demand(
        age_years >= 18.0 && positive(weight_kg),
        "the reference adult",
        "needs an adult age and a positive weight",
    )?;

    let enzyme = &ledger.enzyme;
    ledger.substances.require(&enzyme.occupant, &enzyme.name)?;
    enzyme
        .half_occupancy
        .check(format_args!("{} half-occupancy", enzyme.name))?;
    enzyme
        .turnover_half_life
        .check(format_args!("{} turnover half-life", enzyme.name))?;
    cited(ledger, &enzyme.sources, &enzyme.name)?;

    for (law, subject) in [
        (&ledger.size.clearance, "the clearance size law"),
        (&ledger.size.volume, "the volume size law"),
    ] {
        law.exponent.check(subject)?;
        cited(ledger, &law.sources, subject)?;
    }

    let Variability {
        sway,
        drift,
        private,
        volume,
        occasion,
        cohort,
        build,
        because,
        sources,
    } = &ledger.variability;
    drift.check("the drift share of the sway")?;
    demand(
        drift.median() > 0.0 && drift.median() < 1.0,
        "the drift share of the sway",
        "needs to lie strictly between nothing and all",
    )?;
    for (deviation, subject) in [
        (sway, "sway"),
        (private, "private"),
        (volume, "volume"),
        (occasion, "occasion"),
        (cohort, "cohort"),
        (build, "build"),
    ] {
        deviation.check(format_args!("{subject} variability"))?;
    }
    demand(said(because), "the variabilities", "need their reasoning")?;
    cited(ledger, sources, "the variabilities")?;

    ledger.synthesis.discord.check("the synthesis discord")?;
    ledger.fed.multiplier.check("the fed multiplier")?;
    cited(ledger, &ledger.fed.sources, "the fed multiplier")?;

    for substance in &ledger.substances {
        let id = &substance.id;
        demand(
            positive(substance.molar_mass),
            id,
            "needs a positive molar mass",
        )?;
        substance.clearance.check(format_args!("{id} clearance"))?;
        substance.volume.check(format_args!("{id} volume"))?;
        substance
            .bioavailability
            .check(format_args!("{id} bioavailability"))?;
        demand(
            positive(substance.share_spread),
            id,
            "needs a positive share spread",
        )?;
        cited(ledger, &substance.sources, id)?;
        let drains: Vec<&Route> = ledger.drains(id).collect();
        let total: f64 = drains.iter().map(|route| route.share).sum();
        demand(
            (total - 1.0).abs() < 1e-9,
            id,
            "needs route shares that sum to one",
        )?;
        demand(
            drains.iter().filter(|route| route.renal).count() <= 1,
            id,
            "has more than one renal route",
        )?;
    }

    for route in &ledger.routes {
        let id = &route.id;
        ledger.substances.require(&route.source, id)?;
        if let Some(product) = &route.product {
            ledger.substances.require(product, id)?;
            demand(*product != route.source, id, "forms its own source")?;
        }
        demand(
            route.share > 0.0 && route.share <= 1.0,
            id,
            "needs a share within (0, 1]",
        )?;
        route.enzyme.check(format_args!("{id} enzyme fraction"))?;
        demand(
            !route.renal
                || (route.product.is_none() && route.enzyme == Fraction::Exactly { exactly: 0.0 }),
            id,
            "a renal route forms nothing and owes the enzyme nothing",
        )?;
        cited(ledger, &route.sources, id)?;
    }

    for absorption in &ledger.absorptions {
        absorption
            .rate
            .check(format_args!("{} rate", absorption.id))?;
        cited(ledger, &absorption.sources, &absorption.id)?;
    }
    Ok(())
}

fn source(source: &Source) -> Result<(), Fault> {
    let id = &source.id;
    demand(said(&source.citation), id, "needs a citation")?;
    demand(
        (1900..=2100).contains(&source.year),
        id,
        "needs a plausible year",
    )?;
    demand(
        source
            .doi
            .as_deref()
            .is_none_or(|doi| doi.starts_with("10.")),
        id,
        "needs a bare DOI",
    )?;
    demand(
        source
            .pmid
            .as_deref()
            .is_none_or(|pmid| said(pmid) && pmid.bytes().all(|byte| byte.is_ascii_digit())),
        id,
        "needs a numeric PMID",
    )?;
    demand(
        source.artifact.as_deref().is_none_or(|digest| {
            digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        }),
        id,
        "needs a SHA-256 artifact digest",
    )
}

fn factor(ledger: &Ledger, factor: &Factor) -> Result<(), Fault> {
    let id = &factor.id;
    demand(
        said(&factor.glossary) && said(&factor.searched),
        id,
        "needs a glossary line and a stated search",
    )?;
    let levels: BTreeSet<&Name<Level>> = factor.level.iter().map(|level| &level.id).collect();
    demand(
        !levels.is_empty() && levels.len() == factor.level.len(),
        id,
        "needs levels, each named once",
    )?;
    for level in &factor.level {
        if let Some(Implication::AgeFrom(years)) = level.implied {
            demand(years >= 18.0, id, "implies a level below adult age")?;
        }
    }
    let channels: BTreeSet<Channel> = factor.ruling.iter().map(|ruling| ruling.on).collect();
    demand(
        !channels.is_empty() && channels.len() == factor.ruling.len(),
        id,
        "needs rulings, one to a channel",
    )?;
    for ruling in &factor.ruling {
        let subject = format!("{id} on {:?}", ruling.on);
        demand(said(&ruling.because), &subject, "needs its reasoning")?;
        cited(ledger, &ruling.sources, &subject)?;
        demand(
            matches!(ruling.verdict, Verdict::Unstudied) || !ruling.sources.is_empty(),
            &subject,
            "a ruling other than unstudied cites its sources",
        )?;
        match &ruling.verdict {
            Verdict::Modelled { effect } => {
                demand(
                    effect.keys().eq(levels.iter().copied()),
                    &subject,
                    "needs one effect for each level",
                )?;
                for (level, multiplier) in effect {
                    multiplier.check(format_args!("{subject} at {level}"))?;
                }
            }
            Verdict::Null { margin } => demand(
                margin.is_finite() && *margin > 1.0,
                &subject,
                "needs a margin above one",
            )?,
            Verdict::Inconclusive | Verdict::Unquantified | Verdict::Unstudied => {}
        }
    }
    Ok(())
}

fn vehicle(ledger: &Ledger, vehicle: &Vehicle) -> Result<(), Fault> {
    let id = &vehicle.id;
    ledger.absorptions.require(&vehicle.absorption, id)?;
    demand(
        said(&vehicle.serving.noun)
            && positive(vehicle.serving.usual)
            && positive(vehicle.serving.step),
        id,
        "needs a named serving with a positive usual count and step",
    )?;
    let carried: BTreeSet<_> = vehicle
        .content
        .iter()
        .map(|content| &content.substance)
        .collect();
    demand(
        !carried.is_empty() && carried.len() == vehicle.content.len(),
        id,
        "needs content, each substance once",
    )?;
    for content in &vehicle.content {
        ledger.substances.require(&content.substance, id)?;
        content
            .milligrams
            .check(format_args!("{id} {} content", content.substance))?;
        demand(
            content.serving_deviation.is_finite() && content.serving_deviation >= 0.0,
            id,
            "needs a serving deviation of zero or more",
        )?;
    }
    cited(ledger, &vehicle.sources, id)
}

fn exposure(ledger: &Ledger, exposure: &Exposure, referrer: impl Display) -> Result<(), Fault> {
    let factor = &ledger.factors[ledger.factors.require(&exposure.factor, &referrer)?];
    if !factor.level.iter().any(|level| level.id == exposure.level) {
        return Err(Fault::Missing {
            kind: Level::KIND,
            name: format!("{} of {}", exposure.level, exposure.factor),
            referrer: referrer.to_string(),
        });
    }
    demand(
        exposure.share > 0.0 && exposure.share <= 1.0,
        referrer,
        "needs an exposed share within (0, 1]",
    )
}

fn study(ledger: &Ledger, study: &Study) -> Result<(), Fault> {
    let source = &study.source;
    demand(
        said(&study.design) && said(&study.audit),
        source,
        "needs its design and its audit stated",
    )?;
    let arms: BTreeSet<&Name<Arm>> = study.arm.iter().map(|arm| &arm.id).collect();
    demand(arms.len() == study.arm.len(), source, "names an arm twice")?;
    for arm in &study.arm {
        let subject = format!("{source} arm {}", arm.id);
        demand(
            arm.n > 0 && arm.female.is_none_or(|female| female <= arm.n),
            &subject,
            "needs people, and no more women than people",
        )?;
        for spread in [arm.age_years, arm.weight_kg].into_iter().flatten() {
            let ordered = match (spread.min, spread.max) {
                (Some(min), Some(max)) => min <= max,
                _ => true,
            };
            demand(
                ordered
                    && [spread.mean, spread.min, spread.max]
                        .into_iter()
                        .flatten()
                        .all(positive)
                    && spread.sd.is_none_or(|sd| sd.is_finite() && sd >= 0.0),
                &subject,
                "prints an impossible covariate",
            )?;
        }
        for held in &arm.exposure {
            exposure(ledger, held, &subject)?;
        }
    }
    let protocols: BTreeSet<&Name<Protocol>> =
        study.protocol.iter().map(|protocol| &protocol.id).collect();
    demand(
        protocols.len() == study.protocol.len(),
        source,
        "names a protocol twice",
    )?;
    for protocol in &study.protocol {
        let subject = format!("{source} protocol {}", protocol.id);
        demand(
            arms.contains(&protocol.arm),
            &subject,
            "doses an unknown arm",
        )?;
        demand(
            !protocol.dose.is_empty()
                && protocol.lead_h.is_finite()
                && protocol.lead_h >= 0.0
                && protocol.sampled_h.is_none_or(positive),
            &subject,
            "needs a dose, a lead of zero or more, and a positive sampling span",
        )?;
        for held in &protocol.exposure {
            exposure(ledger, held, &subject)?;
        }
        for dose in &protocol.dose {
            ledger.substances.require(&dose.substance, &subject)?;
            let (Amount::Mg(amount) | Amount::MgPerKg(amount)) = dose.amount;
            let entered = match &dose.by {
                Entrance::Oral { absorption, .. } => {
                    ledger.absorptions.require(absorption, &subject)?;
                    true
                }
                Entrance::Intravenous { over_h } => over_h.is_finite() && *over_h >= 0.0,
            };
            demand(
                positive(amount)
                    && entered
                    && dose.at_h.is_finite()
                    && dose.at_h >= 0.0
                    && dose
                        .repeat
                        .is_none_or(|repeat| repeat.doses >= 2 && positive(repeat.every_h)),
                &subject,
                "prints an impossible dose",
            )?;
        }
    }
    for finding in &study.finding {
        let subject = format!(
            "{source} finding at {} under {}",
            finding.at, finding.protocol
        );
        let Some(protocol) = study
            .protocol
            .iter()
            .find(|protocol| protocol.id == finding.protocol)
        else {
            return Err(Fault::invalid(subject, "cites an unknown protocol"));
        };
        ledger.substances.require(&finding.analyte, &subject)?;
        let placed = match &finding.measure {
            Measure::Formation { product, .. } => {
                ledger.substances.require(product, &subject)?;
                *product != finding.analyte
            }
            Measure::Ratio { over, at_h, .. } => {
                ledger.substances.require(over, &subject)?;
                *over != finding.analyte && at_h.is_finite() && *at_h >= 0.0
            }
            Measure::Concentration { at_h, .. } => at_h.is_finite() && *at_h >= 0.0,
            Measure::Area { from_h, to_h, .. } => {
                from_h.is_finite() && *from_h >= 0.0 && to_h.is_none_or(|to_h| to_h > *from_h)
            }
            Measure::HalfLife(_) => finding.role != Role::Fit || protocol.sampled_h.is_some(),
            Measure::Clearance(_)
            | Measure::Volume(_)
            | Measure::Peak(_)
            | Measure::PeakTime(_) => true,
        };
        demand(
            placed,
            &subject,
            "measures an impossible quantity, or fits a half-life without a sampling span",
        )?;
        demand(
            finding.statistic.admissible(),
            &subject,
            "prints an impossible statistic",
        )?;
        let enrolled = study
            .arm
            .iter()
            .find(|arm| arm.id == protocol.arm)
            .map_or(0, |arm| arm.n);
        demand(
            finding.n.is_none_or(|n| n > 0 && n <= enrolled),
            &subject,
            "counts more subjects than its arm holds",
        )?;
        demand(
            said(&finding.at) && said(&finding.quote),
            &subject,
            "needs its place and its printed fragment",
        )?;
    }
    Ok(())
}

fn assumption(ledger: &Ledger, assumption: &Assumption) -> Result<(), Fault> {
    let id = &assumption.id;
    demand(
        said(&assumption.title) && said(&assumption.statement) && said(&assumption.stake),
        id,
        "needs a title, a statement and a stake",
    )?;
    cited(ledger, &assumption.sources, id)
}
