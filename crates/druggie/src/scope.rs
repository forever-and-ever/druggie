//! The Scope: what remains in the body over time, drawn as a phosphor
//! instrument. Each substance is a Trace, its median bright and its spread a
//! band; the Reticle reads every Trace at the moment under the pointer.

use std::{ops::Range, sync::Arc};

use brass_poolrooms::chrome;
use druggie_engine::ensemble::{Budget, Reading};
use egui::{
    Align2, Color32, FontFamily, Galley, Mesh, Pos2, Rect, Sense, Shape, Stroke, Vec2, pos2, vec2,
};
use jiff::{Timestamp, tz::TimeZone};

use crate::{
    casebook::{Entry, Window},
    outlook::Outlook,
};

/// The phosphors, one per substance in ledger order. Every pair stays apart
/// to an eye without red cones or without green: no closer than 0.13 in
/// Oklab under Machado's simulation of protanopia and of deuteranopia. A new
/// phosphor keeps that distance from the rest.
const PHOSPHORS: [Color32; 4] = [
    Color32::from_rgb(255, 186, 73),
    Color32::from_rgb(96, 255, 198),
    Color32::from_rgb(255, 102, 140),
    Color32::from_rgb(120, 196, 255),
];
const TUBE: Color32 = Color32::from_rgb(5, 11, 11);
const GRATICULE: Color32 = Color32::from_rgb(64, 110, 100);
const LEGEND: Color32 = Color32::from_rgb(118, 184, 162);
const SCANLINE: Color32 = Color32::from_black_alpha(44);
const RIM: Color32 = Color32::from_black_alpha(84);
const GRAIN: Color32 = Color32::from_rgb(190, 255, 225);
/// Square points of tube to one fleck of grain, and the most flecks drawn.
const GRAIN_SPARSITY: f32 = 640.0;
const GRAIN_MOST: f32 = 2000.0;
/// The height of one row of a readout, in sizes of its type.
const PITCH: f32 = 1.4;
/// The rows an [`Apportionment`] takes: a title, the bar, and two of names.
const BUDGET_ROWS: f32 = 4.0;
/// The side of a share's swatch and the inset of its name, in rows.
const SWATCH: f32 = 0.5;
const INSET: f32 = 0.75;

/// The phosphor of a substance, by its ledger position.
pub const fn phosphor(substance: usize) -> Color32 {
    PHOSPHORS[substance % PHOSPHORS.len()]
}

fn faint(colour: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(colour.r(), colour.g(), colour.b(), alpha)
}

/// A well-mixed word from `seed`: the finaliser of Steele, Lea and Flood's
/// `SplitMix64`.
const fn scatter(seed: u64) -> u64 {
    let mut word = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    word = (word ^ (word >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    word = (word ^ (word >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    word ^ (word >> 31)
}

/// The glass over what the phosphor drew: a rim that falls into shadow, a
/// dark line on every third row of device pixels, and a still grain that
/// reshuffles whenever the picture is redrawn from new numbers.
fn glass(painter: &egui::Painter, tube: Rect, pixels_per_point: f32, picture: u64) {
    let mut mesh = Mesh::default();
    let core = tube.shrink(0.3 * tube.width().min(tube.height()));
    for (corners, colour) in [(tube, RIM), (core, Color32::TRANSPARENT)] {
        for corner in [
            corners.left_top(),
            corners.right_top(),
            corners.right_bottom(),
            corners.left_bottom(),
        ] {
            mesh.colored_vertex(corner, colour);
        }
    }
    for side in 0..4 {
        let next = (side + 1) % 4;
        mesh.add_triangle(side, next, 4 + side);
        mesh.add_triangle(next, 4 + next, 4 + side);
    }

    let pixel = pixels_per_point.recip();
    let pitch = (3.0 * pixels_per_point).round().max(3.0) * pixel;
    let thickness = pixels_per_point.round().max(1.0) * pixel;
    let mut row = (tube.top() * pixels_per_point).ceil() * pixel;
    while row + thickness <= tube.bottom() {
        mesh.add_colored_rect(
            Rect::from_min_max(pos2(tube.left(), row), pos2(tube.right(), row + thickness)),
            SCANLINE,
        );
        row += pitch;
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a fleck count is a small positive whole number"
    )]
    let flecks = (tube.area() / GRAIN_SPARSITY).min(GRAIN_MOST) as u64;
    for fleck in 0..flecks {
        let word = scatter(picture.wrapping_mul(0x0001_0000_0001).wrapping_add(fleck));
        #[expect(
            clippy::cast_possible_truncation,
            reason = "each sixteen bits of the word is taken as one fraction"
        )]
        let [across, down, glow] =
            [0, 16, 32].map(|shift| f32::from((word >> shift) as u16) / 65_536.0);
        mesh.add_colored_rect(
            Rect::from_min_size(
                pos2(
                    tube.left() + across * tube.width(),
                    tube.top() + down * tube.height(),
                ),
                vec2(thickness, thickness),
            ),
            GRAIN.gamma_multiply(0.03 + 0.11 * glow),
        );
    }
    painter.add(Shape::mesh(mesh));
}

/// The unit a reading is written in.
const fn unit(reading: Reading) -> &'static str {
    match reading {
        Reading::Amount => "mg",
        Reading::Concentration => "mg/L",
    }
}

