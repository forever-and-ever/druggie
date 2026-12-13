//! The application: the Casebook, the oracle that answers it, and the frame
//! that shows both.

use std::{
    cmp::Reverse,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use brass_poolrooms::{
    chrome::{
        self, Checkbox, DateSpool, Dial, GregorianDay, LabelSpool, MechanismSize, Monoglyph,
        NumberInput, Symbol, Toggle,
    },
    water::{Domain, Surface, Wetness},
};
use druggie_contract::Target;
use druggie_engine::{
    ensemble::Reading,
    ledger::{Ledger, Name, Vehicle},
    model::Model,
    posterior::Posterior,
};
use eternalist_apps::{
    ApplicationHeader, Inspector, ScribeOutcome, SettledScribe,
    command_guide::CommandGuide,
    commands::{CommandDispatch, CommandStatus},
    configuration::ConfigurationLedger,
    panel_navigation::PanelNavigator,
    settings::{SettingSpec, SettingsFile, SettingsSheet},
    witness,
};
use jiff::{
    Timestamp,
    civil::{Date, Time},
    tz::TimeZone,
};

use crate::{
    application_paths::{self, DruggiePaths as _},
    casebook::{
        self, Casebook, Chronicle, Holding, LONGEST_CYCLE, LONGEST_INTERVAL, Presence, Sex, Window,
    },
    commands::{self, Edict},
    configuration::{AHEAD, BACK, Configuration},
    dossier::{self, Digest},
    outlook::{Demand, Oracle, Outlook},
    scope::{self, Axis, Scope},
};

const CONFIG_SETTLE: Duration = Duration::from_millis(400);
const CASEBOOK_SETTLE: Duration = Duration::from_millis(800);
/// Hours the window's anchor may trail the present before the Twins are run
/// again.
const DRIFT_H: f64 = 0.25;
/// The least interval between demands for a displaced view.
const DISPLACED_REFRESH: Duration = Duration::from_millis(120);
/// The most stations Brass's Dial carries; a longer choice goes on a roller.
const DIAL_STATIONS: usize = 6;
/// Intakes the inspector lists, newest first.
const LISTED: usize = 24;

const WATER: SettingSpec = SettingSpec::new(
    "living_water",
    "LIVING WATER",
    "Let controls ripple the water.",
);
const HOURS_BACK: SettingSpec = SettingSpec::new(
    "hours_back",
    "HOURS BEHIND",
    "How much of the past the Scope shows.",
);
const HOURS_AHEAD: SettingSpec = SettingSpec::new(
    "hours_ahead",
    "HOURS AHEAD",
    "How much of the future the Scope shows.",
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Scope,
    Ledger,
}

impl Mode {
    const fn context(self) -> commands::Context {
        match self {
            Self::Scope => commands::Context::Scope,
            Self::Ledger => commands::Context::Ledger,
        }
    }
}

/// A civil date as the date transport turns it.
#[derive(Clone, Copy, Eq, PartialEq)]
struct Day(Date);

impl GregorianDay for Day {
    fn ymd(self) -> (i32, u32, u32) {
        (
            i32::from(self.0.year()),
            u32::from(self.0.month().unsigned_abs()),
            u32::from(self.0.day().unsigned_abs()),
        )
    }

    fn from_ymd(year: i32, month: u32, day: u32) -> Self {
        let (Ok(year), Ok(month), Ok(day)) =
            (i16::try_from(year), i8::try_from(month), i8::try_from(day))
        else {
            unreachable!("the date transport supplies only dates within its years")
        };
        Self(jiff::civil::date(year, month, day))
    }
}

pub struct Druggie {
    ledger: Ledger,
    model: Arc<Model>,
    digest: Digest,
    casebook: Casebook,
    scribe: SettledScribe<Casebook>,
    oracle: Oracle,
    outlook: Option<Outlook>,
    /// The Casebook version shared by the home and displaced demands.
    serial: u64,
    /// The Settings window about the present, as last asked about.
    home: Window,
    viewport: scope::Viewport,
    /// Answers for a displaced view, so that the home Outlook keeps reading
    /// the present.
    displaced_oracle: Oracle,
    displaced_outlook: Option<Outlook>,
    /// The window last asked of the displaced oracle.
    displaced_demand: Option<Window>,
    /// When the displaced oracle may next be asked.
    displaced_refresh: Instant,
    zone: TimeZone,
    /// Names in the Casebook the Ledger does not hold.
    strays: Vec<String>,
    unsaved: Option<String>,
    unavailable: Option<String>,
    settings_error: Option<String>,
    mode: Mode,
    reading: scope::Scale,
    /// Per substance, whether the user has asked for its Trace drawn or not.
    shown: Vec<Option<bool>>,
    /// The key of the intake whose editor is open.
    open: Option<u64>,
    /// The Cycle a refused interval would have made the open Ritual's
    /// Routine span.
    refused: Option<u32>,
    /// What the user has typed to find a Factor to add.
    factor_search: String,
    /// Per substance, whether logged intakes put it in the body; an Absent
    /// substance is neither read out nor drawn.
    census: Vec<Presence>,
    configuration: ConfigurationLedger<Configuration>,
    panels: PanelNavigator,
    guide: CommandGuide,
    settings: SettingsSheet,
    water: Surface,
}

fn plate(ui: &mut egui::Ui, label: &str, selected: bool, width: f32) -> egui::Response {
    let button = egui::Button::new(chrome::section_title(label))
        .selected(selected)
        .min_size(egui::vec2(width, 28.0));
    let response = ui.add(button);
    chrome::tension(ui, &response);
    response
}

/// `text` with its first letter lowered, to stand inside a sentence.
fn lowered(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

/// A row of the record, not a plate: flat until the pointer finds it, struck
/// out by its mark without opening it. Whether it was struck, and its title.
fn row(ui: &mut egui::Ui, water: &mut Surface, title: &str, open: bool) -> (bool, egui::Response) {
    ui.horizontal(|ui| {
        let axe = Monoglyph::symbol(Symbol::Remove)
            .size(MechanismSize::Small)
            .show(ui);
        water.monoglyph(&axe);
        let summary = ui.add(
            egui::Button::selectable(
                open,
                (chrome::TypeRole::Label.text(title), egui::Atom::grow()),
            )
            .min_size(egui::vec2(ui.available_width(), 0.0)),
        );
        (axe.clicked(), summary)
    })
    .inner
}

/// What a row takes, as its title tells it: "BREWED COFFEE  1 CUP".
fn serving(
    ledger: &Ledger,
    names: &[String],
    held: Option<usize>,
    vehicle: &str,
    servings: f64,
) -> String {
    format!(
        "{}  {} {}",
        held.map_or_else(|| vehicle.to_uppercase(), |held| names[held].clone()),
        servings,
        held.and_then(|held| ledger.vehicles[held].serving.noun.split(' ').next())
            .unwrap_or_default()
            .to_uppercase(),
    )
}

/// The product a row takes, on a roller; another product brings its usual
/// servings.
fn product(
    ui: &mut egui::Ui,
    water: &mut Surface,
    ledger: &Ledger,
    labels: &[&str],
    vehicle: &mut String,
    servings: &mut f64,
) -> Option<usize> {
    let held = ledger.vehicles.position(&Name::new(vehicle));
    let mut chosen = held;
    let spool = LabelSpool::new(labels, &mut chosen)
        .allow_none(held.is_none())
        .show(ui, "vehicle");
    water.spool(&spool);
    if chosen != held
        && let Some(chosen) = chosen
    {
        let chosen = &ledger.vehicles[chosen];
        *vehicle = chosen.id.to_string();
        *servings = chosen.serving.usual;
    }
    chosen
}

/// Keep subminute precision until one of the clock wheels turns.
fn clock(ui: &mut egui::Ui, water: &mut Surface, at: Time) -> Time {
    let mut hour = f64::from(at.hour());
    let mut minute = f64::from(at.minute());
    let _clock = ui.horizontal(|ui| {
        let _label = ui.label(chrome::eyebrow("AT"));
        let hours = NumberInput::new(&mut hour, 0.0..=23.0, 1.0, 0).show(ui);
        water.number_input(&hours);
        let minutes = NumberInput::new(&mut minute, 0.0..=59.0, 5.0, 0).show(ui);
        water.number_input(&minutes);
    });
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the inputs hold an hour and a minute within their ranges"
    )]
    let selected = (hour.round() as i8, minute.round() as i8);
    if selected == (at.hour(), at.minute()) {
        at
    } else {
        jiff::civil::time(selected.0, selected.1, 0, 0)
    }
}

