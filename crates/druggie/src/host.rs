use anyhow::Result;
use eternalist_apps::{Ingress, NativeApp, ProductIdentity, WindowSpec};
use std::time::Instant;

use crate::{app::Druggie, application_paths::PRODUCT};

pub fn run(ingress: Ingress, ctx: egui::Context) -> Result<()> {
    eternalist_apps::run_with(ingress, ctx, |ctx, _ingress| Druggie::open(ctx))
}

impl NativeApp for Druggie {
    const PRODUCT: ProductIdentity = PRODUCT;
    const RELEASE: &'static str = env!("CARGO_PKG_VERSION");
    const WINDOW: WindowSpec = WindowSpec::new("druggie", [1_440.0, 920.0]);

    fn draw(&mut self, ui: &mut egui::Ui) {
        self.pulse(ui);
    }

    fn service_deadline(&self, _now: Instant) -> Option<Instant> {
        self.deadline()
    }

    fn service_deadline_reached(&mut self, now: Instant) -> bool {
        self.service(now)
    }

    fn water(
        &mut self,
        ctx: &egui::Context,
        pixels_per_point: f32,
        tooltip_rects: &[egui::Rect],
    ) -> brass_poolrooms::water::Frame {
        self.water_frame(ctx, pixels_per_point, tooltip_rects)
    }

    #[cfg(feature = "egui-test")]
    type Observation = crate::app::Observation;

    #[cfg(feature = "egui-test")]
    fn observe(&self, _text_edit_focused: bool) -> Self::Observation {
        self.observe()
    }
}