/// A value to the decimal places its reading is read to: one more below ten.
fn figure(value: f32, reading: Reading) -> String {
    let places = match reading {
        Reading::Amount => 0,
        Reading::Concentration => 1,
    } + usize::from(value < 10.0);
    format!("{value:.places$}")
}

/// A band in words: its median with the unit, then its outer bounds.
pub fn written(band: [f32; 5], reading: Reading) -> String {
    let [low, _, median, _, high] = band.map(|value| figure(value, reading));
    format!("{median} {}  [{low} to {high}]", unit(reading))
}

/// The narrowest span the Scope shows, in hours.
const MIN_SPAN_H: f64 = 1.0;
/// The widest: the most the Settings can ask for.
const MAX_SPAN_H: f64 = *crate::configuration::BACK.end() + *crate::configuration::AHEAD.end();
/// Zoom per point of wheel travel, as a natural logarithm.
const WHEEL_RATE: f64 = 0.005;
/// Hours before the earliest intake that the Scope may be steered to.
const LEAD_H: f64 = 24.0;

/// Where the Scope is pointed: at home, following the present, or displaced
/// to a window that holds its place in time.
#[derive(Clone, Copy, Default)]
pub struct Viewport(Option<Window>);

/// The span of time the Scope may be steered within.
#[derive(Clone, Copy)]
pub struct Limits(Window);

impl Limits {
    pub fn new(home: Window, now: Timestamp, earliest: Option<Timestamp>) -> Self {
        let left_h = earliest.map_or(home.left_h, |at| home.left_h.min(home.hours(at) - LEAD_H));
        let right_h = home.hours(now) + *crate::configuration::AHEAD.end();
        Self(Window {
            left_h,
            span_h: right_h - left_h,
            ..home
        })
    }

    fn fit(self, mut window: Window) -> Window {
        let bounds = self.0.rebased(window.anchor);
        if window.span_h <= bounds.span_h {
            window.left_h = window.left_h.clamp(
                bounds.left_h,
                (bounds.right_h() - window.span_h).max(bounds.left_h),
            );
        }
        window
    }
}

impl Viewport {
    fn window(self, home: Window) -> Window {
        self.0.unwrap_or(home)
    }

    pub fn displaced(self) -> Option<Window> {
        self.0
    }

    pub fn home(&mut self) {
        self.0 = None;
    }