// A handwritten Casebook may exceed a control's stops. Let the control
// display its current value without treating normalization as user input.
fn quantity(
    ui: &mut egui::Ui,
    water: &mut Surface,
    value: &mut f64,
    bounds: std::ops::RangeInclusive<f64>,
    step: f64,
) {
    let (low, high) = bounds.into_inner();
    let mut shown = *value;
    let digits = if shown.fract() == 0.0 {
        0
    } else {
        shown
            .to_string()
            .split_once('.')
            .map_or(0, |(_, fraction)| fraction.len().min(15))
    };
    let precision = digits.max(usize::from(step.fract() != 0.0));
    let range = low.min(shown)..=high.max(shown);
    let input = NumberInput::new(&mut shown, range, step, precision).show(ui);
    water.number_input(&input);
    if shown.to_bits() != value.to_bits() {
        *value = shown.clamp(low, high);
    }
}

fn turn_date(
    ui: &mut egui::Ui,
    water: &mut Surface,
    label: &str,
    date: Date,
    bounds: std::ops::RangeInclusive<i16>,
) -> Date {
    let (first, last) = bounds.into_inner();
    let years = i32::from(first.min(date.year()))..=i32::from(last.max(date.year()));
    let mut day = Day(date);
    let spool = DateSpool::new(&mut day, years).show(ui, label);
    water.date_spool(&spool);
    let selected = day.0;
    if selected.year() == date.year() {
        return selected;
    }
    let year = selected.year().clamp(first, last);
    Date::new(year, selected.month(), selected.day())
        .unwrap_or_else(|_| jiff::civil::date(year, selected.month(), 1).last_of_month())
}

/// How many servings of `vehicle` a row takes, and whether with food.
fn portion(
    ui: &mut egui::Ui,
    water: &mut Surface,
    vehicle: Option<&Vehicle>,
    servings: &mut f64,
    fed: &mut bool,
) {
    let _amount = ui.horizontal(|ui| {
        if let Some(vehicle) = vehicle {
            let step = vehicle.serving.step;
            quantity(ui, water, servings, step..=400.0 * step, step);
            let _noun = ui.label(chrome::muted(vehicle.serving.noun.to_uppercase()));
        }
    });
    let fed = Checkbox::new(fed, "WITH FOOD")
        .size(MechanismSize::Small)
        .show(ui);
    water.checkbox(&fed);
    witness::response(ui, Target::WithFood, &fed);
}

/// A whole number of days from 1 to `most`, between its labels.
fn whole(
    ui: &mut egui::Ui,
    water: &mut Surface,
    before: &str,
    days: u8,
    most: u8,
    after: &str,
) -> u8 {
    let mut value = f64::from(days);
    let _whole = ui.horizontal(|ui| {
        let _before = ui.label(chrome::eyebrow(before));
        let input = NumberInput::new(&mut value, 1.0..=f64::from(most), 1.0, 0).show(ui);
        water.number_input(&input);
        if !after.is_empty() {
            let _after = ui.label(chrome::eyebrow(after));
        }
    });
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the input holds a whole number from 1 to a u8"
    )]
    let whole = value.round() as u8;
    whole
}

/// Attach a glossary card: one title and one direct definition.
fn glossary(term: egui::Response, title: &str, definition: &str) -> egui::Response {
    term.on_hover_cursor(egui::CursorIcon::Help)
        .on_hover_ui(|ui| {
            ui.set_max_width(300.0);
            let _title = ui.label(chrome::section_title(title.to_uppercase()));
            let _definition = ui.label(chrome::muted(definition));
        })
}

/// One named reading; the response covers its name and its value.
fn datum(ui: &mut egui::Ui, label: &str, value: String, colour: egui::Color32) -> egui::Response {
    ui.horizontal(|ui| {
        let label = ui.label(chrome::TypeRole::Label.text(label).color(colour));
        let value = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(chrome::muted(value))
            })
            .inner;
        label.union(value)
    })
    .inner
}

