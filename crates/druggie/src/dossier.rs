//! The Ledger as the user reads it: what the model is, what it concluded,
//! what it assumes, and where every number came from.

use std::f64::consts::LN_2;

use brass_poolrooms::{
    chrome::{self, Section},
    water::Surface,
};
use druggie_engine::{
    ledger::{
        Basis, Channel, Class, Domain, Ledger, Measure, Name, Role, Source, Statistic, Verdict,
    },
    model::{Model, Population},
    posterior::Posterior,
};

/// A posterior median with its central 90 % interval.
#[derive(Clone, Copy, Debug)]
pub struct Estimate {
    pub median: f64,
    pub low: f64,
    pub high: f64,
}

impl Estimate {
    fn of(populations: &[Population<f64>], quantity: impl Fn(&Population<f64>) -> f64) -> Self {
        let mut values: Vec<f64> = populations.iter().map(quantity).collect();
        values.sort_by(f64::total_cmp);
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a draw count is far below 2^52 and the position lies within it"
        )]
        let at = |fraction: f64| values[(fraction * (values.len() - 1) as f64).round() as usize];
        Self {
            median: at(0.5),
            low: at(0.05),
            high: at(0.95),
        }
    }

    /// The estimate to three significant figures, with its unit.
    fn written(self, unit: &str) -> String {
        let figures = |value: f64| {
            if value == 0.0 {
                return "0".to_owned();
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a decimal exponent of a model quantity is a small integer"
            )]
            let decimals = (2 - value.abs().log10().floor() as i32).clamp(0, 4);
            format!("{value:.*}", usize::try_from(decimals).unwrap_or(0))
        };
        format!(
            "{} [{} to {}]{}{unit}",
            figures(self.median),
            figures(self.low),
            figures(self.high),
            if unit.is_empty() { "" } else { " " },
        )
    }
}

/// What the posterior concluded about each quantity the Ledger defines.
pub struct Digest {
    draws: usize,
    clearance: Vec<Estimate>,
    volume: Vec<Estimate>,
    half_life: Vec<Estimate>,
    share: Vec<Estimate>,
    carriage: Vec<Estimate>,
    half_occupancy: Estimate,
    turnover: Estimate,
    absorption: Vec<Estimate>,
    fed: Estimate,
    clearance_exponent: Estimate,
    volume_exponent: Estimate,
    spread: [Estimate; 7],
    effect: Vec<Estimate>,
}

impl Digest {
    pub fn forge(model: &Model, posterior: &Posterior) -> Self {
        let populations: Vec<Population<f64>> = (0..posterior.len())
            .map(|draw| {
                let coordinates: Vec<f64> = posterior
                    .draw(draw)
                    .iter()
                    .map(|value| f64::from(*value))
                    .collect();
                model.population(&coordinates)
            })
            .collect();
        let each = |count: usize, quantity: &dyn Fn(&Population<f64>, usize) -> f64| {
            (0..count)
                .map(|index| Estimate::of(&populations, |population| quantity(population, index)))
                .collect::<Vec<_>>()
        };
        let one = |quantity: &dyn Fn(&Population<f64>) -> f64| Estimate::of(&populations, quantity);
        let substances = model.substances();
        let routes = populations
            .first()
            .map_or(0, |population| population.share.len());
        let classes = populations
            .first()
            .map_or(0, |population| population.absorption.len());
        Self {
            draws: posterior.len(),
            clearance: each(substances, &|population, index| population.clearance[index]),
            volume: each(substances, &|population, index| population.volume[index]),
            half_life: each(substances, &|population, index| {
                LN_2 * population.volume[index] / population.clearance[index]
            }),
            share: each(routes, &|population, index| population.share[index]),
            carriage: each(routes, &|population, index| population.carriage[index]),
            half_occupancy: one(&|population| population.half_occupancy),
            turnover: one(&|population| population.turnover_half_life),
            absorption: each(classes, &|population, index| population.absorption[index]),
            fed: one(&|population| population.fed),
            clearance_exponent: one(&|population| population.clearance_exponent),
            volume_exponent: one(&|population| population.volume_exponent),
            spread: [
                one(&|population| population.spread.enzyme),
                one(&|population| population.spread.private),
                one(&|population| population.spread.volume),
                one(&|population| population.spread.occasion),
                one(&|population| population.spread.wander),
                one(&|population| population.spread.cohort),
                one(&|population| population.spread.build),
            ],
            effect: each(model.effects().len(), &|population, index| {
                population.effect[index]
            }),
        }
    }
}

/// A channel as the reader meets it.
const fn channel(on: Channel) -> &'static str {
    match on {
        Channel::Abundance => "on how much enzyme the body keeps",
        Channel::Catalysis => "on how fast the enzyme works",
        Channel::Private => "on clearance by other paths",
        Channel::Renal => "on excretion by the kidneys",
        Channel::Volume => "on volume",
        Channel::Absorption => "on the rate of absorption",
    }
}

