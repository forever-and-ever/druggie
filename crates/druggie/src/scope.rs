//! The Scope: what remains in the body over time, drawn as a phosphor
//! instrument. Each substance is a Trace, its median bright and its spread a
//! band; the Reticle reads every Trace at the moment under the pointer.

use brass_poolrooms::chrome;
use druggie_engine::ensemble::{Budget, Reading};
use egui::{Align2, Color32, FontFamily, Mesh, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2};
use jiff::tz::TimeZone;

use crate::{casebook::Window, outlook::Outlook};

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
/// The height of one row of a readout.
const PITCH: f32 = 16.0;
/// The rows [`apportion`] takes: a title, the bar, and two of names.
const BUDGET_ROWS: f32 = 4.0;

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

pub struct Scope<'a> {
    pub outlook: Option<&'a Outlook>,
    pub window: Window,
    /// Hours from the window's anchor to the present.
    pub now_h: f64,
    pub zone: &'a TimeZone,
    /// Per substance: its abbreviation and whether its Trace is drawn.
    pub traces: &'a [(&'a str, bool)],
    pub reading: Reading,
    /// Hours of every intake in the window.
    pub intakes: &'a [f64],
    /// Whether the outlook answers the Casebook as it now stands.
    pub current: bool,
}

struct Frame {
    plot: Rect,
    left_h: f64,
    span_h: f64,
    ceiling: f32,
}