    /// Narrow the span by `factor`, holding the instant `pivot` of the way
    /// across it in place.
    fn zoom(&mut self, home: Window, limits: Limits, factor: f64, pivot: f64) {
        if factor.is_finite() && factor > 0.0 && (factor - 1.0).abs() > f64::EPSILON {
            let before = self.window(home);
            let span_h =
                (before.span_h / factor).clamp(MIN_SPAN_H, MAX_SPAN_H.min(limits.0.span_h));
            self.steer(
                before,
                limits,
                Window {
                    left_h: before.left_h + pivot * (before.span_h - span_h),
                    span_h,
                    ..before
                },
            );
        }
    }

    /// Move later by `fraction` of the span.
    fn pan(&mut self, home: Window, limits: Limits, fraction: f64) {
        if fraction.is_finite() && fraction != 0.0 {
            let before = self.window(home);
            self.steer(
                before,
                limits,
                Window {
                    left_h: before.left_h + before.span_h * fraction,
                    ..before
                },
            );
        }
    }

    fn steer(&mut self, before: Window, limits: Limits, window: Window) {
        let fitted = limits.fit(window);
        if fitted != before {
            self.0 = Some(fitted);
        }
    }
}

/// The window simulated for a displaced view: the view with a margin either
/// side, so that small moves need no new run.
pub fn coverage(window: Window) -> Window {
    let span_h = (2.0 * window.span_h).min(MAX_SPAN_H);
    Window {
        left_h: window.left_h - (span_h - window.span_h) / 2.0,
        span_h,
        ..window
    }
}

pub struct Scope<'a> {
    pub home: Window,
    pub limits: Limits,
    pub now: Timestamp,
    pub home_outlook: Option<&'a Outlook>,
    pub displaced_outlook: Option<&'a Outlook>,
    pub serial: u64,
    pub zone: &'a TimeZone,
    /// Per substance: its abbreviation and whether its Trace is drawn.
    pub traces: &'a [(&'a str, bool)],
    pub reading: Reading,
    pub intakes: &'a [Entry],
}

struct Frame {
    plot: Rect,
    window: Window,
    ceiling: f32,
}

struct Samples<'a> {
    outlook: &'a Outlook,
    /// The Outlook's anchor on the frame's clock.
    offset_h: f64,
    near: Range<usize>,
}

impl<'a> Samples<'a> {
    fn new(outlook: &'a Outlook, window: Window) -> Option<Self> {
        let on_grid = window.rebased(outlook.window.anchor);
        let first = outlook.grid.partition_point(|&hour| hour < on_grid.left_h);
        let past = outlook
            .grid
            .partition_point(|&hour| hour <= on_grid.right_h());
        if first == outlook.grid.len() || past == 0 {
            return None;
        }
        // Keep one sample outside each edge for segments crossing the clip.
        let near = first.saturating_sub(1)..(past + 1).min(outlook.grid.len());
        Some(Self {
            outlook,
            offset_h: window.hours(outlook.window.anchor),
            near,
        })
    }
}

impl Frame {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "screen coordinates are single precision"
    )]
    fn x(&self, hours: f64) -> f32 {
        self.plot.left()
            + self.plot.width() * ((hours - self.window.left_h) / self.window.span_h) as f32
    }

    fn y(&self, value: f32) -> f32 {
        self.plot.bottom() - self.plot.height() * (value / self.ceiling).clamp(0.0, 1.0)
    }

    fn hours(&self, x: f32) -> f64 {
        self.window.left_h
            + self.window.span_h * f64::from((x - self.plot.left()) / self.plot.width())
    }
}

/// The least of 1, 2 or 5 times a power of ten that divides `span` into at
/// most `most` parts.
fn stride(span: f32, most: f32) -> f32 {
    let rough = span / most;
    let decade = 10.0_f32.powf(rough.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|step| step * decade)
        .find(|step| *step >= rough)
        .unwrap_or(10.0 * decade)
}

