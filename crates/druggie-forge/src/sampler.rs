//! Draws from the log posterior with the No-U-Turn sampler.

use std::{
    collections::HashMap,
    error::Error,
    fmt::{self, Display, Formatter},
    panic, thread,
};

use nuts_rs::{
    Chain, CpuLogpFunc, CpuMath, CpuMathError, HasDims, LogpError, LowRankNutsSettings, Settings,
    rand::{Rng, RngExt, SeedableRng, rngs::StdRng},
};

use crate::density::Density;

pub type Failure = Box<dyn Error + Send + Sync>;

#[derive(Clone, Copy, Debug)]
pub struct Schedule {
    pub chains: u64,
    pub tune: u64,
    pub draws: u64,
    pub depth: u64,
    pub seed: u64,
}

/// What the chains returned after tuning.
pub struct Run {
    /// Per chain, its draws in order.
    pub chains: Vec<Vec<Box<[f64]>>>,
    pub divergences: u64,
    pub gradients: u64,
}

/// The log posterior or its gradient was not finite.
#[derive(Debug)]
pub struct Unbounded;

impl Display for Unbounded {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str("the log posterior is not finite here")
    }
}

impl Error for Unbounded {}

impl LogpError for Unbounded {
    fn is_recoverable(&self) -> bool {
        true
    }
}

struct Target<'a>(&'a Density<'a>);

impl HasDims for Target<'_> {
    fn dim_sizes(&self) -> HashMap<String, u64> {
        HashMap::from([("coordinate".to_owned(), self.0.dimension() as u64)])
    }
}

impl CpuLogpFunc for Target<'_> {
    type LogpError = Unbounded;
    type FlowParameters = ();
    type ExpandedVector = Vec<f64>;

    fn dim(&self) -> usize {
        self.0.dimension()
    }

    fn logp(&mut self, position: &[f64], gradient: &mut [f64]) -> Result<f64, Unbounded> {
        let value = self.0.evaluate(position, gradient);
        if value.is_finite() && gradient.iter().all(|slope| slope.is_finite()) {
            Ok(value)
        } else {
            Err(Unbounded)
        }
    }

    fn expand_vector<R: Rng + ?Sized>(
        &mut self,
        _: &mut R,
        array: &[f64],
    ) -> Result<Vec<f64>, CpuMathError> {
        Ok(array.to_vec())
    }
}

fn chain(
    density: &Density<'_>,
    schedule: Schedule,
    index: u64,
    start: &[f64],
) -> Result<Run, Failure> {
    // Study offsets and population medians trade against each other along
    // ridges no diagonal metric follows; the low-rank metric learns them.
    let mut settings = LowRankNutsSettings {
        num_tune: schedule.tune,
        num_draws: schedule.draws,
        maxdepth: schedule.depth,
        seed: schedule.seed,
        ..LowRankNutsSettings::default()
    };
    // Spreads the evidence barely holds off zero make funnels, where a step
    // sized for the bulk of the posterior diverges; a stricter acceptance
    // target shortens it.
    settings.adapt_options.step_size_settings.target_accept = 0.9;
    let mut rng = StdRng::seed_from_u64(schedule.seed.wrapping_add(index));
    let start: Vec<f64> = start
        .iter()
        .map(|centre| centre + rng.random_range(-0.2..0.2))
        .collect();
    let mut sampler = settings.new_chain(index, CpuMath::new(Target(density)), &mut rng)?;
    sampler.set_position(&start)?;
    let mut run = Run {
        chains: vec![Vec::new()],
        divergences: 0,
        gradients: 0,
    };
    for turn in 0..schedule.tune + schedule.draws {
        let (draw, progress) = sampler.draw()?;
        run.gradients += progress.num_steps;
        if turn % 100 == 0 {
            eprintln!(
                "chain {index} turn {turn}: step {:.4}, {} leapfrogs",
                progress.step_size, progress.num_steps
            );
        }
        if turn >= schedule.tune {
            run.divergences += u64::from(progress.diverging);
            run.chains[0].push(draw);
        }
    }
    Ok(run)
}

/// Run every chain, each on its own thread, from near `start`.
pub fn sample(density: &Density<'_>, schedule: Schedule, start: &[f64]) -> Result<Run, Failure> {
    let finished = thread::scope(|scope| {
        let running: Vec<_> = (0..schedule.chains)
            .map(|index| scope.spawn(move || chain(density, schedule, index, start)))
            .collect();
        running
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| panic::resume_unwind(panic))
            })
            .collect::<Result<Vec<_>, Failure>>()
    })?;
    let mut run = Run {
        chains: Vec::new(),
        divergences: 0,
        gradients: 0,
    };
    for mut finished in finished {
        run.chains.append(&mut finished.chains);
        run.divergences += finished.divergences;
        run.gradients += finished.gradients;
    }
    Ok(run)
}
