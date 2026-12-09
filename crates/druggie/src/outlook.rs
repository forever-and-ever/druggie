//! The worker that turns a case into an Outlook, off the event loop.
//!
//! A demand is answered in stages: a quick preview, a refinement, then the
//! budget of the refinement's variance. A newer demand supersedes whatever
//! stages of an older one have not begun.

use std::{
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
};

use anyhow::{Context as _, Result};
use druggie_engine::{
    ensemble::{Budget, Case, Raw, Reading, Streams, budget, companions, simulate},
    model::Model,
    posterior::Posterior,
};
use eternalist_apps::{
    NativeWake,
    responsiveness::{SupersedingReceiver, SupersedingSender, superseding_channel},
};

use crate::casebook::Window;

const PREVIEW: usize = 512;
const REFINED: usize = 4096;
const APPORTIONED: usize = 1024;

pub struct Demand {
    /// Which state of the Casebook this asks about.
    pub serial: u64,
    /// The span of time the case's grid covers.
    pub window: Window,
    pub case: Case,
}

/// One value for each Reading.
pub struct Readings<T> {
    amount: T,
    concentration: T,
}

impl<T> Readings<T> {
    fn each(mut of: impl FnMut(Reading) -> T) -> Self {
        Self {
            amount: of(Reading::Amount),
            concentration: of(Reading::Concentration),
        }
    }

    pub fn of(&self, reading: Reading) -> &T {
        match reading {
            Reading::Amount => &self.amount,
            Reading::Concentration => &self.concentration,
        }
    }
}

/// One substance's bands: per grid time, the quantiles of the ensemble.
pub type Bands = Readings<Vec<[f32; 5]>>;

/// One substance's budgets: per grid time, what its spread is made of where
/// the Twins differ.
pub type Budgets = Readings<Vec<Option<Budget>>>;

/// What the ensemble says about one case.
pub struct Outlook {
    pub serial: u64,
    /// The span of time the grid covers, with the anchor its hours are told from.
    pub window: Window,
    /// The hours the bands are read at.
    pub grid: Vec<f64>,
    /// Per substance, in ledger order.
    pub bands: Vec<Bands>,
    pub pressure: Vec<f32>,
    pub twins: usize,
    /// Per substance, in ledger order; absent until the last stage.
    pub budget: Option<Vec<Budgets>>,
}

pub struct Oracle {
    demands: Option<SupersedingSender<Demand>>,
    outlooks: Receiver<Outlook>,
    thread: Option<JoinHandle<()>>,
}

fn bands(model: &Model, raw: &Raw) -> Vec<Bands> {
    (0..model.substances())
        .map(|substance| Readings::each(|reading| raw.bands(reading, substance)))
        .collect()
}

/// Answer demands until none can come, yielding to a newer demand between
/// stages.
fn serve(
    model: &Model,
    posterior: &Posterior,
    demands: &SupersedingReceiver<Demand>,
    outlooks: &Sender<Outlook>,
    wake: &NativeWake,
) {
    let mut pending = demands.recv().ok();
    while let Some(demand) = pending.take() {
        let publish = |twins: usize, raw: &Raw, budget: Option<Vec<Budgets>>| {
            let sent = outlooks.send(Outlook {
                serial: demand.serial,
                window: demand.window,
                grid: demand.case.grid.clone(),
                bands: bands(model, raw),
                pressure: raw.pressure_curve(),
                twins,
                budget,
            });
            let _woken = wake.request_repaint();
            sent.is_ok()
        };
        let run = |twins: usize, streams: Streams| {
            simulate(model, posterior, &demand.case, twins, streams)
        };
        let newer = || demands.try_recv().ok();
        let alive = publish(PREVIEW, &run(PREVIEW, Streams::BASE), None);
        pending = newer();
        if !alive {
            return;
        }
        if pending.is_none() {
            let refined = run(REFINED, Streams::BASE);
            let alive = publish(REFINED, &refined, None);
            pending = newer();
            if !alive {
                return;
            }
            if pending.is_none() {
                let base = run(APPORTIONED, Streams::BASE);
                let others = companions().map(|streams| run(APPORTIONED, streams));
                let shares = (0..model.substances())
                    .map(|substance| {
                        Readings::each(|reading| budget(&base, &others, reading, substance))
                    })
                    .collect();
                if !publish(REFINED, &refined, Some(shares)) {
                    return;
                }
                pending = newer();
            }
        }
        if pending.is_none() {
            pending = demands.recv().ok();
        }
    }
}

impl Oracle {
    pub fn raise(
        ctx: &egui::Context,
        model: Arc<Model>,
        posterior: Arc<Posterior>,
    ) -> Result<Self> {
        let (demands, work) = superseding_channel::<Demand>();
        let (publish, outlooks) = channel();
        let wake = NativeWake::from_context(ctx);
        let thread = thread::Builder::new()
            .name("druggie-oracle".to_owned())
            .spawn(move || serve(&model, &posterior, &work, &publish, &wake))
            .context("raise the oracle thread")?;
        Ok(Self {
            demands: Some(demands),
            outlooks,
            thread: Some(thread),
        })
    }

    /// Ask about a case, superseding any demand not yet begun.
    pub fn ask(&self, demand: Demand) {
        if let Some(demands) = &self.demands {
            // A fallen oracle is reported by the thread's panic, not here.
            let _superseded = demands.offer(demand);
        }
    }

    /// The newest outlook that has arrived, if any has.
    pub fn take(&self) -> Option<Outlook> {
        self.outlooks.try_iter().last()
    }
}

impl Drop for Oracle {
    fn drop(&mut self) {
        // Closing the mailbox ends the worker's wait; the worker finishes the
        // stage in hand and returns.
        drop(self.demands.take());
        if let Some(thread) = self.thread.take() {
            let _joined = thread.join();
        }
    }
}
