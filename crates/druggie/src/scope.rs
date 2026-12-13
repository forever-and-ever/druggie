//! The Scope: what remains in the body over time, drawn as a phosphor
//! instrument. Each substance is a Trace, its median bright and its spread a
//! band; the Reticle reads every Trace at the moment under the pointer.

use std::{ops::Range, sync::Arc};

use brass_poolrooms::chrome::{Pen, Phosphor, Screen, Sweep, Tube, TypeRole, Weight};
use druggie_engine::ensemble::{Budget, Reading};
use egui::{Align2, Galley, Pos2, Rect, Sense, Vec2, pos2, vec2};
use jiff::{Timestamp, tz::TimeZone};

use crate::{casebook::Window, outlook::Outlook};

/// The height of one row of a readout, in sizes of its type.
const PITCH: f32 = 1.4;
/// The rows an [`Apportionment`] takes: a title, the bar, and two of names.
const BUDGET_ROWS: f32 = 4.0;
/// The side of a share's swatch and the inset of its name, in rows.
const SWATCH: f32 = 0.5;
const INSET: f32 = 0.75;

/// A distinct phosphor for each supported Substance.
pub const fn phosphor(substance: usize) -> Phosphor {
    if substance == Phosphor::SWEEPS.len() {
        Phosphor::Pale
    } else {
        Phosphor::sweep(substance)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Scale {
    Exposure(Reading),
    Pressure,
}
impl Scale {
    fn band(self, outlook: &Outlook, substance: usize, at: usize) -> [f32; 5] {
        match self {
            Self::Exposure(read) => outlook.bands[substance].of(read)[at],
            Self::Pressure => [outlook.pressure[at]; 5],
        }
    }
}

/// The unit a reading is written in.
const fn unit(reading: Scale) -> &'static str {
    match reading {
        Scale::Pressure => "mmHg",
        Scale::Exposure(Reading::Amount) => "mg",
        Scale::Exposure(Reading::Concentration) => "mg/L",
    }
}

/// A value to the decimal places its reading is read to: one more below ten.
fn figure(value: f32, reading: Scale) -> String {
    let places = match reading {
        Scale::Pressure | Scale::Exposure(Reading::Amount) => 0,
        Scale::Exposure(Reading::Concentration) if value < 0.1 => 2,
        Scale::Exposure(Reading::Concentration) => 1,
    } + usize::from(value < 10.0);
    format!("{value:.places$}")
}

/// A band in words: its median with the unit, then its outer bounds.
pub fn written(band: [f32; 5], reading: Scale) -> String {
    if reading == Scale::Pressure {
        return format!("{:.1} mmHg", band[2]);
    }
    let [low, _, median, _, high] = band.map(|value| figure(value, reading));
    format!("{median} {}  [{low} to {high}]", unit(reading))
}

/// The narrowest span the Scope shows, in hours.
const MIN_SPAN_H: f64 = 1.0;
/// The widest dated view: the most the Settings can ask for.
const MAX_SPAN_H: f64 = *crate::configuration::BACK.end() + *crate::configuration::AHEAD.end();
/// Zoom per point of wheel travel, as a natural logarithm.
const WHEEL_RATE: f64 = 0.005;
/// Hours before the earliest intake that the Scope may be steered to.
const LEAD_H: f64 = 24.0;

/// Where the Scope is pointed: at home, following the present, or displaced
/// to a window that holds its place in time.
#[derive(Clone, Copy, Default)]
pub struct Viewport(Option<Window>);

/// The span of time the Scope may be steered within, and the widest view it
/// may take of it.
#[derive(Clone, Copy)]
pub struct Limits {
    bounds: Window,
    widest_h: f64,
}

impl Limits {
    /// About the present, back to a day before the earliest intake.
    pub fn dated(
        home: Window,
        now: Timestamp,
        earliest: Option<Timestamp>,
        recurring: bool,
    ) -> Self {
        let left_h = earliest.map_or(home.left_h, |at| home.left_h.min(home.hours(at) - LEAD_H));
        let right_h = home.hours(now) + *crate::configuration::AHEAD.end();
        let (left_h, right_h) = if recurring {
            (
                home.hours(Timestamp::MIN) + 24.0 * 366.0,
                home.hours(Timestamp::MAX) - 24.0 * 366.0,
            )
        } else {
            (left_h, right_h)
        };
        let span_h = right_h - left_h;
        Self {
            bounds: Window {
                left_h,
                span_h,
                ..home
            },
            widest_h: MAX_SPAN_H.min(span_h),
        }
    }

    /// Within one Cycle, seen whole at the widest.
    pub const fn cycle(home: Window) -> Self {
        Self {
            bounds: home,
            widest_h: home.span_h,
        }
    }

    /// The window simulated for a displaced view: the view with a margin
    /// either side, so that small moves need no new run, cut back to the
    /// bounds. A view wider than the widest dated one gets no margin, so
    /// that its grid is no coarser than the view's own.
    pub fn cover(self, visible: Window) -> Window {
        let bounds = self.bounds.rebased(visible.anchor);
        let span_h = (2.0 * visible.span_h).min(MAX_SPAN_H.max(visible.span_h));
        let left_h = visible.left_h - (span_h - visible.span_h) / 2.0;
        let left_h = left_h.max(bounds.left_h.min(visible.left_h));
        let right_h = (left_h + span_h).min(bounds.right_h().max(visible.right_h()));
        Window {
            left_h,
            span_h: right_h - left_h,
            ..visible
        }
    }

    fn fit(self, mut window: Window) -> Window {
        let bounds = self.bounds.rebased(window.anchor);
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
            let span_h = (before.span_h / factor).clamp(MIN_SPAN_H, limits.widest_h);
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

/// How the Scope tells the hours of its window.
#[derive(Clone, Copy)]
pub enum Axis<'a> {
    /// As instants on the clock in this zone.
    Clock(&'a TimeZone),
    /// As times of day in a Cycle of this many days.
    Cycle(u32),
}

impl Axis<'_> {
    /// The hour `hour` of `window` as the day it falls on, such as "WED" or
    /// "DAY 2" (none in a Cycle of one day), and its time of day.
    fn tell(self, window: Window, hour: f64) -> Option<(String, String)> {
        match self {
            Self::Clock(zone) => {
                let instant = window.instant(hour)?.to_zoned_datetime(zone.clone());
                Some((
                    instant.strftime("%a").to_string().to_uppercase(),
                    instant.strftime("%H:%M").to_string(),
                ))
            }
            Self::Cycle(days) => {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a Cycle spans at most 28 days of minutes"
                )]
                let minutes = (hour * 60.0).round() as i64;
                let last = i64::from(days) * 1440;
                // The Cycle's end is the last day's midnight, not a day past it.
                let (day, minute) = if minutes == last && last > 0 {
                    (i64::from(days) - 1, 1440)
                } else {
                    (minutes.div_euclid(1440), minutes.rem_euclid(1440))
                };
                let named = if days > 1 {
                    format!("DAY {}", day + 1)
                } else {
                    String::new()
                };
                Some((named, format!("{:02}:{:02}", minute / 60, minute % 60)))
            }
        }
    }

    /// The widest label the graticule may write.
    const fn widest(self) -> &'static str {
        match self {
            Self::Clock(_) => "WED 00:00",
            Self::Cycle(1) => "00:00",
            Self::Cycle(_) => "DAY 28 00:00",
        }
    }
}