impl Druggie {
    pub fn open(ctx: &egui::Context) -> Result<Self> {
        let paths = application_paths::claim()?;
        let configuration: ConfigurationLedger<Configuration> = ConfigurationLedger::raise(
            "druggie-configuration",
            ctx,
            paths.configuration_path(),
            CONFIG_SETTLE,
        )?;
        chrome::set_font_scale(ctx, configuration.live().font_scale);
        let ledger = Ledger::embedded().context("read the embedded ledger")?;
        let model = Model::compile(&ledger);
        let posterior = Posterior::embedded(ledger.seal, &model)
            .context("this build's posterior does not belong to its ledger")?;
        let digest = Digest::forge(&model, &posterior);
        let zone = TimeZone::system();
        let now = Timestamp::now();
        let path = paths.casebook_path();
        let casebook = Casebook::open(&path, &ledger)?;
        let scribe = SettledScribe::spawn(
            "druggie-casebook",
            ctx,
            CASEBOOK_SETTLE,
            move |casebook: Casebook| casebook.inscribe(&path),
        )?;
        let model = Arc::new(model);
        let posterior = Arc::new(posterior);
        let oracle = Oracle::raise(ctx, Arc::clone(&model), Arc::clone(&posterior))?;
        let displaced_oracle = Oracle::raise(ctx, Arc::clone(&model), posterior)?;
        let wetness = if configuration.live().living_water {
            Wetness::Wet
        } else {
            Wetness::Dry
        };
        let home = Self::home_window(configuration.live(), &casebook, now);
        let mut app = Self {
            shown: vec![None; model.substances()],
            open: None,
            refused: None,
            factor_search: String::new(),
            census: Vec::new(),
            ledger,
            model,
            digest,
            casebook,
            scribe,
            oracle,
            outlook: None,
            serial: 0,
            home,
            viewport: scope::Viewport::default(),
            displaced_oracle,
            displaced_outlook: None,
            displaced_demand: None,
            displaced_refresh: Instant::now(),
            zone,
            strays: Vec::new(),
            unsaved: None,
            unavailable: None,
            settings_error: None,
            mode: Mode::Scope,
            reading: scope::Scale::Exposure(Reading::Amount),
            configuration,
            panels: PanelNavigator::default(),
            guide: CommandGuide::default(),
            settings: SettingsSheet::default(),
            water: Surface::new(wetness),
        };
        app.ask();
        Ok(app)
    }

    /// Where the Scope rests: the Settings window about `now`, or a
    /// Routine's whole Cycle.
    fn home_window(configuration: &Configuration, casebook: &Casebook, now: Timestamp) -> Window {
        match casebook.chronicle {
            Chronicle::Log => Window {
                anchor: now,
                left_h: -configuration.hours_back,
                span_h: configuration.hours_back + configuration.hours_ahead,
            },
            Chronicle::Routine => Window {
                anchor: Timestamp::UNIX_EPOCH,
                left_h: 0.0,
                span_h: 24.0 * f64::from(casebook.cycle_days()),
            },
        }
    }

    /// How far the Scope may be steered at `now`.
    fn scope_limits(&self, now: Timestamp) -> scope::Limits {
        match self.casebook.chronicle {
            Chronicle::Log => scope::Limits::dated(
                self.home,
                now,
                self.casebook.intake.iter().map(|entry| entry.at).min(),
                !self.casebook.ritual.is_empty(),
            ),
            Chronicle::Routine => scope::Limits::cycle(self.home),
        }
    }

    /// Where the present falls on this clock, including the Routine's calendar phase.
    fn present(&self, now: Timestamp) -> Option<Timestamp> {
        match self.casebook.chronicle {
            Chronicle::Log => Some(now),
            Chronicle::Routine => {
                let local = now.to_zoned_datetime(self.zone.clone());
                let hours =
                    jiff::SignedDuration::from_hours(24 * self.casebook.cycle_day(local.date()));
                Timestamp::UNIX_EPOCH
                    .checked_add(hours + local.time().duration_since(Time::midnight()))
                    .ok()
            }
        }
    }

    /// The home Outlook also supplies the inspector's present reading,
    /// independent of where the Scope is pointed.
    fn ask(&mut self) {
        let now = Timestamp::now();
        self.home = Self::home_window(self.configuration.live(), &self.casebook, now);
        let (case, strays) = self.casebook.case(&self.ledger, self.home, &self.zone);
        self.strays = strays;
        self.census = self
            .casebook
            .census(&self.ledger, |route| self.digest.share(route));
        if self.casebook.is_blank() {
            self.outlook = None;
            self.displaced_outlook = None;
            return;
        }
        self.oracle.ask(Demand {
            serial: self.serial,
            window: self.home,
            case,
        });
    }

    /// Ask about a displaced view, unless an Outlook in hand or on its way
    /// already resolves it.
    fn ask_displaced(&mut self, ctx: &egui::Context) {
        let Some(visible) = self.viewport.displaced() else {
            return;
        };
        if self.home.resolves(visible)
            || self
                .displaced_demand
                .is_some_and(|window| window.resolves(visible))
        {
            return;
        }
        let now = Instant::now();
        if now < self.displaced_refresh {
            ctx.request_repaint_after(self.displaced_refresh - now);
            return;
        }
        let window = self
            .scope_limits(Timestamp::now())
            .cover(visible)
            .rebased(self.home.anchor);
        let (case, _) = self.casebook.case(&self.ledger, window, &self.zone);
        self.displaced_demand = Some(window);
        self.displaced_refresh = now + DISPLACED_REFRESH;
        self.displaced_oracle.ask(Demand {
            serial: self.serial,
            window,
            case,
        });
    }

    /// Add another of what was last taken: taken now in a log, or in a
    /// Routine daily at this time of day, to the nearest five minutes.
    fn take(&mut self) {
        let last = match self.casebook.chronicle {
            Chronicle::Log => self
                .casebook
                .intake
                .iter()
                .max_by_key(|entry| entry.at)
                .map(|entry| entry.vehicle.as_str()),
            Chronicle::Routine => self
                .casebook
                .ritual
                .iter()
                .max_by_key(|ritual| ritual.key)
                .map(|ritual| ritual.vehicle.as_str()),
        };
        let Some(vehicle) = last
            .and_then(|name| self.ledger.vehicles.get(&Name::new(name)))
            .or_else(|| self.ledger.vehicles.iter().next())
        else {
            return;
        };
        match self.casebook.take(vehicle, Timestamp::now(), &self.zone) {
            Ok(key) => self.open = Some(key),
            Err(fault) => self.unavailable = Some(fault.to_string()),
        }
    }

    /// Tell the Casebook as a log or as a Routine, and show it whole.
    fn retell(&mut self, chronicle: Chronicle) {
        self.casebook.chronicle = chronicle;
        self.home = Self::home_window(self.configuration.live(), &self.casebook, Timestamp::now());
        self.viewport.home();
        self.outlook = None;
        self.displaced_outlook = None;
        self.open = None;
        self.refused = None;
    }