impl Scope<'_> {
    pub fn show(
        self,
        ui: &mut egui::Ui,
        viewport: &mut Viewport,
        back_to_now: impl FnOnce(&mut egui::Ui) -> bool,
    ) {
        let arena = ui.available_rect_before_wrap();
        let _arena = ui.allocate_rect(arena, Sense::hover());
        let painter = ui.painter_at(arena);
        painter.rect_filled(arena, 2.0, TUBE);
        painter.rect_stroke(
            arena,
            2.0,
            Stroke::new(1.0, chrome::EDGE_STRONG),
            egui::StrokeKind::Inside,
        );
        let font = chrome::spatial_font(ui.ctx(), 11.0, FontFamily::Proportional);
        let plot = Rect::from_min_max(arena.min + vec2(58.0, 14.0), arena.max - vec2(16.0, 30.0));
        if !plot.is_positive() {
            return;
        }
        let response = ui.interact(plot, ui.id().with("scope-plot"), Sense::click_and_drag());
        self.steer(ui, &response, viewport, plot);
        let window = viewport.window(self.home);
        let outlook = if viewport.displaced().is_some() {
            [self.home_outlook, self.displaced_outlook]
                .into_iter()
                .flatten()
                .max_by(|a, b| {
                    a.window
                        .overlap(window)
                        .total_cmp(&b.window.overlap(window))
                        .then(a.serial.cmp(&b.serial))
                })
        } else {
            self.home_outlook
        };
        let samples = outlook.and_then(|outlook| Samples::new(outlook, window));
        let shown: Vec<usize> = (0..self.traces.len())
            .filter(|&substance| self.traces[substance].1)
            .collect();
        let peak = samples.as_ref().map_or(0.0, |samples| {
            shown
                .iter()
                .flat_map(|&substance| {
                    &samples.outlook.bands[substance].of(self.reading)[samples.near.clone()]
                })
                .map(|band| band[4])
                .fold(0.0, f32::max)
        });
        let floor = match self.reading {
            Reading::Amount => 50.0,
            Reading::Concentration => 1.0,
        };
        let step = stride(peak.max(floor) * 1.08, 5.0);
        let frame = Frame {
            plot,
            window,
            ceiling: (peak.max(floor) * 1.08 / step).ceil() * step,
        };

        self.graticule(&painter, &frame, step, &font);
        let clipped = painter.with_clip_rect(plot);
        if let Some(samples) = &samples {
            for &substance in &shown {
                self.trace(&clipped, &frame, samples, substance);
            }
        } else if outlook.is_none() {
            painter.text(
                plot.center(),
                Align2::CENTER_CENTER,
                "ESTIMATING",
                font.clone(),
                LEGEND,
            );
        }
        for entry in self.intakes {
            let x = frame.x(window.hours(entry.at));
            if plot.x_range().contains(x) {
                let base = pos2(x, plot.bottom());
                clipped.add(Shape::convex_polygon(
                    vec![
                        base + vec2(-4.0, 0.0),
                        base + vec2(4.0, 0.0),
                        base + vec2(0.0, -8.0),
                    ],
                    PHOSPHORS[0],
                    Stroke::NONE,
                ));
            }
        }
        let now = frame.x(window.hours(self.now));
        if plot.x_range().contains(now) {
            clipped.extend(Shape::dashed_line(
                &[pos2(now, plot.top()), pos2(now, plot.bottom())],
                Stroke::new(1.0, chrome::TEXT),
                6.0,
                4.0,
            ));
            let (x, align) = if now + 36.0 <= plot.right() {
                (now + 4.0, Align2::LEFT_TOP)
            } else {
                (now - 4.0, Align2::RIGHT_TOP)
            };
            painter.text(
                pos2(x, plot.top()),
                align,
                "NOW",
                font.clone(),
                chrome::TEXT,
            );
        }
        let picture = outlook.map_or(0, |outlook| {
            outlook.serial
                ^ (outlook.twins as u64).rotate_left(32)
                ^ u64::from(outlook.budget.is_some())
        });
        glass(&painter, arena, ui.ctx().pixels_per_point(), picture);
        if let Some(samples) = &samples
            && !response.dragged()
            && let Some(pointer) = response.hover_pos()
            && plot.contains(pointer)
        {
            // The Reticle is read, not glanced at: it is set as large as the
            // inspector's own readings.
            let readout = chrome::TypeRole::Label.proportional(ui.style());
            self.reticle(&clipped, &frame, samples, &shown, pointer, &readout);
        }
        if viewport.displaced().is_some() {
            let shelf = Rect::from_min_max(
                plot.left_top() + vec2(8.0, 18.0),
                plot.right_top() + vec2(-8.0, 46.0),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("scope-back-to-now")
                    .max_rect(shelf)
                    .layout(egui::Layout::right_to_left(egui::Align::Min)),
            );
            if back_to_now(&mut child) {
                viewport.home();
                ui.ctx().request_repaint();
            }
        }
    }

    fn steer(&self, ui: &egui::Ui, response: &egui::Response, viewport: &mut Viewport, plot: Rect) {
        let primary = egui::PointerButton::Primary;
        if response.double_clicked_by(primary) {
            viewport.home();
            return;
        }
        if response.contains_pointer() {
            let (scroll, touch, zoom, pointer) = ui.ctx().input_mut(|input| {
                (
                    std::mem::take(&mut input.smooth_scroll_delta),
                    input.multi_touch(),
                    input.zoom_delta(),
                    input.pointer.hover_pos(),
                )
            });
            if let Some(pointer) = touch.map(|touch| touch.center_pos).or(pointer) {
                let pivot = f64::from(((pointer.x - plot.left()) / plot.width()).clamp(0.0, 1.0));
                let wheel = if touch.is_some() {
                    0.0
                } else {
                    f64::from(scroll.y)
                };
                let factor = (WHEEL_RATE * wheel).exp() * f64::from(zoom);
                viewport.zoom(self.home, self.limits, factor, pivot);
            }
            if touch.is_none() {
                viewport.pan(self.home, self.limits, -f64::from(scroll.x / plot.width()));
            }
        }
        let held = response.dragged_by(primary);
        let drag = if held && response.drag_started() {
            ui.input(|input| input.pointer.total_drag_delta())
                .unwrap_or_default()
        } else if held || response.drag_stopped_by(primary) {
            ui.input(|input| input.pointer.delta())
        } else {
            Vec2::ZERO
        };
        viewport.pan(self.home, self.limits, -f64::from(drag.x / plot.width()));
        if held {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
    }

    fn graticule(&self, painter: &egui::Painter, frame: &Frame, step: f32, font: &egui::FontId) {
        let plot = frame.plot;
        let dashed = |from: Pos2, to: Pos2| {
            painter.extend(Shape::dashed_line(
                &[from, to],
                Stroke::new(1.0, faint(GRATICULE, 150)),
                2.0,
                5.0,
            ));
        };
        let mut level = 0.0;
        while level <= frame.ceiling {
            let y = frame.y(level);
            dashed(pos2(plot.left(), y), pos2(plot.right(), y));
            painter.text(
                pos2(plot.left() - 8.0, y),
                Align2::RIGHT_CENTER,
                match self.reading {
                    Reading::Amount => format!("{level:.0}"),
                    Reading::Concentration => format!("{level:.1}"),
                },
                font.clone(),
                LEGEND,
            );
            level += step;
        }
        painter.text(
            pos2(plot.left() - 8.0, plot.top() - 12.0),
            Align2::RIGHT_CENTER,
            unit(self.reading),
            font.clone(),
            LEGEND,
        );
        let window = frame.window;
        let label_width = painter
            .layout_no_wrap("WED 00:00".into(), font.clone(), LEGEND)
            .size()
            .x;
        let minimum = 3600.0 * window.span_h * f64::from((label_width + 18.0) / plot.width());
        let every = [
            60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0, 7200.0, 10_800.0, 21_600.0, 43_200.0,
            86_400.0, 172_800.0, 345_600.0, 691_200.0,
        ]
        .into_iter()
        .find(|&seconds| seconds >= minimum)
        .unwrap_or(691_200.0);
        let anchor = window.anchor.to_zoned_datetime(self.zone.clone());
        let clock = f64::from(anchor.hour()) * 3600.0
            + f64::from(anchor.minute()) * 60.0
            + f64::from(anchor.second());
        let phase = clock + f64::from(anchor.subsec_nanosecond()) * 1e-9;
        let zoned_tick =
            |tick: f64| anchor.checked_add(jiff::SignedDuration::from_secs_f64(tick - clock));
        let mut tick = ((window.left_h * 3600.0 + phase) / every).ceil() * every;
        let mut prior = zoned_tick(tick - every).ok().map(|at| at.date());
        while tick <= window.right_h().mul_add(3600.0, phase) {
            let hour = (tick - phase) / 3600.0;
            let x = frame.x(hour);
            dashed(pos2(x, plot.top()), pos2(x, plot.bottom()));
            if let Ok(instant) = zoned_tick(tick) {
                let date = instant.date();
                let label = if prior == Some(date) {
                    instant.strftime("%H:%M").to_string()
                } else {
                    instant.strftime("%a %H:%M").to_string().to_uppercase()
                };
                prior = Some(date);
                let galley = painter.layout_no_wrap(label, font.clone(), LEGEND);
                let half = galley.size().x / 2.0;
                let edge = painter.clip_rect();
                let x = (x - half)
                    .min(edge.right() - 2.0 * half - 2.0)
                    .max(edge.left());
                painter.galley(pos2(x, plot.bottom() + 8.0), galley, LEGEND);
            }
            tick += every;
        }
        painter.rect_stroke(
            plot,
            0.0,
            Stroke::new(1.0, faint(GRATICULE, 210)),
            egui::StrokeKind::Inside,
        );
    }

    fn trace(
        &self,
        painter: &egui::Painter,
        frame: &Frame,
        samples: &Samples<'_>,
        substance: usize,
    ) {
        let outlook = samples.outlook;
        let colour = phosphor(substance);
        let dim = if outlook.serial == self.serial {
            1.0
        } else {
            0.45
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an alpha scaled by a factor in the unit interval stays a byte"
        )]
        let lit = |alpha: u8| faint(colour, (f32::from(alpha) * dim) as u8);
        let bands = outlook.bands[substance].of(self.reading);
        let curve = |level: usize| -> Vec<Pos2> {
            samples
                .near
                .clone()
                .map(|index| {
                    pos2(
                        frame.x(outlook.grid[index] + samples.offset_h),
                        frame.y(bands[index][level]),
                    )
                })
                .collect()
        };
        let ribbon = |lower: &[Pos2], upper: &[Pos2], alpha: u8| {
            let mut mesh = Mesh::default();
            for (low, high) in lower.iter().zip(upper) {
                mesh.colored_vertex(*low, lit(alpha));
                mesh.colored_vertex(*high, lit(alpha));
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a ribbon has a few thousand vertices"
            )]
            for pair in 0..lower.len().saturating_sub(1) as u32 {
                let corner = 2 * pair;
                mesh.add_triangle(corner, corner + 1, corner + 2);
                mesh.add_triangle(corner + 1, corner + 3, corner + 2);
            }
            painter.add(Shape::mesh(mesh));
        };
        let [outer_low, inner_low, median, inner_high, outer_high] = [0, 1, 2, 3, 4].map(curve);
        ribbon(&outer_low, &outer_high, 16);
        ribbon(&inner_low, &inner_high, 30);
        for edge in [&outer_low, &outer_high] {
            painter.extend(Shape::dashed_line(
                edge,
                Stroke::new(1.0, lit(120)),
                5.0,
                4.0,
            ));
        }
        // The median is stroked three times, widest and faintest first: the
        // bloom of a bright line on a tube.
        for (width, alpha) in [(7.0, 18), (3.5, 60), (1.6, 255)] {
            painter.add(Shape::line(median.clone(), Stroke::new(width, lit(alpha))));
        }
    }

    fn reticle(
        &self,
        painter: &egui::Painter,
        frame: &Frame,
        samples: &Samples<'_>,
        shown: &[usize],
        pointer: Pos2,
        font: &egui::FontId,
    ) {
        let plot = frame.plot;
        let hour = frame.hours(pointer.x);
        let outlook = samples.outlook;
        let on_grid = hour - samples.offset_h;
        let grid = &outlook.grid;
        if !grid
            .first()
            .zip(grid.last())
            .is_some_and(|(&first, &last)| (first..=last).contains(&on_grid))
        {
            return;
        }
        let high = grid.partition_point(|&sample| sample < on_grid).max(1);
        let low = high - 1;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "bands are single precision"
        )]
        let mixing = ((on_grid - grid[low]) / (grid[high] - grid[low])) as f32;
        let at = if mixing < 0.5 { low } else { high };
        let x = pointer.x;
        painter.line_segment(
            [pos2(x, plot.top()), pos2(x, plot.bottom())],
            Stroke::new(1.0, faint(chrome::TEXT, 150)),
        );
        let pitch = (PITCH * font.size).round();
        let set =
            |text: String, colour: Color32| painter.layout_no_wrap(text, font.clone(), colour);
        let mut lines = Vec::new();
        if let Some(at) = frame.window.instant(hour) {
            let instant = at.to_zoned_datetime(self.zone.clone());
            lines.push(set(
                instant.strftime("%a %H:%M").to_string().to_uppercase(),
                chrome::TEXT,
            ));
        }
        for &substance in shown {
            let bands = outlook.bands[substance].of(self.reading);
            let band = std::array::from_fn(|level| {
                (bands[high][level] - bands[low][level]).mul_add(mixing, bands[low][level])
            });
            painter.circle_filled(pos2(x, frame.y(band[2])), 3.5, phosphor(substance));
            lines.push(set(
                format!(
                    "{} {}",
                    self.traces[substance].0,
                    written(band, self.reading)
                ),
                phosphor(substance),
            ));
        }
        let budget = shown.first().and_then(|&substance| {
            let budget = outlook.budget.as_ref()?[substance].of(self.reading)[at]?;
            Some(Apportionment::set(
                painter,
                font,
                self.traces[substance].0,
                budget,
            ))
        });
        #[expect(
            clippy::cast_precision_loss,
            reason = "a readout has a handful of lines"
        )]
        let rows = lines.len() as f32 + if budget.is_some() { BUDGET_ROWS } else { 0.0 };
        // The card is as wide as what it says, whatever the size of its type.
        let inner = lines
            .iter()
            .map(|line| line.size().x)
            .chain(budget.as_ref().map(|budget| budget.width(pitch)))
            .fold(0.0, f32::max);
        let (width, height) = (inner + 16.0, pitch * rows + 12.0);
        let corner = pos2(
            if x + 14.0 + width < plot.right() {
                x + 14.0
            } else {
                x - 14.0 - width
            },
            // Not a clamp: a plot shorter than the card keeps the card's top.
            (pointer.y - height / 2.0)
                .min(plot.bottom() - height - 4.0)
                .max(plot.top() + 4.0),
        );
        let card = Rect::from_min_size(corner, vec2(width, height));
        painter.rect_filled(card, 2.0, faint(TUBE, 235));
        painter.rect_stroke(
            card,
            2.0,
            Stroke::new(1.0, faint(GRATICULE, 200)),
            egui::StrokeKind::Inside,
        );
        let mut line = card.min + vec2(8.0, 6.0);
        for galley in lines {
            painter.galley(line, galley, chrome::TEXT);
            line.y += pitch;
        }
        if let Some(budget) = budget {
            budget.paint(painter, line, inner, pitch);
        }
    }
}