impl Frame {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "screen coordinates are single precision"
    )]
    fn x(&self, hours: f64) -> f32 {
        self.plot.left() + self.plot.width() * ((hours - self.left_h) / self.span_h) as f32
    }

    fn y(&self, value: f32) -> f32 {
        self.plot.bottom() - self.plot.height() * (value / self.ceiling).clamp(0.0, 1.0)
    }

    fn hours(&self, x: f32) -> f64 {
        self.left_h + self.span_h * f64::from((x - self.plot.left()) / self.plot.width())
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
    pub fn show(self, ui: &mut egui::Ui) -> egui::Response {
        let arena = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(arena, Sense::hover());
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
        let span_h = self.window.back_h + self.window.ahead_h;
        let shown: Vec<usize> = (0..self.traces.len())
            .filter(|&substance| self.traces[substance].1)
            .collect();
        let peak = self.outlook.map_or(0.0, |outlook| {
            shown
                .iter()
                .flat_map(|&substance| outlook.bands[substance].of(self.reading))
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
            left_h: -self.window.back_h,
            span_h,
            ceiling: (peak.max(floor) * 1.08 / step).ceil() * step,
        };

        self.graticule(&painter, &frame, step, &font);
        if let Some(outlook) = self.outlook {
            for &substance in &shown {
                self.trace(&painter, &frame, outlook, substance);
            }
        } else {
            painter.text(
                plot.center(),
                Align2::CENTER_CENTER,
                "ESTIMATING",
                font.clone(),
                LEGEND,
            );
        }
        for &hour in self.intakes {
            let x = frame.x(hour);
            if plot.x_range().contains(x) {
                let base = pos2(x, plot.bottom());
                painter.add(Shape::convex_polygon(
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
        let now = frame.x(self.now_h);
        if plot.x_range().contains(now) {
            painter.extend(Shape::dashed_line(
                &[pos2(now, plot.top()), pos2(now, plot.bottom())],
                Stroke::new(1.0, chrome::TEXT),
                6.0,
                4.0,
            ));
            painter.text(
                pos2(now + 4.0, plot.top()),
                Align2::LEFT_TOP,
                "NOW",
                font.clone(),
                chrome::TEXT,
            );
        }
        let picture = self.outlook.map_or(0, |outlook| {
            outlook.serial
                ^ (outlook.twins as u64).rotate_left(32)
                ^ u64::from(outlook.budget.is_some())
        });
        glass(&painter, arena, ui.ctx().pixels_per_point(), picture);
        if let Some(outlook) = self.outlook
            && let Some(pointer) = response.hover_pos()
            && plot.contains(pointer)
        {
            self.reticle(&painter, &frame, outlook, &shown, pointer, &font);
        }
        response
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
        // Time lines fall on whole hours of the subject's clock.
        let every = match frame.span_h {
            span if span <= 14.0 => 1.0,
            span if span <= 40.0 => 3.0,
            span if span <= 80.0 => 6.0,
            _ => 12.0,
        };
        let anchor = self.window.anchor.to_zoned_datetime(self.zone.clone());
        let clock = f64::from(anchor.hour()) + f64::from(anchor.minute()) / 60.0;
        let mut hour = ((frame.left_h + clock) / every).ceil() * every - clock;
        while hour <= frame.left_h + frame.span_h {
            let x = frame.x(hour);
            dashed(pos2(x, plot.top()), pos2(x, plot.bottom()));
            #[expect(
                clippy::cast_possible_truncation,
                reason = "an offset of at most some hundred hours is whole seconds well within range"
            )]
            let seconds = (hour * 3600.0).round() as i64;
            if let Ok(instant) = anchor.checked_add(jiff::SignedDuration::from_secs(seconds)) {
                let label = if instant.hour() == 0 {
                    instant.strftime("%a %H:%M").to_string().to_uppercase()
                } else {
                    instant.strftime("%H:%M").to_string()
                };
                painter.text(
                    pos2(x, plot.bottom() + 8.0),
                    Align2::CENTER_TOP,
                    label,
                    font.clone(),
                    LEGEND,
                );
            }
            hour += every;
        }
        painter.rect_stroke(
            plot,
            0.0,
            Stroke::new(1.0, faint(GRATICULE, 210)),
            egui::StrokeKind::Inside,
        );
    }

    fn trace(&self, painter: &egui::Painter, frame: &Frame, outlook: &Outlook, substance: usize) {
        let colour = phosphor(substance);
        let dim = if self.current { 1.0 } else { 0.45 };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an alpha scaled by a factor in the unit interval stays a byte"
        )]
        let lit = |alpha: u8| faint(colour, (f32::from(alpha) * dim) as u8);
        let bands = outlook.bands[substance].of(self.reading);
        let curve = |level: usize| -> Vec<Pos2> {
            outlook
                .grid
                .iter()
                .zip(bands)
                .map(|(hour, band)| pos2(frame.x(*hour), frame.y(band[level])))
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
        outlook: &Outlook,
        shown: &[usize],
        pointer: Pos2,
        font: &egui::FontId,
    ) {
        let plot = frame.plot;
        let hour = frame.hours(pointer.x);
        let Some(first) = outlook.grid.first() else {
            return;
        };
        let pace = outlook.grid.get(1).map_or(1.0, |second| second - first);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the pointer lies within the plot, so the position is within the grid"
        )]
        let at = (((hour - first) / pace).round().max(0.0) as usize).min(outlook.grid.len() - 1);
        let x = frame.x(outlook.grid[at]);
        painter.line_segment(
            [pos2(x, plot.top()), pos2(x, plot.bottom())],
            Stroke::new(1.0, faint(chrome::TEXT, 150)),
        );
        let mut lines = Vec::new();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "an offset of at most some hundred hours is whole seconds well within range"
        )]
        let seconds = (outlook.grid[at] * 3600.0).round() as i64;
        if let Ok(instant) = self
            .window
            .anchor
            .to_zoned_datetime(self.zone.clone())
            .checked_add(jiff::SignedDuration::from_secs(seconds))
        {
            lines.push((
                instant.strftime("%a %H:%M").to_string().to_uppercase(),
                chrome::TEXT,
            ));
        }
        for &substance in shown {
            let band = outlook.bands[substance].of(self.reading)[at];
            painter.circle_filled(pos2(x, frame.y(band[2])), 3.5, phosphor(substance));
            lines.push((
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
            Some((substance, budget))
        });
        #[expect(
            clippy::cast_precision_loss,
            reason = "a readout has a handful of lines"
        )]
        let rows = lines.len() as f32 + if budget.is_some() { BUDGET_ROWS } else { 0.0 };
        let height = PITCH * rows + 12.0;
        let width = 250.0;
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
        for (text, colour) in lines {
            painter.text(line, Align2::LEFT_TOP, text, font.clone(), colour);
            line.y += PITCH;
        }
        if let Some((substance, budget)) = budget {
            apportion(
                painter,
                line,
                width - 16.0,
                budget,
                font,
                self.traces[substance].0,
            );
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

/// What the spread of one Trace is made of, in [`BUDGET_ROWS`] rows from
/// `corner`: a title, a bar split by share, and every share by name.
fn apportion(
    painter: &egui::Painter,
    corner: Pos2,
    width: f32,
    budget: Budget,
    font: &egui::FontId,
    trace: &str,
) {
    let shares = [
        budget.evidence,
        budget.person,
        budget.product,
        budget.occasion,
    ];
    painter.text(
        corner,
        Align2::LEFT_TOP,
        format!("{trace} RANGE COMES FROM"),
        font.clone(),
        LEGEND,
    );
    let bar = Rect::from_min_size(corner + vec2(0.0, PITCH + 4.0), vec2(width, PITCH - 8.0));
    let mut left = bar.left();
    for (share, (_, tint)) in shares.iter().zip(SHARES) {
        let span = bar.width() * share;
        painter.rect_filled(
            Rect::from_min_size(pos2(left, bar.top()), vec2(span, bar.height())),
            0.0,
            tint,
        );
        left += span;
    }
    let cells = [(0.0, 2.0), (0.5, 2.0), (0.0, 3.0), (0.5, 3.0)];
    for ((share, (name, tint)), (across, down)) in shares.iter().zip(SHARES).zip(cells) {
        let cell = corner + vec2(across * width, down * PITCH);
        painter.rect_filled(
            Rect::from_min_size(cell + vec2(0.0, 3.0), vec2(8.0, 8.0)),
            0.0,
            tint,
        );
        painter.text(
            cell + vec2(12.0, 0.0),
            Align2::LEFT_TOP,
            format!("{name} {:.0}%", 100.0 * share),
            font.clone(),
            LEGEND,
        );
    }
}
