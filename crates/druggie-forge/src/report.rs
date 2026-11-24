//! The account of a quench: whether the chains agree, what each quantity
//! became, and how each printed statistic sits against the posterior.

use std::fmt::Write as _;

use druggie_engine::{
    ledger::{Ledger, Role},
    model::{Law, Population},
};

use crate::{
    density::Density,
    reading,
    sampler::{Run, Schedule},
};

/// Draws the term table re-simulates.
const REPLAYED: usize = 240;

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a draw count is far below 2^52 and a quantile position is within it"
)]
fn quantile(sorted: &[f64], fraction: f64) -> f64 {
    let place = fraction * (sorted.len() - 1) as f64;
    let below = place.floor() as usize;
    let above = (below + 1).min(sorted.len() - 1);
    sorted[below] + (place - below as f64) * (sorted[above] - sorted[below])
}

fn mean(values: &[f64]) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a draw count is far below 2^52")]
    let count = values.len() as f64;
    values.iter().sum::<f64>() / count
}

/// Split potential scale reduction and effective sample size of one scalar,
/// after Gelman et al., Bayesian Data Analysis, third edition, section 11.
#[expect(clippy::cast_precision_loss, reason = "a draw count is far below 2^52")]
fn mixing(chains: &[Vec<f64>]) -> (f64, f64) {
    let half = chains[0].len() / 2;
    let parts: Vec<&[f64]> = chains
        .iter()
        .flat_map(|chain| [&chain[..half], &chain[half..2 * half]])
        .collect();
    let (length, count) = (half as f64, parts.len() as f64);
    let means: Vec<f64> = parts.iter().map(|part| mean(part)).collect();
    let variances: Vec<f64> = parts
        .iter()
        .zip(&means)
        .map(|(part, mean)| part.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (length - 1.0))
        .collect();
    let within = mean(&variances);
    let grand = mean(&means);
    let between =
        length * means.iter().map(|mean| (mean - grand).powi(2)).sum::<f64>() / (count - 1.0);
    let pooled = (length - 1.0) / length * within + between / length;
    let correlation = |lag: usize| {
        let covariance = parts
            .iter()
            .zip(&means)
            .map(|(part, mean)| {
                part[..half - lag]
                    .iter()
                    .zip(&part[lag..])
                    .map(|(early, late)| (early - mean) * (late - mean))
                    .sum::<f64>()
                    / length
            })
            .sum::<f64>()
            / count;
        1.0 - (within - covariance) / pooled
    };
    let mut time = -1.0;
    let mut lag = 0;
    while lag + 1 < half {
        let pair = correlation(lag) + correlation(lag + 1);
        if pair < 0.0 {
            break;
        }
        time += 2.0 * pair;
        lag += 2;
    }
    (
        (pooled / within).sqrt(),
        count * length / time.max(1.0 / (count * length)),
    )
}

fn prior_median(law: Law) -> f64 {
    match law {
        Law::LogNormal { median, .. } => median,
        Law::LogitNormal { centre, .. } => (1.0 + (-centre).exp()).recip(),
        Law::Normal { mean, .. } => mean,
        // Median of a half-normal: its scale times the upper quartile of a
        // standard normal.
        Law::HalfNormal { scale } => 0.674_489_750_196_081_7 * scale,
    }
}

/// Every natural quantity of a population, labelled from the ledger.
fn quantities(
    ledger: &Ledger,
    density: &Density<'_>,
    population: &Population<f64>,
) -> Vec<(String, f64)> {
    let mut rows = Vec::new();
    for (index, substance) in ledger.substances.iter().enumerate() {
        rows.push((
            format!("clearance {} L/h", substance.id),
            population.clearance[index],
        ));
        rows.push((
            format!("volume {} L", substance.id),
            population.volume[index],
        ));
        rows.push((
            format!("bioavailability {}", substance.id),
            population.bioavailability[index],
        ));
    }
    for (index, route) in ledger.routes.iter().enumerate() {
        rows.push((format!("share {}", route.id), population.share[index]));
        rows.push((format!("carriage {}", route.id), population.carriage[index]));
    }
    rows.push(("half-occupancy umol/L".into(), population.half_occupancy));
    rows.push(("turnover half-life h".into(), population.turnover_half_life));
    for (index, class) in ledger.absorptions.iter().enumerate() {
        rows.push((
            format!("absorption {} /h", class.id),
            population.absorption[index],
        ));
    }
    rows.push(("fed multiplier".into(), population.fed));
    rows.push(("clearance exponent".into(), population.clearance_exponent));
    rows.push(("volume exponent".into(), population.volume_exponent));
    let spread = population.spread;
    for (name, value) in [
        ("enzyme", spread.enzyme),
        ("private", spread.private),
        ("volume", spread.volume),
        ("occasion", spread.occasion),
        ("wander", spread.wander),
        ("cohort", spread.cohort),
        ("build", spread.build),
    ] {
        rows.push((format!("spread {name}"), value));
    }
    for (effect, value) in density.model.effects().iter().zip(&population.effect) {
        let factor = &ledger.factors[effect.factor];
        rows.push((
            format!(
                "effect {} {} on {:?}",
                factor.id, factor.level[effect.level].id, effect.channel
            ),
            *value,
        ));
    }
    rows
}

