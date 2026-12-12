//! The worker that turns a case into an Outlook, off the event loop.
//!
//! A demand is answered in stages: a quick preview, a refinement, then the
//! budget of the refinement's variance. A newer demand supersedes whatever
//! stages of an older one have not begun.

use std::{
    sync::Arc,
    thread::{self, JoinHandle},
};

use anyhow::{Context as _, Result};
use druggie_engine::{
    ensemble::{Budget, Case, Pairing, Raw, Reading, Streams, companions, simulate},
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
#[derive(Clone)]
pub struct Outlook {
    pub serial: u64,
    /// The span of time the grid covers, with the anchor its hours are told from.
    pub window: Window,
    /// The hours the bands are read at.
    pub grid: Arc<[f64]>,
    /// Per substance, in ledger order.
    pub bands: Arc<[Bands]>,
    pub pressure: Arc<[f32]>,
    /// Complete courses, not the number requested.
    pub twins: usize,
    pub missing: usize,
    pub unmatched: usize,
    /// Per substance, in ledger order; absent until the last stage.
    pub budget: Option<Arc<[Budgets]>>,
}

pub struct Oracle {
    demands: Option<SupersedingSender<Demand>>,
    outlooks: SupersedingReceiver<Outlook>,
    thread: Option<JoinHandle<()>>,
}

impl Outlook {
    fn summarize(demand: &Demand, model: &Model, raw: &Raw) -> Self {
        let twins = raw.completed();
        Self {
            serial: demand.serial,
            window: demand.window,
            grid: if twins == 0 {
                Arc::default()
            } else {
                demand.case.grid.as_slice().into()
            },
            bands: (0..model.substances())
                .map(|substance| Readings::each(|reading| raw.bands(reading, substance)))
                .collect(),
            pressure: raw.pressure_curve().into(),
            twins,
            missing: raw.twins() - twins,
            unmatched: 0,
            budget: None,
        }
    }
}

/// The two mailboxes retain only the newest demand and the newest answer.
fn serve(
    model: &Model,
    posterior: &Posterior,
    demands: &SupersedingReceiver<Demand>,
    outlooks: &SupersedingSender<Outlook>,
    wake: &NativeWake,
) {
    let publish = |outlook| {
        if outlooks.offer(outlook).is_err() {
            return false;
        }
        let _woken = wake.request_repaint();
        true
    };
    let mut pending = demands.recv().ok();
    while let Some(demand) = pending.take() {
        let mut superseded = || match demands.try_recv() {
            Ok(fresh) => {
                pending = Some(fresh);
                true
            }
            Err(error) => error.is_disconnected(),
        };
        let run = |twins, streams| simulate(model, posterior, &demand.case, twins, streams);
        let preview = Outlook::summarize(&demand, model, &run(PREVIEW, Streams::BASE));
        if !publish(preview) {
            return;
        }
        if superseded() {
            continue;
        }
        let base = run(REFINED, Streams::BASE);
        if superseded() {
            continue;
        }
        let mut outlook = Outlook::summarize(&demand, model, &base);
        if !publish(outlook.clone()) {
            return;
        }
        if outlook.twins >= 2 {
            // Draws are keyed by original Twin index; the refinement already
            // contains the base for these shorter companion runs.
            let [a, b, c] = companions();
            let mut companion = |stream| (!superseded()).then(|| run(APPORTIONED, stream));
            let mut run_all = || Some([companion(a)?, companion(b)?, companion(c)?]);
            let Some(others) = run_all() else {
                continue;
            };
            if superseded() {
                continue;
            }
            let paired = Pairing::new(&base, &others);
            outlook.unmatched = APPORTIONED - paired.completed();
            outlook.budget = Some(
                (0..model.substances())
                    .map(|substance| Readings::each(|reading| paired.budget(reading, substance)))
                    .collect(),
            );
            if !publish(outlook) {
                return;
            }
        }
        pending = demands.recv().ok();
    }
}

impl Oracle {
    pub fn raise(
        ctx: &egui::Context,
        model: Arc<Model>,
        posterior: Arc<Posterior>,
    ) -> Result<Self> {
        let (demands, work) = superseding_channel::<Demand>();
        let (publish, outlooks) = superseding_channel();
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
        self.outlooks.try_recv().ok()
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