fn head(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    let _head = ui.label(chrome::section_title(text.to_uppercase()));
}

fn body(ui: &mut egui::Ui, text: impl Into<String>) {
    let _body = ui.label(chrome::TypeRole::Body.text(text.into()));
}

fn aside(ui: &mut egui::Ui, text: impl Into<String>) {
    let _aside = ui.label(chrome::muted(text.into()));
}

fn datum(ui: &mut egui::Ui, label: &str, value: String) {
    let _row = ui.horizontal_wrapped(|ui| {
        let _label = ui.label(chrome::eyebrow(label.to_uppercase()));
        let _value = ui.label(chrome::TypeRole::Body.text(value));
    });
}

fn cited(ui: &mut egui::Ui, ledger: &Ledger, sources: &[Name<Source>]) {
    for source in sources {
        if let Some(source) = ledger.sources.get(source) {
            aside(ui, format!("SOURCE  {}", source.citation));
        }
    }
}

fn measured(measure: &Measure) -> String {
    match measure {
        Measure::Clearance(_) => "clearance".to_owned(),
        Measure::HalfLife(_) => "half-life".to_owned(),
        Measure::Volume(_) => "volume".to_owned(),
        Measure::Peak(_) => "peak concentration".to_owned(),
        Measure::PeakTime(_) => "time of peak".to_owned(),
        Measure::Area { from_h, to_h, .. } => to_h.map_or_else(
            || format!("area under the curve from {from_h} h without end"),
            |to_h| format!("area under the curve from {from_h} to {to_h} h"),
        ),
        Measure::Formation { product, .. } => format!("fraction forming {product}"),
        Measure::Ratio { over, at_h, .. } => format!("ratio to {over} at {at_h} h"),
        Measure::Concentration { at_h, .. } => format!("concentration at {at_h} h"),
    }
}

fn summarised(statistic: Statistic) -> String {
    match statistic {
        Statistic::MeanSd { mean, sd } => format!("mean {mean}, SD {sd}"),
        Statistic::MeanSem { mean, sem } => format!("mean {mean}, SEM {sem}"),
        Statistic::Geometric {
            geometric_mean,
            cv_percent,
        } => format!("geometric mean {geometric_mean}, CV {cv_percent} %"),
        Statistic::GeometricInterval {
            geometric_mean,
            low,
            high,
        } => format!("geometric mean {geometric_mean}, 95 % interval {low} to {high}"),
        Statistic::MeanRange { mean, min, max } => format!("mean {mean}, range {min} to {max}"),
        Statistic::MedianRange { median, min, max } => {
            format!("median {median}, range {min} to {max}")
        }
        Statistic::Mean { mean } => format!("mean {mean}"),
        Statistic::Median { median } => format!("median {median}"),
    }
}

