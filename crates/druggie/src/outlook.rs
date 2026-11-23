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

const PREVIEW: usize = 512;
const REFINED: usize = 4096;
const APPORTIONED: usize = 1024;

pub struct Demand {
    /// Which state of the Casebook this asks about.
    pub serial: u64,
    pub case: Case,
}

/// One substance's bands: per grid time, the quantiles of the ensemble.
pub struct Bands {
    pub amount: Vec<[f32; 5]>,
    pub concentration: Vec<[f32; 5]>,
}

impl Bands {
    pub fn of(&self, reading: Reading) -> &[[f32; 5]] {
        match reading {
            Reading::Amount => &self.amount,
            Reading::Concentration => &self.concentration,
        }
    }
}

/// What the ensemble says about one case.
pub struct Outlook {
    pub serial: u64,
    /// The hours the bands are read at.
    pub grid: Vec<f64>,
    /// Per substance, in ledger order.
    pub bands: Vec<Bands>,
    pub twins: usize,
    /// Per substance, the budget of its amount at each grid time; absent
    /// until the last stage.
    pub budget: Option<Vec<Vec<Budget>>>,
}

pub struct Oracle {
    demands: Option<SupersedingSender<Demand>>,
    outlooks: Receiver<Outlook>,
    thread: Option<JoinHandle<()>>,
}

fn bands(model: &Model, raw: &Raw) -> Vec<Bands> {
    (0..model.substances())
        .map(|substance| Bands {
            amount: raw.bands(Reading::Amount, substance),
            concentration: raw.bands(Reading::Concentration, substance),
        })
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
        let publish = |twins: usize, raw: &Raw, budget: Option<Vec<Vec<Budget>>>| {
            let sent = outlooks.send(Outlook {
                serial: demand.serial,
                grid: demand.case.grid.clone(),
                bands: bands(model, raw),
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
                    .map(|substance| budget(&base, &others, Reading::Amount, substance))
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