fn summary(mut values: Vec<f64>) -> (f64, f64, f64) {
    values.sort_by(f64::total_cmp);
    (
        quantile(&values, 0.5),
        quantile(&values, 0.05),
        quantile(&values, 0.95),
    )
}

/// # Errors
///
/// Returns a formatting error only if writing to a string fails.
pub fn write(
    ledger: &Ledger,
    density: &Density<'_>,
    schedule: Schedule,
    run: &Run,
    seconds: f64,
) -> Result<String, std::fmt::Error> {
    let model = density.model;
    let draws: Vec<&[f64]> = run
        .chains
        .iter()
        .flat_map(|chain| chain.iter().map(|draw| &**draw))
        .collect();
    let mut out = String::new();
    writeln!(out, "seal {}", ledger.seal)?;
    writeln!(
        out,
        "chains {} tune {} draws {} depth {} seed {}",
        schedule.chains, schedule.tune, schedule.draws, schedule.depth, schedule.seed
    )?;
    writeln!(
        out,
        "coordinates {} studies {} arms {} plans {}",
        density.dimension(),
        density.evidence.studies.len(),
        density.evidence.arms,
        density.evidence.plans.len()
    )?;
    writeln!(
        out,
        "divergences {} gradients {} seconds {seconds:.0}",
        run.divergences, run.gradients
    )?;
    writeln!(
        out,
        "courses abandoned as too stiff {}",
        reading::abandoned()
    )?;

    let mixed: Vec<(f64, f64)> = (0..density.dimension())
        .map(|index| {
            let chains: Vec<Vec<f64>> = run
                .chains
                .iter()
                .map(|chain| chain.iter().map(|draw| draw[index]).collect())
                .collect();
            mixing(&chains)
        })
        .collect();
    let worst = mixed.iter().map(|(rhat, _)| *rhat).fold(0.0, f64::max);
    let least = mixed
        .iter()
        .map(|(_, ess)| *ess)
        .fold(f64::INFINITY, f64::min);
    writeln!(
        out,
        "worst split R-hat {worst:.3}; least effective sample size {least:.0}"
    )?;
    for (index, (rhat, ess)) in mixed.iter().enumerate() {
        if *rhat > 1.01 || *ess < 400.0 {
            writeln!(
                out,
                "  coordinate {index}: R-hat {rhat:.3}, effective sample size {ess:.0}"
            )?;
        }
    }

    writeln!(out, "\nquantity | posterior median [5 %, 95 %]")?;
    let populations: Vec<Population<f64>> = draws
        .iter()
        .map(|draw| model.population(&draw[..model.keys().len()]))
        .collect();
    let labels = quantities(ledger, density, &populations[0]);
    for (row, (label, _)) in labels.iter().enumerate() {
        let (median, low, high) = summary(
            populations
                .iter()
                .map(|population| quantities(ledger, density, population)[row].1)
                .collect(),
        );
        writeln!(out, "{label} | {median:.4} [{low:.4}, {high:.4}]")?;
    }
    writeln!(
        out,
        "\ncoordinate | prior median | posterior median [5 %, 95 %]"
    )?;
    for (index, (key, law)) in model.keys().iter().zip(model.laws()).enumerate() {
        let (median, low, high) =
            summary(draws.iter().map(|draw| law.value(draw[index])).collect());
        writeln!(
            out,
            "{key:?} | {:.4} | {median:.4} [{low:.4}, {high:.4}]",
            prior_median(*law)
        )?;
    }
    let (median, low, high) = summary(
        draws
            .iter()
            .map(|draw| density.discord(draw[model.keys().len()]))
            .collect(),
    );
    writeln!(out, "discord | {median:.4} [{low:.4}, {high:.4}]")?;

    writeln!(
        out,
        "\nterm | role | printed | posterior median [5 %, 95 %] | standardised miss"
    )?;
    let stride = (draws.len() / REPLAYED).max(1);
    for study in density.studies() {
        for (plan, place) in study {
            let replays: Vec<_> = draws
                .iter()
                .step_by(stride)
                .map(|draw| density.rows(plan, place, |index| draw[index]))
                .collect();
            for (slot, term) in density.evidence.plans[plan].terms.iter().enumerate() {
                // A row's miss is the printed centre less the model's, so the
                // model's reading is recovered from it.
                let logs: Vec<f64> = replays
                    .iter()
                    .map(|rows| term.observed.centre - rows[slot].miss)
                    .collect();
                let centre = mean(&logs);
                let scatter = mean(
                    &logs
                        .iter()
                        .map(|log| (log - centre).powi(2))
                        .collect::<Vec<_>>(),
                );
                let noise = mean(
                    &replays
                        .iter()
                        .map(|rows| {
                            let row = &rows[slot];
                            row.own
                                + row
                                    .loadings
                                    .iter()
                                    .map(|loading| loading * loading)
                                    .sum::<f64>()
                        })
                        .collect::<Vec<_>>(),
                );
                let (median, low, high) = summary(logs.iter().map(|log| log.exp()).collect());
                writeln!(
                    out,
                    "{} | {} | {:.4} | {median:.4} [{low:.4}, {high:.4}] | {:+.2}",
                    term.label,
                    match term.role {
                        Role::Fit => "fit",
                        Role::Holdout => "holdout",
                        Role::Context => "context",
                    },
                    term.observed.centre.exp(),
                    (term.observed.centre - centre) / (scatter + noise).sqrt()
                )?;
            }
        }
    }
    Ok(out)
}