    pub fn pulse(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        chrome::set_font_scale(&ctx, self.configuration.live().font_scale);
        if self.configuration.absorb() {
            self.adopt_configuration();
        }
        if self.configuration.fault().is_some() {
            self.settings.require_attention(&ctx);
        }
        if let Some(outlook) = self.oracle.take()
            && outlook.serial == self.serial
        {
            self.outlook = Some(outlook);
        }
        if let Some(outlook) = self.displaced_oracle.take()
            && outlook.serial == self.serial
        {
            self.displaced_outlook = Some(outlook);
        }
        if let Some(outcome) = self.scribe.take_outcome() {
            self.unsaved = match outcome {
                ScribeOutcome::Saved { .. } => None,
                ScribeOutcome::Fault { message, .. } => {
                    Some(format!("THE RECORD WAS NOT SAVED: {message}"))
                }
            };
        }
        let before = self.casebook.clone();
        let settings_invoked = !self.guide.is_open() && self.settings.take_shortcut(&ctx);
        let guide_invoked =
            !settings_invoked && !self.settings.is_open() && self.guide.take_shortcuts(&ctx);
        if !settings_invoked
            && !guide_invoked
            && !self.settings.is_open()
            && !self.guide.is_open()
            && let Some(dispatch) =
                commands::canon().route(&ctx, &[self.mode.context()], |_edict| {
                    CommandStatus::Enabled
                })
        {
            self.apply(dispatch);
        }
        self.paint(ui);
        if self.casebook != before {
            self.unavailable = None;
            self.scribe.mark();
            self.serial += 1;
            self.displaced_demand = None;
            if self.casebook.is_blank() || self.casebook.cycle_days() != before.cycle_days() {
                self.viewport.home();
            }
            self.ask();
        } else if self.casebook.chronicle == Chronicle::Log
            && self.home.hours(Timestamp::now()) > DRIFT_H
        {
            self.ask();
        }
        self.ask_displaced(&ctx);
        self.command_guide(&ctx);
        self.show_settings(&ctx);
        // The present moves; a watched Scope follows it a minute at a time.
        if ctx.input(|input| input.focused) {
            ctx.request_repaint_after(Duration::from_secs(60));
        }
    }

    fn apply(&mut self, dispatch: CommandDispatch<'_, Edict>) {
        self.unavailable = None;
        match dispatch {
            CommandDispatch::Invoke(Edict::Take) => self.take(),
            CommandDispatch::Invoke(Edict::ShowScope) => self.mode = Mode::Scope,
            CommandDispatch::Invoke(Edict::ShowLedger) => self.mode = Mode::Ledger,
            CommandDispatch::Invoke(Edict::SwapReading) => {
                self.reading = match self.reading {
                    scope::Scale::Exposure(Reading::Amount) => {
                        scope::Scale::Exposure(Reading::Concentration)
                    }
                    scope::Scale::Exposure(Reading::Concentration) => scope::Scale::Pressure,
                    scope::Scale::Pressure => scope::Scale::Exposure(Reading::Amount),
                };
            }
            CommandDispatch::Invoke(Edict::ResetView) => self.viewport.home(),
            CommandDispatch::Refused { reason, .. } => {
                self.unavailable = Some(format!("UNAVAILABLE: {reason}"));
            }
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        [self.configuration.deadline(), self.scribe.deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    pub fn service(&mut self, now: Instant) -> bool {
        let changed = self.configuration.service_deadline_reached(now);
        if changed {
            self.adopt_configuration();
        }
        if let Err(error) = self.scribe.tend(now, || self.casebook.clone()) {
            self.unsaved = Some(format!("THE RECORD WAS NOT SAVED: {error:#}"));
            return true;
        }
        changed
    }

    pub fn water_frame(
        &mut self,
        ctx: &egui::Context,
        pixels_per_point: f32,
        tooltip_rects: &[egui::Rect],
    ) -> brass_poolrooms::water::Frame {
        self.water.frame(ctx, pixels_per_point, tooltip_rects, None)
    }

    fn adopt_configuration(&mut self) {
        self.settings_error = None;
        let live = self.configuration.live();
        self.water.set_wetness(if live.living_water {
            Wetness::Wet
        } else {
            Wetness::Dry
        });
        if Self::home_window(live, &self.casebook, self.home.anchor) != self.home {
            self.ask();
        }
    }

    fn paint(&mut self, ui: &mut egui::Ui) {
        let mut panels = std::mem::take(&mut self.panels);
        let inspector = Inspector::new("druggie-controls")
            .scroll_id("druggie-controls-scroll")
            .show(ui, |ui| self.inspector(ui, &mut panels));
        self.panels = panels;
        inspector.agitate(&mut self.water);
        let _center = egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(chrome::PAGE)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ui, |ui| self.chamber(ui));
    }

    fn chamber(&mut self, ui: &mut egui::Ui) {
        let arena = ui.available_rect_before_wrap();
        self.water.begin(Domain::shelf(arena));
        match self.mode {
            Mode::Ledger => {
                dossier::show(ui, &self.ledger, &self.model, &self.digest, &mut self.water);
            }
            Mode::Scope if self.casebook.is_blank() => self.first_contact(ui),
            Mode::Scope => {
                let traces: Vec<(&str, bool)> = if self.reading == scope::Scale::Pressure {
                    vec![("CAFFEINE ΔMAP", true)]
                } else {
                    self.ledger
                        .substances
                        .iter()
                        .enumerate()
                        .map(|(index, substance)| {
                            (substance.abbreviation.as_str(), self.drawn(index))
                        })
                        .collect()
                };
                let now = Timestamp::now();
                let cycle = self.casebook.cycle_days();
                let (axis, marks, reset): (_, Vec<Timestamp>, _) = match self.casebook.chronicle {
                    Chronicle::Log => (
                        Axis::Clock(&self.zone),
                        self.casebook
                            .intake
                            .iter()
                            .map(|entry| entry.at)
                            .chain(self.casebook.ritual.iter().flat_map(|ritual| {
                                ritual
                                    .dated(
                                        self.viewport.displaced().unwrap_or(self.home),
                                        &self.zone,
                                        self.casebook.phase_days,
                                        cycle,
                                    )
                                    .into_iter()
                                    .map(|(_, at)| at)
                            }))
                            .collect(),
                        "BACK TO NOW",
                    ),
                    Chronicle::Routine => (
                        Axis::Cycle(cycle),
                        self.casebook
                            .ritual
                            .iter()
                            .flat_map(|ritual| ritual.falls(cycle))
                            .filter_map(|hour| self.home.instant(hour))
                            .collect(),
                        "SHOW ALL",
                    ),
                };
                Scope {
                    home: self.home,
                    limits: self.scope_limits(now),
                    now: self.present(now),
                    home_outlook: self.outlook.as_ref(),
                    displaced_outlook: self.displaced_outlook.as_ref(),
                    serial: self.serial,
                    axis,
                    traces: &traces,
                    reading: self.reading,
                    marks: &marks,
                }
                .show(ui, &mut self.viewport, |ui| {
                    plate(ui, reset, false, 118.0).clicked()
                });
            }
        }
    }

    fn first_contact(&mut self, ui: &mut egui::Ui) {
        let arena = ui.available_rect_before_wrap();
        let card = egui::Rect::from_center_size(
            arena.center(),
            egui::vec2(480.0_f32.min(arena.width()), 200.0_f32.min(arena.height())),
        );
        let _placed = ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
            let _frame = egui::Frame::new()
                .fill(chrome::SURFACE)
                .stroke(egui::Stroke::new(1.0_f32, chrome::EDGE_STRONG))
                .inner_margin(egui::Margin::same(20))
                .show(ui, |ui| {
                    let (title, detail, plated) = match self.casebook.chronicle {
                        Chronicle::Log => (
                            "NOTHING IS LOGGED",
                            "Log a coffee, a tea or a tablet to see what remains of it in a \
                             body like yours, hour by hour. The record stays on this machine.",
                            "LOG INTAKE",
                        ),
                        Chronicle::Routine => (
                            "NO ROUTINE YET",
                            "Add the coffee, tea or tablets you take day after day to see what \
                             they keep in a body like yours once it has settled. The record \
                             stays on this machine.",
                            "ADD TO ROUTINE",
                        ),
                    };
                    ui.vertical_centered(|ui| {
                        let _title = ui.label(chrome::title(title));
                        let _detail = ui.label(chrome::muted(detail));
                        ui.add_space(10.0);
                        if plate(ui, plated, false, 220.0).clicked() {
                            self.take();
                        }
                    });
                });
        });
    }