pub struct Scope<'a> {
    pub home: Window,
    pub limits: Limits,
    /// Where the present is marked, if anywhere.
    pub now: Option<Timestamp>,
    pub home_outlook: Option<&'a Outlook>,
    pub displaced_outlook: Option<&'a Outlook>,
    pub serial: u64,
    pub axis: Axis<'a>,
    /// Per substance: its abbreviation and whether its Trace is drawn.
    pub traces: &'a [(&'a str, bool)],
    pub reading: Scale,
    /// When intakes are taken.
    pub marks: &'a [Timestamp],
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
    fn selected(&self, viewport: &Viewport) -> Option<&Outlook> {
        let window = viewport.window(self.home);
        if viewport.displaced().is_some() {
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
        }
    }

    pub fn show(
        self,
        ui: &mut egui::Ui,
        viewport: &mut Viewport,
        reset: impl FnOnce(&mut egui::Ui) -> bool,
    ) {
        if let Some(outlook) = self
            .selected(viewport)
            .filter(|outlook| outlook.serial == self.serial)
            && (outlook.missing > 0 || outlook.unmatched > 0)
        {
            let twins = outlook.twins;
            let incomplete = outlook.missing;
            let unmatched = outlook.unmatched;
            let warning = if unmatched == 0 {
                format!("{twins} TWINS FINISHED · {incomplete} INCOMPLETE")
            } else if incomplete == 0 {
                format!("{twins} TWINS FINISHED · {unmatched} UNMATCHED FOR VARIANCE")
            } else {
                format!(
                    "{twins} TWINS FINISHED · {incomplete} INCOMPLETE · {unmatched} UNMATCHED FOR VARIANCE"
                )
            };
            ui.label(
                TypeRole::Label
                    .text(warning)
                    .color(brass_poolrooms::chrome::HOT),
            );
        }
        let arena = ui.available_rect_before_wrap();
        let _arena = ui.allocate_rect(arena, Sense::hover());
        let plot = Rect::from_min_max(arena.min + vec2(58.0, 14.0), arena.max - vec2(16.0, 30.0));
        if !plot.is_positive() {
            Tube::new(0).show(ui, arena, |_| {});
            return;
        }
        let response = ui.interact(plot, ui.id().with("scope-plot"), Sense::click_and_drag());
        eternalist_apps::witness::response(ui, druggie_contract::Target::Plot, &response);
        self.steer(ui, &response, viewport, plot);
        let window = viewport.window(self.home);
        let outlook = self.selected(viewport);
        let samples = outlook.and_then(|outlook| Samples::new(outlook, window));
        let shown: Vec<usize> = (0..self.traces.len())
            .filter(|&substance| self.traces[substance].1)
            .collect();
        let peak = samples.as_ref().map_or(0.0, |samples| {
            shown
                .iter()
                .flat_map(|&substance| {
                    samples
                        .near
                        .clone()
                        .map(move |at| self.reading.band(samples.outlook, substance, at))
                })
                .map(|band| band[4])
                .fold(0.0, f32::max)
        });
        let floor = match self.reading {
            Scale::Pressure => 1.0,
            Scale::Exposure(Reading::Amount) => 50.0,
            Scale::Exposure(Reading::Concentration) => 0.01,
        };
        let step = stride(peak.max(floor) * 1.08, 5.0);
        let frame = Frame {
            plot,
            window,
            ceiling: (peak.max(floor) * 1.08 / step).ceil() * step,
        };

        let picture = outlook.map_or(0, |outlook| {
            outlook.serial
                ^ (outlook.twins as u64).rotate_left(32)
                ^ u64::from(outlook.budget.is_some())
        });
        Tube::new(picture).show(ui, arena, |screen| {
            self.graticule(screen, &frame, step);
            if samples.is_none() {
                screen.write(
                    plot.center(),
                    Align2::CENTER_CENTER,
                    if outlook
                        .is_some_and(|outlook| outlook.serial == self.serial && outlook.twins == 0)
                    {
                        "NO ESTIMATE"
                    } else {
                        "ESTIMATING"
                    },
                    TypeRole::Annotation,
                    Pen::new(Phosphor::Legend, Weight::Bright),
                );
            }
            screen.clip(plot);
            if let Some(samples) = &samples {
                for &substance in &shown {
                    self.trace(screen, &frame, samples, substance);
                }
            }
            for &mark in self.marks {
                let x = frame.x(window.hours(mark));
                if plot.x_range().contains(x) {
                    let base = pos2(x, plot.bottom());
                    screen.flood(
                        vec![
                            base + vec2(-4.0, 0.0),
                            base + vec2(4.0, 0.0),
                            base + vec2(0.0, -8.0),
                        ],
                        Phosphor::Amber,
                        1.0,
                    );
                }
            }
            if let Some(now) = self.now.map(|now| frame.x(window.hours(now)))
                && plot.x_range().contains(now)
            {
                screen.dashed(
                    &[pos2(now, plot.top()), pos2(now, plot.bottom())],
                    Pen::new(Phosphor::Pale, Weight::Faint).intensity(2.2),
                    6.0,
                    4.0,
                );
                let (x, align) = if now + 36.0 <= plot.right() {
                    (now + 4.0, Align2::LEFT_TOP)
                } else {
                    (now - 4.0, Align2::RIGHT_TOP)
                };
                screen.unclip();
                screen.write(
                    pos2(x, plot.top()),
                    align,
                    "NOW",
                    TypeRole::Annotation,
                    Pen::new(Phosphor::Pale, Weight::Bright),
                );
            }
            if let Some(samples) = &samples
                && samples.outlook.serial == self.serial
                && !response.dragged()
                && let Some(pointer) = response.hover_pos()
                && plot.contains(pointer)
            {
                screen.clip(plot);
                // Match the inspector's readings.
                let pitch = (PITCH * TypeRole::Label.proportional(ui.style()).size).round();
                self.reticle(screen, &frame, samples, &shown, pointer, pitch);
            }
        });
        if viewport.displaced().is_some() {
            let shelf = Rect::from_min_max(
                plot.left_top() + vec2(8.0, 18.0),
                plot.right_top() + vec2(-8.0, 46.0),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("scope-reset")
                    .max_rect(shelf)
                    .layout(egui::Layout::right_to_left(egui::Align::Min)),
            );
            if reset(&mut child) {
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

    fn graticule(&self, screen: &mut Screen<'_>, frame: &Frame, step: f32) {
        let plot = frame.plot;
        let legend = Pen::new(Phosphor::Legend, Weight::Bright);
        let mut level = 0.0;
        while level <= frame.ceiling {
            let y = frame.y(level);
            screen.ruling(pos2(plot.left(), y), pos2(plot.right(), y));
            screen.write(
                pos2(plot.left() - 8.0, y),
                Align2::RIGHT_CENTER,
                match self.reading {
                    Scale::Exposure(Reading::Amount) => format!("{level:.0}"),
                    Scale::Exposure(Reading::Concentration) if step < 0.01 => format!("{level:.3}"),
                    Scale::Exposure(Reading::Concentration) if step < 0.1 => format!("{level:.2}"),
                    Scale::Pressure | Scale::Exposure(Reading::Concentration) => {
                        format!("{level:.1}")
                    }
                },
                TypeRole::Annotation,
                legend,
            );
            level += step;
        }
        screen.write(
            pos2(plot.left() - 8.0, plot.top() - 12.0),
            Align2::RIGHT_CENTER,
            unit(self.reading),
            TypeRole::Annotation,
            legend,
        );
        let window = frame.window;
        let label_width = screen
            .letter(self.axis.widest(), TypeRole::Annotation, legend)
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
        // Seconds past the last midnight at the anchor, so that ticks fall on
        // whole hours of the day.
        let phase = match self.axis {
            Axis::Clock(zone) => {
                let anchor = window.anchor.to_zoned_datetime(zone.clone());
                anchor
                    .time()
                    .duration_since(jiff::civil::Time::midnight())
                    .as_secs_f64()
            }
            Axis::Cycle(_) => 0.0,
        };
        let mut tick = ((window.left_h * 3600.0 + phase) / every).ceil() * every;
        // The first label names its day, and so does each that starts another.
        let mut prior = None;
        while tick <= window.right_h().mul_add(3600.0, phase) {
            let hour = (tick - phase) / 3600.0;
            let x = frame.x(hour);
            screen.ruling(pos2(x, plot.top()), pos2(x, plot.bottom()));
            if let Some((day, clock)) = self.axis.tell(window, hour) {
                let label = if day.is_empty() || prior.as_ref() == Some(&day) {
                    clock
                } else {
                    format!("{day} {clock}")
                };
                prior = Some(day);
                let galley = screen.letter(label, TypeRole::Annotation, legend);
                let half = galley.size().x / 2.0;
                let edge = screen.rect();
                let x = (x - half)
                    .min(edge.right() - 2.0 * half - 2.0)
                    .max(edge.left());
                screen.place(pos2(x, plot.bottom() + 8.0), galley);
            }
            tick += every;
        }
        screen.border(plot);
    }

    fn trace(
        &self,
        screen: &mut Screen<'_>,
        frame: &Frame,
        samples: &Samples<'_>,
        substance: usize,
    ) {
        let outlook = samples.outlook;
        let intensity = if outlook.serial == self.serial {
            1.0
        } else {
            0.45
        };

        let curve = |level: usize| -> Vec<Pos2> {
            samples
                .near
                .clone()
                .map(|index| {
                    pos2(
                        frame.x(outlook.grid[index] + samples.offset_h),
                        frame.y(self.reading.band(outlook, substance, index)[level]),
                    )
                })
                .collect()
        };
        if self.reading == Scale::Pressure {
            screen.sweep(&Sweep {
                phosphor: phosphor(substance),
                intensity,
                line: &curve(2),
                inner: None,
                outer: None,
            });
            return;
        }
        let [outer_low, inner_low, median, inner_high, outer_high] = [0, 1, 2, 3, 4].map(curve);
        screen.sweep(&Sweep {
            phosphor: phosphor(substance),
            intensity,
            line: &median,
            inner: Some([&inner_low, &inner_high]),
            outer: Some([&outer_low, &outer_high]),
        });
    }

    fn reticle(
        &self,
        screen: &mut Screen<'_>,
        frame: &Frame,
        samples: &Samples<'_>,
        shown: &[usize],
        pointer: Pos2,
        pitch: f32,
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
        screen.hairline(x, plot);
        let mut lines = Vec::new();
        if let Some((day, clock)) = self.axis.tell(frame.window, hour) {
            lines.push(screen.letter(
                format!("{day} {clock}").trim_start(),
                TypeRole::Label,
                Pen::new(Phosphor::Pale, Weight::Bright),
            ));
        }
        for &substance in shown {
            let limits = [low, high].map(|at| self.reading.band(outlook, substance, at));
            let band = std::array::from_fn(|level| {
                (limits[1][level] - limits[0][level]).mul_add(mixing, limits[0][level])
            });
            let phosphor = phosphor(substance);
            screen.bead(pos2(x, frame.y(band[2])), phosphor);
            lines.push(screen.letter(
                format!(
                    "{} {}",
                    self.traces[substance].0,
                    written(band, self.reading)
                ),
                TypeRole::Label,
                Pen::new(phosphor, Weight::Bright),
            ));
        }
        let budget = shown.first().and_then(|&substance| {
            let Scale::Exposure(read) = self.reading else {
                return None;
            };
            let budget = outlook.budget.as_ref()?[substance].of(read)[at]?;
            Some(Apportionment::set(screen, self.traces[substance].0, budget))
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
        let mut line = screen.card(x, pointer.y, plot, vec2(inner, pitch * rows));
        for galley in lines {
            screen.place(line, galley);
            line.y += pitch;
        }
        if let Some(budget) = budget {
            budget.paint(screen, line, inner, pitch);
        }
    }
}

/// The names and densities of a budget's shares, from what holds of
/// everyone to what holds of one day. Lightness orders them without hue.
const SHARES: [(&str, f32); 4] = [
    ("EVIDENCE", 0.85),
    ("YOU", 0.62),
    ("PRODUCT", 0.42),
    ("OCCASION", 0.26),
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
    fn set(screen: &Screen<'_>, trace: &str, budget: Budget) -> Self {
        let set = |text: String| {
            screen.letter(
                text,
                TypeRole::Label,
                Pen::new(Phosphor::Legend, Weight::Bright),
            )
        };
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

    fn paint(self, screen: &mut Screen<'_>, corner: Pos2, width: f32, pitch: f32) {
        screen.place(corner, self.title);
        let bar = Rect::from_min_size(
            corner + vec2(0.0, (1.0 + SWATCH / 2.0) * pitch),
            vec2(width, SWATCH * pitch),
        );
        let cells = [(0.0, 2.0), (0.5, 2.0), (0.0, 3.0), (0.5, 3.0)];
        let mut left = bar.left();
        for (((share, name), (_, density)), (across, down)) in
            self.shares.into_iter().zip(SHARES).zip(cells)
        {
            let span = bar.width() * share;
            let slice = Rect::from_min_size(pos2(left, bar.top()), vec2(span, bar.height()));
            left += span;
            let cell = corner + vec2(across * width, down * pitch);
            let side = SWATCH * pitch;
            let swatch = Rect::from_min_size(
                cell + vec2(0.0, (name.size().y - side) / 2.0),
                Vec2::splat(side),
            );
            for rect in [slice, swatch] {
                screen.flood(
                    vec![
                        rect.left_top(),
                        rect.right_top(),
                        rect.right_bottom(),
                        rect.left_bottom(),
                    ],
                    Phosphor::Legend,
                    density,
                );
            }
            screen.place(cell + vec2(INSET * pitch, 0.0), name);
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
        let limits = Limits::dated(home, now, Some(Timestamp::from_second(-96 * 3600)?), false);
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