/// The names and tints of a budget's four shares, in the order they stack:
/// from what holds of everyone to what holds of one day. The tints are one
/// hue at four lightnesses, so that no share wears a phosphor and their
/// order needs no colour vision.
const SHARES: [(&str, Color32); 4] = [
    ("EVIDENCE", Color32::from_rgb(213, 243, 232)),
    ("YOU", Color32::from_rgb(165, 194, 183)),
    ("PRODUCT", Color32::from_rgb(119, 147, 137)),
    ("OCCASION", Color32::from_rgb(76, 103, 94)),
];

/// What the spread of one Trace is made of, set for a readout in
/// [`BUDGET_ROWS`] rows: a title, a bar split by share, and every share by
/// name, two to a row.
struct Apportionment {
    title: Arc<Galley>,
    /// Each share with its name, in the order of [`SHARES`].
    shares: [(f32, Arc<Galley>); 4],
}

impl Apportionment {
    fn set(painter: &egui::Painter, font: &egui::FontId, trace: &str, budget: Budget) -> Self {
        let set = |text: String| painter.layout_no_wrap(text, font.clone(), LEGEND);
        let shares = [
            budget.evidence,
            budget.person,
            budget.product,
            budget.occasion,
        ];
        Self {
            title: set(format!("{trace} RANGE COMES FROM")),
            shares: std::array::from_fn(|share| {
                let (name, _) = SHARES[share];
                let share = shares[share];
                (share, set(format!("{name} {:.0}%", 100.0 * share)))
            }),
        }
    }