    fn inspector(&mut self, ui: &mut egui::Ui, navigator: &mut PanelNavigator) {
        ui.set_width(ui.available_width());
        let _header = ApplicationHeader::new("DRUGGIE")
            .settings_attention(self.configuration.fault().is_some())
            .show(ui, &mut self.guide, &mut self.settings, &mut self.water);
        ui.add_space(6.0);
        let _modes = ui.horizontal(|ui| {
            let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
            for (mode, label) in [(Mode::Scope, "SCOPE"), (Mode::Ledger, "LEDGER")] {
                let chosen = plate(ui, label, self.mode == mode, half);
                if chosen.clicked() {
                    self.water.click(chosen.rect);
                    self.mode = mode;
                }
            }
        });
        for fault in [&self.unsaved, &self.unavailable].into_iter().flatten() {
            let _fault = ui.label(chrome::TypeRole::Label.text(fault).color(chrome::HOT));
        }
        if !self.strays.is_empty() {
            let _strays = ui.label(
                chrome::TypeRole::Label
                    .text(format!(
                        "LEFT OUT, NOT RECOGNISED: {}",
                        self.strays.join(", ")
                    ))
                    .color(chrome::HOT),
            );
        }
        let mut panels = navigator.frame(ui.ctx());
        let today = Timestamp::now().to_zoned_datetime(self.zone.clone()).date();

        if let Some(present) = self.present(Timestamp::now()) {
            let now = panels.panel(ui, "now", "NOW", true, |ui| self.now(ui, present));
            self.water.fold(now.wake);
        }
        let intakes = panels.panel(ui, "intakes", "INTAKES", true, |ui| self.intakes(ui, today));
        self.water.fold(intakes.wake);
        let subject = panels.panel(ui, "subject", "SUBJECT", true, |ui| self.subject(ui));
        self.water.fold(subject.wake);
        let factors = panels.panel(ui, "factors", "FACTORS", true, |ui| self.factors(ui, today));
        self.water.fold(factors.wake);
        let traces = panels.panel(ui, "traces", "TRACES", true, |ui| self.traces(ui));
        self.water.fold(traces.wake);
    }

    fn now(&mut self, ui: &mut egui::Ui, present: Timestamp) {
        let Some(outlook) = self
            .outlook
            .as_ref()
            .filter(|outlook| outlook.serial == self.serial)
        else {
            return;
        };
        if outlook.grid.is_empty() {
            ui.label(chrome::muted("NO ESTIMATE"));
            return;
        }
        let now_h = outlook.window.hours(present);
        let at = outlook
            .grid
            .iter()
            .position(|hour| *hour >= now_h)
            .unwrap_or(outlook.grid.len().saturating_sub(1));
        let scope::Scale::Exposure(read) = self.reading else {
            let response = datum(
                ui,
                "CAFFEINE ΔMAP",
                format!("{:.1} mmHg", outlook.pressure[at]),
                scope::phosphor(0).ink(),
            );
            let _card = glossary(
                response,
                "Mean arterial pressure change",
                "Population-model response to caffeine intake, not a blood pressure measurement or a personal prediction.",
            );
            return;
        };
        let present = self
            .ledger
            .substances
            .iter()
            .enumerate()
            .filter(|(substance, _)| self.census[*substance] != Presence::Absent);
        for (substance, entry) in present {
            let band = outlook.bands[substance].of(read)[at];
            let reading = datum(
                ui,
                &entry.name.to_uppercase(),
                scope::written(band, self.reading),
                scope::phosphor(substance).ink(),
            );
            let _card = glossary(
                reading,
                "Estimate",
                "The middle estimate, then the range that nine in ten cases like yours fall \
                 in, given what the evidence leaves uncertain about people like you, your \
                 products and the day. On the Scope the outer band is that range and the \
                 inner band holds half.",
            );
        }
    }

    fn subject(&mut self, ui: &mut egui::Ui) {
        let subject = &mut self.casebook.subject;
        let mut female = subject.sex == Sex::Female;
        let toggle = Toggle::new(&mut female, ["FEMALE", "MALE"]).show(ui);
        self.water.toggle(&toggle);
        subject.sex = if female { Sex::Female } else { Sex::Male };
        let _weight = ui.horizontal(|ui| {
            let _label = ui.label(chrome::eyebrow("WEIGHT, KG"));
            quantity(
                ui,
                &mut self.water,
                &mut subject.weight_kg,
                30.0..=300.0,
                1.0,
            );
        });
        let _remit = ui.label(chrome::muted("For adults who are not pregnant."));
    }

    /// The Factors the subject can declare and the model acts on, in ledger
    /// order. Only these are offered; the Ledger shows every Factor examined.
    fn declarable(&self) -> Vec<usize> {
        (0..self.ledger.factors.len())
            .filter(|&index| {
                self.ledger.factors[index]
                    .level
                    .iter()
                    .any(|level| level.implied.is_none())
                    && self
                        .model
                        .effects()
                        .iter()
                        .any(|effect| effect.factor == index)
            })
            .collect()
    }