/// Draw the whole Ledger.
pub fn show(
    ui: &mut egui::Ui,
    ledger: &Ledger,
    model: &Model,
    digest: &Digest,
    water: &mut Surface,
) {
    let scroll = egui::ScrollArea::vertical().id_salt("druggie-ledger");
    let _scrolled = scroll.show(ui, |ui| {
        ui.set_max_width(820.0);
        let mut fold = |ui: &mut egui::Ui,
                        title: &'static str,
                        open: bool,
                        add: &mut dyn FnMut(&mut egui::Ui)| {
            let section = Section::new(title).default_open(open).show(ui, title, add);
            water.fold(section.wake);
        };

        fold(ui, "THE MODEL", true, &mut |ui| {
            body(
                ui,
                "Druggie follows caffeine and the three substances the liver makes from it. \
                 Each substance fills one volume and leaves by routes; a route's speed is a \
                 clearance, the volume of plasma it empties per hour. One enzyme, CYP1A2, \
                 carries most routes, so whatever raises or lowers that enzyme moves all four \
                 substances together.",
            );
            body(
                ui,
                "Nothing here is a single number. Every quantity is a distribution, reached by \
                 weighing published human studies against the model, and every band on the \
                 Scope is that distribution run forward through your intakes.",
            );
            body(
                ui,
                "A band is the model's own uncertainty. It has not yet been tested against \
                 measured curves of people the model was not fitted to; ASSUMPTIONS says what \
                 else it takes on trust.",
            );
            datum(ui, "posterior", format!("{} joint draws", digest.draws));
            datum(ui, "seal", ledger.seal.to_string());
            datum(
                ui,
                "evidence",
                format!(
                    "{} studies, {} findings weighed, {} withheld to check the fit",
                    ledger.studies.len(),
                    ledger
                        .studies
                        .iter()
                        .flat_map(|study| &study.finding)
                        .filter(|finding| finding.role == Role::Fit)
                        .count(),
                    ledger
                        .studies
                        .iter()
                        .flat_map(|study| &study.finding)
                        .filter(|finding| finding.role == Role::Holdout)
                        .count(),
                ),
            );
        });

        fold(ui, "SUBSTANCES", true, &mut |ui| {
            for (index, substance) in ledger.substances.iter().enumerate() {
                head(
                    ui,
                    &format!("{} ({})", substance.name, substance.abbreviation),
                );
                body(ui, substance.glossary.as_str());
                datum(ui, "clearance", digest.clearance[index].written("L/h"));
                datum(ui, "volume", digest.volume[index].written("L"));
                datum(
                    ui,
                    "half-life at low concentration",
                    digest.half_life[index].written("h"),
                );
                for (route, entry) in ledger.routes.iter().enumerate() {
                    if entry.source != substance.id {
                        continue;
                    }
                    let fate = entry
                        .product
                        .as_ref()
                        .and_then(|product| ledger.substances.get(product))
                        .map_or_else(String::new, |product| format!(" to {}", product.name));
                    let named = ui.label(
                        chrome::TypeRole::Label
                            .text(format!("{}{fate}", entry.name.to_uppercase())),
                    );
                    let _card = named
                        .on_hover_cursor(egui::CursorIcon::Help)
                        .on_hover_ui(|ui| {
                            ui.set_max_width(320.0);
                            let _title = ui.label(chrome::section_title(entry.name.to_uppercase()));
                            let _definition = ui.label(chrome::muted(entry.glossary.as_str()));
                        });
                    datum(ui, "share of clearance", digest.share[route].written(""));
                    if !entry.renal {
                        datum(ui, "carried by CYP1A2", digest.carriage[route].written(""));
                    }
                    aside(ui, entry.because.as_str());
                    cited(ui, ledger, &entry.sources);
                }
                aside(ui, substance.because.as_str());
                cited(ui, ledger, &substance.sources);
            }
        });

        fold(ui, "ENZYME AND ABSORPTION", false, &mut |ui| {
            let enzyme = &ledger.enzyme;
            head(ui, &enzyme.name);
            body(ui, enzyme.glossary.as_str());
            datum(
                ui,
                "half-occupancy",
                digest.half_occupancy.written("umol/L of plasma caffeine"),
            );
            datum(ui, "turnover half-life", digest.turnover.written("h"));
            aside(ui, enzyme.because.trim());
            cited(ui, ledger, &enzyme.sources);
            for (index, class) in ledger.absorptions.iter().enumerate() {
                head(ui, &class.name);
                datum(
                    ui,
                    "absorption rate",
                    digest.absorption[index].written("per hour"),
                );
                aside(ui, class.because.as_str());
                cited(ui, ledger, &class.sources);
            }
            head(ui, "With food");
            datum(ui, "absorption rate multiplied by", digest.fed.written(""));
            aside(ui, ledger.fed.because.as_str());
            head(ui, "Size");
            for (noun, law, power) in [
                (
                    "clearance",
                    &ledger.size.clearance,
                    digest.clearance_exponent,
                ),
                ("volume", &ledger.size.volume, digest.volume_exponent),
            ] {
                datum(
                    ui,
                    &format!("{noun} follows weight to the power"),
                    power.written(""),
                );
                aside(ui, law.because.as_str());
                cited(ui, ledger, &law.sources);
            }
        });

        fold(ui, "VARIABILITY", false, &mut |ui| {
            body(
                ui,
                "How far one person, one occasion or one study sits from the median, as the \
                 standard deviation of a logarithm: 0.3 means a typical departure of about a \
                 third in either direction.",
            );
            for (label, estimate) in [
                ("between people, enzyme capacity", digest.spread[0]),
                ("between people, other clearance", digest.spread[1]),
                ("between people, volume", digest.spread[2]),
                ("between intakes, absorption rate", digest.spread[3]),
                (
                    "within a person, clearance from day to day",
                    digest.spread[4],
                ),
                ("between studied populations, clearance", digest.spread[5]),
                ("between studied populations, volume", digest.spread[6]),
            ] {
                datum(ui, label, estimate.written(""));
            }
            aside(ui, ledger.variability.because.as_str());
            cited(ui, ledger, &ledger.variability.sources);
        });

        fold(ui, "FACTORS", true, &mut |ui| {
            body(
                ui,
                "A Factor is anything about you or your week that may move a parameter. Each \
                 is ruled on channel by channel. A Factor the ledger does not list was not \
                 examined; it is not known to be without effect.",
            );
            for (index, factor) in ledger.factors.iter().enumerate() {
                head(ui, &factor.name);
                datum(
                    ui,
                    "kind",
                    match factor.class {
                        Class::Trait => "trait",
                        Class::Condition => "condition",
                        Class::Habit => "habit",
                        Class::Medication => "medication",
                        Class::Diet => "diet",
                    }
                    .to_owned(),
                );
                body(ui, factor.glossary.as_str());
                for ruling in &factor.ruling {
                    let verdict = match &ruling.verdict {
                        Verdict::Modelled { .. } => "modelled".to_owned(),
                        Verdict::Null { margin } => {
                            format!("studied; no effect beyond a factor of {margin}")
                        }
                        Verdict::Inconclusive => "studied; inconclusive".to_owned(),
                        Verdict::Unquantified => "mechanism known; size unknown".to_owned(),
                        Verdict::Unstudied => "no study found".to_owned(),
                    };
                    datum(ui, channel(ruling.on), verdict);
                    for (slot, effect) in model.effects().iter().enumerate() {
                        if effect.factor == index && effect.channel == ruling.on {
                            datum(
                                ui,
                                &factor.level[effect.level].name,
                                format!("multiplies by {}", digest.effect[slot].written("")),
                            );
                        }
                    }
                    aside(ui, ruling.because.as_str());
                    cited(ui, ledger, &ruling.sources);
                }
                aside(ui, format!("SEARCHED  {}", factor.searched));
            }
        });

        fold(ui, "VEHICLES", false, &mut |ui| {
            for vehicle in &ledger.vehicles {
                head(ui, &vehicle.name);
                for content in &vehicle.content {
                    let milligrams = content.milligrams.median();
                    let spread = content.milligrams.log_deviation().map_or_else(
                        || "taken as exact".to_owned(),
                        |deviation| {
                            let fold = (1.96 * deviation).exp();
                            format!(
                                "{:.0} to {:.0} mg across products",
                                milligrams / fold,
                                milligrams * fold
                            )
                        },
                    );
                    datum(
                        ui,
                        &format!("{} per {}", content.substance, vehicle.serving.noun),
                        format!("{milligrams} mg; {spread}"),
                    );
                }
                aside(ui, vehicle.because.as_str());
                cited(ui, ledger, &vehicle.sources);
            }
        });

        fold(ui, "ASSUMPTIONS", true, &mut |ui| {
            for (domain, title) in [
                (Domain::Physiology, "What a body is taken to be"),
                (Domain::Inference, "How the evidence is weighed"),
                (Domain::Remit, "What is left out"),
            ] {
                head(ui, title);
                for assumption in ledger
                    .assumptions
                    .iter()
                    .filter(|assumption| assumption.domain == domain)
                {
                    let _title =
                        ui.label(chrome::TypeRole::Label.text(assumption.title.to_uppercase()));
                    body(ui, assumption.statement.as_str());
                    aside(ui, format!("IF IT FAILS  {}", assumption.stake));
                    cited(ui, ledger, &assumption.sources);
                    ui.add_space(4.0);
                }
            }
        });

        fold(ui, "STUDIES", false, &mut |ui| {
            for study in &ledger.studies {
                let Some(source) = ledger.sources.get(&study.source) else {
                    continue;
                };
                head(ui, study.source.as_str());
                body(ui, source.citation.as_str());
                datum(ui, "design", study.design.clone());
                datum(ui, "read", study.audit.clone());
                for arm in &study.arm {
                    datum(
                        ui,
                        &format!("arm {}", arm.id),
                        format!("{} people. {}", arm.n, arm.description),
                    );
                }
                for finding in &study.finding {
                    datum(
                        ui,
                        match finding.role {
                            Role::Fit => "weighed",
                            Role::Holdout => "withheld",
                            Role::Context => "context",
                        },
                        format!(
                            "{} {} under {}: {}",
                            finding.analyte,
                            measured(&finding.measure),
                            finding.protocol,
                            summarised(finding.statistic)
                        ),
                    );
                    aside(ui, format!("{}  \"{}\"", finding.at, finding.quote));
                }
                if !study.note.is_empty() {
                    aside(ui, study.note.as_str());
                }
            }
        });

        fold(ui, "SOURCES", false, &mut |ui| {
            for source in &ledger.sources {
                body(ui, source.citation.as_str());
                let located = [
                    source.doi.as_ref().map(|doi| format!("doi {doi}")),
                    source.pmid.as_ref().map(|pmid| format!("PMID {pmid}")),
                    Some(
                        match source.basis {
                            Basis::FullText => "read in full",
                            Basis::Abstract => "abstract read",
                            Basis::Secondary => "known through another source",
                        }
                        .to_owned(),
                    ),
                ];
                aside(
                    ui,
                    located.into_iter().flatten().collect::<Vec<_>>().join("  "),
                );
                ui.add_space(4.0);
            }
        });
    });
}