    /// The least width that holds the title, and two names side by side,
    /// each in half the width with a row's breadth after it.
    fn width(&self, pitch: f32) -> f32 {
        let name = self
            .shares
            .iter()
            .map(|(_, name)| name.size().x)
            .fold(0.0, f32::max);
        self.title
            .size()
            .x
            .max(2.0 * (INSET * pitch + name + pitch))
    }

    fn paint(self, painter: &egui::Painter, corner: Pos2, width: f32, pitch: f32) {
        painter.galley(corner, self.title, LEGEND);
        let bar = Rect::from_min_size(
            corner + vec2(0.0, (1.0 + SWATCH / 2.0) * pitch),
            vec2(width, SWATCH * pitch),
        );
        let cells = [(0.0, 2.0), (0.5, 2.0), (0.0, 3.0), (0.5, 3.0)];
        let mut left = bar.left();
        for (((share, name), (_, tint)), (across, down)) in
            self.shares.into_iter().zip(SHARES).zip(cells)
        {
            let span = bar.width() * share;
            painter.rect_filled(
                Rect::from_min_size(pos2(left, bar.top()), vec2(span, bar.height())),
                0.0,
                tint,
            );
            left += span;
            let cell = corner + vec2(across * width, down * pitch);
            let swatch = Vec2::splat(SWATCH * pitch);
            painter.rect_filled(
                Rect::from_min_size(cell + vec2(0.0, (name.size().y - swatch.y) / 2.0), swatch),
                0.0,
                tint,
            );
            painter.galley(cell + vec2(INSET * pitch, 0.0), name, LEGEND);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_pivot_until_it_hits_a_bound() -> Result<(), jiff::Error> {
        let now = Timestamp::UNIX_EPOCH;
        let home = Window {
            anchor: now,
            left_h: -12.0,
            span_h: 36.0,
        };
        let limits = Limits::new(home, now, Some(Timestamp::from_second(-96 * 3600)?));
        let mut view = Viewport::default();
        let pivot = 0.7;
        let close = |actual: f64, wanted: f64| {
            assert!(
                (actual - wanted).abs() < 1e-9,
                "got {actual}, want {wanted}"
            );
        };

        view.zoom(home, limits, 1e6, pivot);
        let narrow = view.window(home);
        close(narrow.span_h, 1.0);
        close(
            narrow.left_h + pivot * narrow.span_h,
            home.left_h + pivot * home.span_h,
        );

        view.zoom(home, limits, 1e-6, 0.1);
        let wide = view.window(home);
        close(wide.span_h, 192.0);
        close(wide.right_h(), 96.0);

        view.pan(home, limits, -4.0);
        let early = view.window(home);
        close(early.left_h, -120.0);
        close(early.span_h, wide.span_h);
        Ok(())
    }
}