    /// One section per Factor held, in the order they were added, then the
    /// picker for the rest. A Factor of one level is held by being added; only
    /// a Factor of several asks which.
    fn factors(&mut self, ui: &mut egui::Ui, today: Date) {
        let declarable = self.declarable();
        let wet = self.configuration.live().living_water;
        let mut condemned = None;
        for (slot, holding) in self.casebook.holding.iter_mut().enumerate() {
            let Some(factor) = declarable
                .iter()
                .map(|&index| &self.ledger.factors[index])
                .find(|factor| factor.id.as_str() == holding.factor)
            else {
                continue;
            };
            let levels: Vec<_> = factor
                .level
                .iter()
                .filter(|level| level.implied.is_none())
                .collect();
            let held = levels
                .iter()
                .position(|level| level.id.as_str() == holding.level);
            let definition = match levels.as_slice() {
                [only] if held.is_some() => {
                    format!("{} Counted as {}.", factor.glossary, lowered(&only.name))
                }
                _ => factor.glossary.clone(),
            };
            let _section = ui.push_id(("factor", factor.id.as_str()), |ui| {
                let (axed, inset) = ui
                    .horizontal(|ui| {
                        let axe = Monoglyph::symbol(Symbol::Remove)
                            .size(MechanismSize::Small)
                            .show(ui);
                        self.water.monoglyph(&axe);
                        let name =
                            ui.label(chrome::TypeRole::Label.text(factor.name.to_uppercase()));
                        let inset = name.rect.left() - ui.min_rect().left();
                        let _card = glossary(name, &factor.name, &definition);
                        (axe.clicked(), inset)
                    })
                    .inner;
                if axed {
                    condemned = Some(slot);
                    return;
                }
                let _body = ui.horizontal(|ui| {
                    ui.add_space(inset);
                    let _column = ui.vertical(|ui| {
                        let legends = levels
                            .iter()
                            .map(|level| level.name.to_uppercase())
                            .collect::<Vec<_>>();
                        let labels = legends.iter().map(String::as_str).collect::<Vec<_>>();
                        let mut chosen = held;
                        match (labels.as_slice(), held) {
                            ([_], Some(_)) => {}
                            ([first, second], Some(index)) => {
                                let mut upper = index == 0;
                                let toggle = Toggle::new(&mut upper, [first, second]).show(ui);
                                self.water.toggle(&toggle);
                                chosen = Some(usize::from(!upper));
                            }
                            (_, Some(mut index)) if labels.len() <= DIAL_STATIONS => {
                                let dial = Dial::new(&mut index, &labels).submerged(wet).show(ui);
                                self.water.dial(&dial);
                                chosen = Some(index);
                            }
                            _ => {
                                // An unrecognized level is not a choice of either extreme.
                                let spool = LabelSpool::new(&labels, &mut chosen)
                                    .allow_none(held.is_none())
                                    .show(ui, "level");
                                self.water.spool(&spool);
                            }
                        }
                        if chosen != held
                            && let Some(index) = chosen
                        {
                            holding.level = levels[index].id.to_string();
                        }
                        let mut dated = [holding.since.is_some(), holding.until.is_some()];
                        let _ticks = ui.horizontal(|ui| {
                            for (label, dated) in ["SINCE", "UNTIL"].into_iter().zip(&mut dated) {
                                let tick = Checkbox::new(dated, label)
                                    .size(MechanismSize::Small)
                                    .show(ui);
                                self.water.checkbox(&tick);
                            }
                        });
                        for ((label, bound), dated) in
                            [("SINCE", &mut holding.since), ("UNTIL", &mut holding.until)]
                                .into_iter()
                                .zip(dated)
                        {
                            *bound = match (*bound, dated) {
                                (_, false) => None,
                                (None, true) => Some(today),
                                (Some(date), true) => Some(turn_date(
                                    ui,
                                    &mut self.water,
                                    label,
                                    date,
                                    1990..=(today.year() + 1).min(Date::MAX.year()),
                                )),
                            };
                        }
                    });
                });
                ui.add_space(4.0);
            });
        }
        if let Some(slot) = condemned {
            let _dropped = self.casebook.holding.remove(slot);
        }
        let held = |index: &usize| {
            self.casebook
                .holding
                .iter()
                .any(|holding| holding.factor == self.ledger.factors[*index].id.as_str())
        };
        let stacked = declarable.iter().filter(|index| held(index)).count();
        let offered: Vec<usize> = declarable
            .iter()
            .copied()
            .filter(|index| !held(index))
            .collect();
        if !offered.is_empty() {
            self.factor_picker(ui, &offered);
        }
        if stacked > 1 {
            let _stacked = ui.label(chrome::muted(
                "The effects of several are multiplied; no study tested them together.",
            ));
        }
        let _remit = ui.label(chrome::muted(
            "No other habit, medicine or condition is accounted for. The LEDGER says what \
             was examined.",
        ));
    }

