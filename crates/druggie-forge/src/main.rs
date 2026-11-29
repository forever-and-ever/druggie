//! The forge: weighs the ledger's evidence and quenches the posterior the
//! application carries.

mod density;
mod evidence;
mod reading;
mod report;
mod sampler;

use std::{env, fs, path::Path, process::ExitCode, time::Instant};

use druggie_engine::{
    ledger::Ledger,
    model::{Law, Model},
    posterior::Posterior,
};

use crate::{
    density::Density,
    evidence::Evidence,
    sampler::{Failure, Schedule, sample},
};

const USAGE: &str = "usage: druggie-forge probe | quench [--chains N] [--tune N] [--draws N] [--depth N] [--seed N]";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("druggie-forge: {failure}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Failure> {
    let mut arguments = env::args().skip(1);
    let command = arguments.next().ok_or(USAGE)?;
    let mut schedule = Schedule {
        chains: 4,
        tune: 800,
        draws: 1000,
        depth: 8,
        seed: 20_261_122,
    };
    while let Some(flag) = arguments.next() {
        let value = arguments.next().ok_or(USAGE)?.parse()?;
        match flag.as_str() {
            "--chains" => schedule.chains = value,
            "--tune" => schedule.tune = value,
            "--draws" => schedule.draws = value,
            "--depth" => schedule.depth = value,
            "--seed" => schedule.seed = value,
            _ => return Err(USAGE.into()),
        }
    }
    let ledger = Ledger::embedded()?;
    let model = Model::compile(&ledger);
    let evidence = Evidence::gather(&ledger, &model)?;
    let mut start = vec![0.0; model.keys().len() + 1];
    for (law, coordinate) in model.laws().iter().zip(&mut start) {
        if let Law::HalfNormal { scale } = law {
            *coordinate = (0.5 * scale).ln();
        }
    }
    start[model.keys().len()] = (0.5 * ledger.synthesis.discord.half_normal).ln();
    let mut density = Density::new(
        &model,
        &evidence,
        ledger.synthesis.discord.half_normal,
        &start,
    );
    match command.as_str() {
        "probe" => probe(&density, &start),
        "quench" => quench(&ledger, &mut density, schedule, &start),
        _ => Err(USAGE.into()),
    }
}

/// Print what the evidence amounts to, check the gradient against finite
/// differences, and time one evaluation.
fn probe(density: &Density<'_>, start: &[f64]) -> Result<(), Failure> {
    let evidence = density.evidence;
    println!(
        "{} coordinates; {} studies, {} arms, {} plans, {} terms",
        density.dimension(),
        evidence.studies.len(),
        evidence.arms,
        evidence.plans.len(),
        evidence
            .plans
            .iter()
            .map(|plan| plan.terms.len())
            .sum::<usize>()
    );
    for (plan, reach) in evidence.plans.iter().zip(density.reach()) {
        println!(
            "  {}: {} terms, {} grid times, {} substances, {reach} relevant coordinates",
            plan.label,
            plan.terms.len(),
            plan.grid.len(),
            plan.lens.topology().species()
        );
    }
    let mut gradient = vec![0.0; start.len()];
    let began = Instant::now();
    let value = density.evaluate(start, &mut gradient);
    println!(
        "log posterior at the start {value:.6} in {:.1} ms",
        began.elapsed().as_secs_f64() * 1e3
    );
    let mut worst: f64 = 0.0;
    let mut scratch = vec![0.0; start.len()];
    for index in 0..start.len() {
        let mut moved = start.to_vec();
        let step = 1e-5;
        moved[index] += step;
        let above = density.evaluate(&moved, &mut scratch);
        moved[index] -= 2.0 * step;
        let below = density.evaluate(&moved, &mut scratch);
        let numeric = (above - below) / (2.0 * step);
        let miss = (numeric - gradient[index]).abs() / (1.0 + numeric.abs());
        if miss > 1e-4 {
            println!(
                "  coordinate {index}: gradient {} against {numeric}",
                gradient[index]
            );
        }
        worst = worst.max(miss);
    }
    println!("worst gradient miss {worst:.2e}");
    if worst > 1e-3 {
        return Err("the gradient disagrees with finite differences".into());
    }
    Ok(())
}

/// A short run to find where the posterior lies, so the leans can be taken
/// there.
const PILOT: Schedule = Schedule {
    chains: 2,
    tune: 300,
    draws: 200,
    depth: 8,
    seed: 0,
};

fn quench(
    ledger: &Ledger,
    density: &mut Density<'_>,
    schedule: Schedule,
    start: &[f64],
) -> Result<(), Failure> {
    let began = Instant::now();
    let pilot = sample(
        density,
        Schedule {
            seed: schedule.seed,
            ..PILOT
        },
        start,
    )?;
    let found: Vec<&[f64]> = pilot.chains.iter().flatten().map(|draw| &**draw).collect();
    #[expect(clippy::cast_precision_loss, reason = "a draw count is far below 2^52")]
    let centre: Vec<f64> = (0..start.len())
        .map(|index| found.iter().map(|draw| draw[index]).sum::<f64>() / found.len() as f64)
        .collect();
    density.linearise(&centre);
    let run = sample(density, schedule, &centre)?;
    let coordinates = density.model.keys().len();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the posterior is stored at single precision by design"
    )]
    let draws = run
        .chains
        .iter()
        .flatten()
        .flat_map(|draw| draw[..coordinates].iter().map(|value| *value as f32))
        .collect();
    let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("../druggie-engine/posterior");
    fs::create_dir_all(&home)?;
    fs::write(
        home.join("posterior.bin"),
        Posterior::new(ledger.seal, coordinates, draws).encode(),
    )?;
    let account = report::write(
        ledger,
        density,
        schedule,
        &run,
        began.elapsed().as_secs_f64(),
    )?;
    fs::write(home.join("report.txt"), &account)?;
    print!("{account}");
    Ok(())
}