    /// A dropdown of the Factors not yet held, searched by name and then by
    /// definition; choosing one holds it at its first level.
    fn factor_picker(&mut self, ui: &mut egui::Ui, offered: &[usize]) {
        let factors = &self.ledger.factors;
        let mut added = None;
        let picker = egui::ComboBox::from_id_salt("factor-picker")
            .selected_text(chrome::TypeRole::Label.text("ADD A FACTOR"))
            .width(ui.available_width())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.factor_search)
                        .hint_text(chrome::muted("SEARCH"))
                        .desired_width(f32::INFINITY),
                );
                search.request_focus();
                witness::response(ui, Target::FactorSearch, &search);
                let needle = self.factor_search.trim().to_lowercase();
                let found = |text: &str| text.to_lowercase().contains(&needle);
                let matches: Vec<usize> = [true, false]
                    .into_iter()
                    .flat_map(|by_name| {
                        offered.iter().copied().filter(move |&index| {
                            let factor = &factors[index];
                            if by_name {
                                found(&factor.name)
                            } else {
                                !found(&factor.name) && found(&factor.glossary)
                            }
                        })
                    })
                    .collect();
                if matches.is_empty() {
                    let _none = ui.label(chrome::muted("NOTHING MATCHES"));
                }
                for &index in &matches {
                    let name = factors[index].name.to_uppercase();
                    if ui
                        .selectable_label(false, chrome::TypeRole::Label.text(name))
                        .clicked()
                    {
                        added = Some(index);
                    }
                }
                if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    added = added.or_else(|| matches.first().copied());
                }
                if added.is_some() {
                    ui.close();
                }
            });
        witness::response(ui, Target::AddFactor, &picker.response);
        if picker.response.clicked() {
            self.water.click(picker.response.rect);
        }
        if let Some(index) = added {
            let factor = &self.ledger.factors[index];
            if let Some(level) = factor.level.iter().find(|level| level.implied.is_none()) {
                self.casebook.holding.push(Holding {
                    factor: factor.id.to_string(),
                    level: level.id.to_string(),
                    since: None,
                    until: None,
                });
            }
            self.factor_search.clear();
        }
    }

    fn intakes(&mut self, ui: &mut egui::Ui, today: Date) {
        let mut dated = self.casebook.chronicle == Chronicle::Log;
        let toggle = Toggle::new(&mut dated, ["LOG", "ROUTINE"]).show(ui);
        self.water.toggle(&toggle);
        let chronicle = if dated {
            Chronicle::Log
        } else {
            Chronicle::Routine
        };
        if chronicle != self.casebook.chronicle {
            self.retell(chronicle);
        }
        ui.add_space(6.0);
        let cycle = self.casebook.cycle_days();
        if cycle > 1 {
            let today_in_cycle = self.casebook.cycle_day(today) + 1;
            ui.horizontal(|ui| {
                let prev = plate(ui, "−", false, 30.0).clicked();
                ui.label(format!("TODAY: DAY {today_in_cycle} OF {cycle}"));
                let next = plate(ui, "+", false, 30.0).clicked();
                if prev != next {
                    self.casebook.phase_days = (self.casebook.phase_days % cycle + cycle
                        - u32::from(prev)
                        + u32::from(next))
                        % cycle;
                }
            });
        }
        let taken = plate(
            ui,
            match chronicle {
                Chronicle::Log => "LOG INTAKE",
                Chronicle::Routine => "ADD TO ROUTINE",
            },
            false,
            ui.available_width(),
        );
        if taken.clicked() {
            self.water.click(taken.rect);
            self.take();
        }
        ui.add_space(6.0);
        let names: Vec<String> = self
            .ledger
            .vehicles
            .iter()
            .map(|vehicle| vehicle.name.to_uppercase())
            .collect();
        match chronicle {
            Chronicle::Log => self.log(ui, today, &names),
            Chronicle::Routine => self.routine(ui, &names),
        }
    }

    fn log(&mut self, ui: &mut egui::Ui, today: Date, names: &[String]) {
        let labels: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut order: Vec<usize> = (0..self.casebook.intake.len()).collect();
        order.sort_by_key(|&index| Reverse(self.casebook.intake[index].at));
        let mut condemned = None;
        for index in order.into_iter().take(LISTED) {
            let entry = &mut self.casebook.intake[index];
            let held = self.ledger.vehicles.position(&Name::new(&entry.vehicle));
            let local = entry.at.to_zoned_datetime(self.zone.clone());
            let stamp = if local.date() == today {
                "%H:%M"
            } else {
                "%a %H:%M"
            };
            let title = format!(
                "{}  {}",
                local.strftime(stamp).to_string().to_uppercase(),
                serving(&self.ledger, names, held, &entry.vehicle, entry.servings),
            );
            let open = self.open == Some(entry.key);
            let (axed, summary) = row(ui, &mut self.water, &title, open);
            witness::response(ui, Target::Intake(entry.key), &summary);
            if axed {
                condemned = Some(index);
                continue;
            }
            if summary.clicked() {
                self.water.click(summary.rect);
                self.open = (!open).then_some(entry.key);
            }
            if !open {
                continue;
            }
            let _entry = ui.push_id(entry.key, |ui| {
                let chosen = product(
                    ui,
                    &mut self.water,
                    &self.ledger,
                    &labels,
                    &mut entry.vehicle,
                    &mut entry.servings,
                );
                let last_year = (local.year() + 1).clamp(2000, Date::MAX.year());
                let day = turn_date(ui, &mut self.water, "day", local.date(), 2000..=last_year);
                let time = clock(ui, &mut self.water, local.time());
                if (day, time) != (local.date(), local.time())
                    && let Ok(moved) = day.to_datetime(time).to_zoned_datetime(self.zone.clone())
                {
                    entry.at = moved.timestamp();
                }
                portion(
                    ui,
                    &mut self.water,
                    chosen.map(|vehicle| &self.ledger.vehicles[vehicle]),
                    &mut entry.servings,
                    &mut entry.fed,
                );
            });
        }
        if let Some(index) = condemned {
            let _axed = self.casebook.intake.remove(index);
        }
    }

    fn routine(&mut self, ui: &mut egui::Ui, names: &[String]) {
        let labels: Vec<&str> = names.iter().map(String::as_str).collect();
        let intervals: Vec<u8> = self
            .casebook
            .ritual
            .iter()
            .map(|ritual| ritual.every_days)
            .collect();
        let mut order: Vec<usize> = (0..self.casebook.ritual.len()).collect();
        order.sort_by_key(|&index| {
            let ritual = &self.casebook.ritual[index];
            (ritual.at, ritual.first_day, ritual.key)
        });
        let mut condemned = None;
        for index in order {
            let ritual = &mut self.casebook.ritual[index];
            let held = self.ledger.vehicles.position(&Name::new(&ritual.vehicle));
            let title = format!(
                "{}  {}{}",
                ritual.at.strftime("%H:%M"),
                serving(&self.ledger, names, held, &ritual.vehicle, ritual.servings),
                if ritual.every_days > 1 {
                    format!(
                        "\nEVERY {} DAYS FROM DAY {}",
                        ritual.every_days, ritual.first_day
                    )
                } else {
                    String::new()
                },
            );
            let open = self.open == Some(ritual.key);
            let (axed, summary) = row(ui, &mut self.water, &title, open);
            witness::response(ui, Target::Intake(ritual.key), &summary);
            if axed {
                condemned = Some(index);
                continue;
            }
            if summary.clicked() {
                self.water.click(summary.rect);
                self.open = (!open).then_some(ritual.key);
                self.refused = None;
            }
            if !open {
                continue;
            }
            let _ritual = ui.push_id(ritual.key, |ui| {
                let chosen = product(
                    ui,
                    &mut self.water,
                    &self.ledger,
                    &labels,
                    &mut ritual.vehicle,
                    &mut ritual.servings,
                );
                ritual.at = clock(ui, &mut self.water, ritual.at);
                portion(
                    ui,
                    &mut self.water,
                    chosen.map(|vehicle| &self.ledger.vehicles[vehicle]),
                    &mut ritual.servings,
                    &mut ritual.fed,
                );
                let every = whole(
                    ui,
                    &mut self.water,
                    "EVERY",
                    ritual.every_days,
                    LONGEST_INTERVAL,
                    "DAYS",
                );
                if every != ritual.every_days {
                    let span =
                        casebook::cycle(intervals.iter().enumerate().map(|(other, &interval)| {
                            if other == index { every } else { interval }
                        }));
                    if span > LONGEST_CYCLE {
                        self.refused = Some(span);
                    } else {
                        ritual.every_days = every;
                        ritual.first_day = ritual.first_day.min(every);
                        self.refused = None;
                    }
                }
                if ritual.every_days > 1 {
                    ritual.first_day = whole(
                        ui,
                        &mut self.water,
                        "FIRST ON DAY",
                        ritual.first_day,
                        ritual.every_days,
                        "",
                    );
                }
                if let Some(span) = self.refused {
                    let _refused = ui.label(
                        chrome::TypeRole::Label
                            .text(format!(
                                "THESE LINE UP ONLY EVERY {span} DAYS; A ROUTINE CAN SPAN AT \
                                 MOST {LONGEST_CYCLE}."
                            ))
                            .color(chrome::HOT),
                    );
                }
            });
        }
        if let Some(index) = condemned {
            let _axed = self.casebook.ritual.remove(index);
        }
        if !self.casebook.ritual.is_empty() {
            ui.add_space(6.0);
            let _settled = ui.label(chrome::muted(
                "Repeats on the dated timeline. One-off intakes appear only in the log.",
            ));
        }
    }

    fn traces(&mut self, ui: &mut egui::Ui) {
        for (scale, label) in [
            (
                scope::Scale::Exposure(Reading::Amount),
                "AMOUNT IN THE BODY",
            ),
            (
                scope::Scale::Exposure(Reading::Concentration),
                "PLASMA CONCENTRATION",
            ),
            (scope::Scale::Pressure, "CAFFEINE ΔMAP"),
        ] {
            let choice = plate(ui, label, self.reading == scale, ui.available_width());
            if choice.clicked() {
                self.water.click(choice.rect);
                self.reading = scale;
            }
        }
        if self.reading == scope::Scale::Pressure {
            ui.label(chrome::muted("Change in mean arterial pressure in a published caffeine model. Not your blood pressure. Ephedrine and drug interactions are excluded."));
            return;
        }
        for (substance, entry) in self.ledger.substances.iter().enumerate() {
            if self.census[substance] == Presence::Absent {
                continue;
            }
            let was = self.drawn(substance);
            let _row = ui.horizontal(|ui| {
                let (swatch, _) =
                    ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(swatch, 1.0, scope::phosphor(substance).ink());
                let label = entry.name.to_uppercase();
                let mut drawn = was;
                let tick = Checkbox::new(&mut drawn, &label)
                    .size(MechanismSize::Small)
                    .show(ui);
                self.water.checkbox(&tick);
                if drawn != was {
                    self.shown[substance] = Some(drawn);
                }
                let _card = glossary(tick.into_response(), &entry.name, &entry.glossary);
            });
        }
    }

    /// Whether a substance's Trace is drawn: as the user last set it, else
    /// as its Presence suggests.
    fn drawn(&self, substance: usize) -> bool {
        let presence = self.census[substance];
        presence != Presence::Absent
            && self.shown[substance].unwrap_or(presence == Presence::Prominent)
    }

    fn command_guide(&mut self, ctx: &egui::Context) {
        let groups = match self.mode {
            Mode::Scope => &commands::SCOPE_GUIDE_GROUPS[..],
            Mode::Ledger => &commands::LEDGER_GUIDE_GROUPS[..],
        };
        self.guide.show(
            ctx,
            commands::canon(),
            &[self.mode.context()],
            |scope| match scope {
                commands::Context::Scope => "SCOPE",
                commands::Context::Ledger => "LEDGER",
            },
            |_edict| CommandStatus::Enabled,
            groups,
        );
    }

    fn show_settings(&mut self, ctx: &egui::Context) {
        let live = self.configuration.live();
        let (mut living_water, mut font_scale) = (live.living_water, live.font_scale);
        let (mut hours_back, mut hours_ahead) = (live.hours_back, live.hours_ahead);
        let fault = self
            .settings_error
            .clone()
            .or_else(|| self.configuration.fault().map(ToString::to_string));
        let file = fault
            .as_deref()
            .map_or_else(
                || SettingsFile::ready(self.configuration.path()),
                |fault| SettingsFile::fault(self.configuration.path(), fault),
            )
            .reloading(self.configuration.reload_pending())
            .reloadable(self.configuration.fault().is_some() || self.configuration.settled());
        let response = self
            .settings
            .show(ctx, &mut self.water, Some(file), |settings| {
                settings.group("APPEARANCE");
                let _font_scale = settings.font_size(&mut font_scale);
                let _water = settings.boolean(WATER, &mut living_water);
                settings.group("SCOPE");
                let _back = settings.number(HOURS_BACK, &mut hours_back, BACK, 1.0, 0);
                let _ahead = settings.number(HOURS_AHEAD, &mut hours_ahead, AHEAD, 1.0, 0);
            });
        if response.reload_requested() {
            self.settings_error = self
                .configuration
                .request_reload()
                .err()
                .map(|error| format!("{error:#}"));
            return;
        }
        if !self.configuration.writable() {
            return;
        }
        let revised = self.configuration.revise(|configuration| {
            configuration.font_scale = font_scale;
            configuration.living_water = living_water;
            configuration.hours_back = hours_back;
            configuration.hours_ahead = hours_ahead;
        });
        match revised {
            Ok(true) => {
                chrome::set_font_scale(ctx, font_scale);
                self.adopt_configuration();
            }
            Ok(false) => {}
            Err(error) => self.settings_error = Some(format!("{error:#}")),
        }
    }
}

impl Drop for Druggie {
    fn drop(&mut self) {
        // Flush edits still settling, and retry a failed write on orderly exit.
        if self.scribe.deadline().is_some() || self.unsaved.is_some() {
            let _flushed = self.scribe.flush(self.casebook.clone());
        }
    }
}

#[cfg(feature = "egui-test")]
#[derive(serde::Serialize)]
pub struct Observation {
    contract: &'static str,
    mode: &'static str,
    intakes: usize,
    /// Twins behind the outlook that answers the Casebook as it stands.
    twins: usize,
    apportioned: bool,
    strays: usize,
}

#[cfg(feature = "egui-test")]
impl Druggie {
    pub fn observe(&self) -> Observation {
        let current = self
            .outlook
            .as_ref()
            .filter(|outlook| outlook.serial == self.serial);
        Observation {
            contract: druggie_contract::UI_FINGERPRINT,
            mode: match self.mode {
                Mode::Scope => "scope",
                Mode::Ledger => "ledger",
            },
            intakes: self.casebook.intake.len(),
            twins: current.map_or(0, |outlook| outlook.twins),
            apportioned: current.is_some_and(|outlook| outlook.budget.is_some()),
            strays: self.strays.len(),
        }
    }
}
