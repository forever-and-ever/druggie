//! The Casebook: one subject's record, as the subject keeps it.
//!
//! It names ledger records by their identifiers. A name the ledger no longer
//! holds is a stray: it is reported and left out of the case, never silently
//! dropped from the record.

use std::{fs, io::Write as _, path::Path};

use anyhow::{Context as _, Result, ensure};
use druggie_engine::{
    ensemble::{Case, Draught},
    ledger::{self, Implication, Ledger, Name, Route},
    model::Episode,
};
use jiff::{
    Timestamp,
    civil::{Date, Time},
    tz::TimeZone,
};
use serde::{Deserialize, Serialize};

/// Hours before the Scope's left edge from which intakes still count: long
/// enough for a blocked enzyme's half-life of days.
const MEMORY_H: f64 = 480.0;
/// The most hours between readings of the Twins.
const STEP_H: f64 = 1.0 / 12.0;
/// The fewest steps a window's grid is divided into, however narrow.
const LEAST_SEGMENTS: f64 = 180.0;
/// The fewest steps that must fall across what the Scope shows.
const LEAST_VISIBLE: f64 = 80.0;
/// The most steps a grid is divided into: the widest dated view at
/// [`STEP_H`]. Every step costs every Twin a reading.
const MOST_SEGMENTS: f64 = 2304.0;
/// The longest interval a Ritual may keep, in days.
pub const LONGEST_INTERVAL: u8 = 14;
/// The longest Cycle a Routine may span, in days.
pub const LONGEST_CYCLE: u32 = 28;
/// Calendar origin of an unshifted Routine.
const CYCLE_EPOCH: Date = jiff::civil::date(1970, 1, 5);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sex {
    Female,
    Male,
}

impl From<ledger::Sex> for Sex {
    fn from(sex: ledger::Sex) -> Self {
        match sex {
            ledger::Sex::Female => Self::Female,
            ledger::Sex::Male => Self::Male,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    pub sex: Sex,
    pub weight_kg: f64,
}

/// A Factor the subject holds at a level, from the start of `since` until
/// the start of `until`; an absent bound is unbounded.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Holding {
    pub factor: String,
    pub level: String,
    pub since: Option<Date>,
    pub until: Option<Date>,
}

/// Servings of one vehicle taken at one instant.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// What the intake's noise is keyed by; never reused.
    pub key: u64,
    pub at: Timestamp,
    pub vehicle: String,
    pub servings: f64,
    #[serde(default)]
    pub fed: bool,
}

/// Servings of one vehicle taken at a time of day, every `every_days` days.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ritual {
    /// What the noise of its intakes is keyed by, with each one's place
    /// about the Cycle; never reused.
    pub key: u64,
    pub at: Time,
    pub every_days: u8,
    /// The day of the Cycle, counted from 1, on which it first falls.
    pub first_day: u8,
    pub vehicle: String,
    pub servings: f64,
    #[serde(default)]
    pub fed: bool,
}

impl Ritual {
    /// The hours from the start of a Cycle at which it falls in the next
    /// `days` days, a whole number of its intervals.
    pub fn falls(&self, days: u32) -> impl Iterator<Item = f64> + use<> {
        let every = u32::from(self.every_days);
        let first = u32::from(self.first_day) - 1;
        let hour = self.at.duration_since(Time::midnight()).as_secs_f64() / 3600.0;
        (0..days / every).map(move |fall| 24.0f64.mul_add(f64::from(first + fall * every), hour))
    }

    /// Local-clock occurrences on the dated timeline. Day one is Monday, 1970-01-05.
    pub fn dated(
        &self,
        window: Window,
        zone: &TimeZone,
        phase: u32,
        cycle: u32,
    ) -> Vec<(u64, Timestamp)> {
        let mut falls = Vec::new();
        let (Some(left), Some(right)) = (
            window.instant(window.left_h),
            window.instant(window.right_h()),
        ) else {
            return falls;
        };
        let last_date = zone.to_datetime(right).date();
        let interval = i64::from(self.every_days);
        for date in zone
            .to_datetime(left)
            .date()
            .series(jiff::Span::new().days(1))
            .take_while(|d| *d <= last_date)
        {
            let day = date.duration_since(CYCLE_EPOCH).as_secs() / 86_400
                - i64::from(self.first_day - 1)
                + i64::from(phase);
            if day.rem_euclid(interval) == 0
                && let Ok(zoned) = date.to_datetime(self.at).to_zoned_datetime(zone.clone())
            {
                let at = zoned.timestamp();
                if (left..=right).contains(&at) {
                    falls.push((
                        self.key
                            ^ day
                                .rem_euclid(i64::from(cycle))
                                .div_euclid(interval)
                                .cast_unsigned()
                                .rotate_left(32),
                        at,
                    ));
                }
            }
        }
        falls
    }
}

/// How the Casebook tells what the subject takes.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Chronicle {
    /// Intakes at dated instants, read about the present.
    #[default]
    Log,
    /// Rituals kept day after day, read over one Cycle once settled.
    Routine,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Casebook {
    /// The key the last intake or Ritual took.
    #[serde(default)]
    minted: u64,
    #[serde(default)]
    pub chronicle: Chronicle,
    #[serde(default)]
    pub phase_days: u32,
    pub subject: Subject,
    #[serde(default)]
    pub holding: Vec<Holding>,
    #[serde(default)]
    pub intake: Vec<Entry>,
    #[serde(default)]
    pub ritual: Vec<Ritual>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use druggie_engine::{
        ensemble::{Reading, Streams, simulate},
        model::Model,
        posterior::Posterior,
    };

    /// One civil schedule must round-trip between clocks, including dates
    /// before the epoch. A dated dose may change neither its phase nor its noise.
    #[test]
    fn the_log_unrolls_the_settled_cycle_before_a_one_off() -> Result<()> {
        let ledger = Ledger::embedded()?;
        let model = Model::compile(&ledger);
        let posterior = Posterior::prior(ledger.seal, &model, 64, 7);
        let zone = TimeZone::UTC;
        let anchor: Timestamp = "1969-12-30T00:00:00Z".parse()?;
        let today = zone.to_datetime(anchor).date();
        let mut book: Casebook = toml::from_str(
            r#"
chronicle = "routine"
phase_days = 2
[subject]
weight_kg = 70.0
sex = "male"
[[ritual]]
key = 1
vehicle = "caffeine"
at = "09:00:00"
every_days = 2
first_day = 1
servings = 100.0
[[intake]]
key = 2
vehicle = "ephedrine-sulphate"
at = "1969-12-30T12:00:00Z"
servings = 25.0
"#,
        )?;
        let window = Window {
            anchor,
            left_h: 0.0,
            span_h: 48.0,
        };
        let run = |b: &Casebook| {
            let (mut case, strays) = b.case(&ledger, window, &zone);
            assert_eq!(strays, Vec::<String>::new());
            case.grid = vec![0.0, 9.0, 12.0, 14.0, 48.0];
            simulate(&model, &posterior, &case, 8, Streams::BASE)
        };
        assert_eq!(book.cycle_day(today), 0);
        let periodic = run(&book);
        book.chronicle = Chronicle::Log;
        let dated = run(&book);
        let cycle_pressure = periodic.pressure_curve();
        let dated_pressure = dated.pressure_curve();
        assert!(cycle_pressure[3] > cycle_pressure[0]);
        assert!((cycle_pressure[0] - cycle_pressure[4]).abs() < 1e-3);
        for (a, b) in cycle_pressure.iter().zip(dated_pressure) {
            assert!(
                (a - b).abs() < 1e-3,
                "ΔMAP differs between clocks: {a} vs {b}"
            );
        }
        let caf = ledger.substances.place(&Name::new("caffeine"));
        let eph = ledger.substances.place(&Name::new("ephedrine"));
        for twin in 0..periodic.twins() {
            let read = |raw: &druggie_engine::ensemble::Raw, time, substance| {
                raw.at(Reading::Concentration, twin, time, substance)
            };
            let start = read(&periodic, 0, caf);
            assert!(
                (start - read(&periodic, 4, caf)).abs() < 1e-4 * (1.0 + start),
                "twin {twin}: {start} -> {}",
                read(&periodic, 4, caf)
            );
            for time in 0..5 {
                let expected = read(&periodic, time, caf);
                assert!((read(&dated, time, caf) - expected).abs() < 2e-4 * (1.0 + expected));
                assert_eq!(read(&periodic, time, eph), 0.0);
            }
            assert_eq!(read(&dated, 2, eph), 0.0);
            assert!(read(&dated, 3, eph) > 0.0);
        }
        Ok(())
    }
}

/// Days after which Rituals at these intervals all fall again as they did:
/// their least common multiple, or 1 for none.
pub fn cycle(intervals: impl IntoIterator<Item = u8>) -> u32 {
    const fn gcd(a: u32, b: u32) -> u32 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    intervals
        .into_iter()
        .map(u32::from)
        .fold(1, |cycle, every| cycle / gcd(cycle, every) * every)
}

/// Whether logged intakes put a substance in the body, and whether its Trace
/// is drawn unless the user says otherwise.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Presence {
    /// Nothing logged carries it or forms it.
    Absent,
    /// Formed, but not as the main fate of anything an intake carries.
    Minor,
    /// Carried by an intake, or what such a substance mostly becomes.
    Prominent,
}

/// A span of time, in hours from an anchor: an instant on the clock or, in a
/// Routine, the Unix epoch standing for the start of the Cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub anchor: Timestamp,
    pub left_h: f64,
    pub span_h: f64,
}

impl Window {
    /// Hours from the anchor to `instant`.
    pub fn hours(self, instant: Timestamp) -> f64 {
        instant.duration_since(self.anchor).as_secs_f64() / 3600.0
    }

    /// Hours from the anchor to the right edge.
    pub fn right_h(self) -> f64 {
        self.left_h + self.span_h
    }

    /// The same span of time, told from another anchor.
    pub fn rebased(self, anchor: Timestamp) -> Self {
        Self {
            anchor,
            left_h: self.left_h - self.hours(anchor),
            ..self
        }
    }

    /// The instant `hour` hours from the anchor.
    pub fn instant(self, hour: f64) -> Option<Timestamp> {
        self.anchor
            .checked_add(jiff::SignedDuration::from_secs_f64(hour * 3600.0))
            .ok()
    }

    /// Hours of `other` that this window covers.
    pub fn overlap(self, other: Self) -> f64 {
        let on_clock = other.rebased(self.anchor);
        let overlap = self.right_h().min(on_clock.right_h()) - self.left_h.max(on_clock.left_h);
        if overlap + 1e-8 >= other.span_h {
            other.span_h
        } else {
            overlap.max(0.0)
        }
    }

    /// Steps the grid divides the window into: none longer than [`STEP_H`]
    /// unless the window is too wide for that, and enough to draw a narrow
    /// window smoothly.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to [LEAST_SEGMENTS, MOST_SEGMENTS]"
    )]
    fn segments(self) -> u32 {
        (self.span_h / STEP_H)
            .ceil()
            .clamp(LEAST_SEGMENTS, MOST_SEGMENTS) as u32
    }

    /// Whether a grid over this window covers `visible` and is fine enough to
    /// draw it.
    pub fn resolves(self, visible: Self) -> bool {
        let visible = visible.rebased(self.anchor);
        let step = self.span_h / f64::from(self.segments());
        self.left_h <= visible.left_h + 1e-8
            && self.right_h() >= visible.right_h() - 1e-8
            && step
                <= (visible.span_h / LEAST_VISIBLE).min(STEP_H.max(visible.span_h / MOST_SEGMENTS))
                    + 1e-8
    }
}

impl Casebook {
    /// The record at `path`, or a fresh one for the ledger's reference adult.
    pub fn open(path: &Path, ledger: &Ledger) -> Result<Self> {
        match fs::metadata(path) {
            Ok(info) => ensure!(
                info.is_file(),
                "expected a casebook file at {}",
                path.display()
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !path.is_symlink() => {
                return Ok(Self {
                    minted: 0,
                    phase_days: 0,
                    subject: Subject {
                        sex: ledger.reference.sex.into(),
                        weight_kg: ledger.reference.weight_kg,
                    },
                    chronicle: Chronicle::Log,
                    holding: Vec::new(),
                    intake: Vec::new(),
                    ritual: Vec::new(),
                });
            }
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("inspect the casebook at {}", path.display()));
            }
        }
        let text = fs::read_to_string(path)
            .with_context(|| format!("read the casebook at {}", path.display()))?;
        // A TOML source excerpt can quote a whole private record.
        let mut casebook: Self = toml::from_str(&text).map_err(|mut fault: toml::de::Error| {
            let location = fault
                .span()
                .and_then(|span| text.get(..span.start))
                .map_or_else(String::new, |prefix| {
                    format!(":{}", prefix.split('\n').count())
                });
            fault.set_input(None);
            anyhow::Error::new(fault).context(format!(
                "parse the casebook at {}{location}",
                path.display()
            ))
        })?;
        ensure!(
            casebook.subject.weight_kg.is_finite() && casebook.subject.weight_kg > 0.0,
            "the casebook at {} needs a positive, finite weight",
            path.display()
        );
        // Handwritten records can omit the high-water mark. No future edit
        // may inherit an existing row's identity or its noise.
        let mut keys = std::collections::HashSet::new();
        for (key, servings) in casebook
            .intake
            .iter()
            .map(|entry| (entry.key, entry.servings))
            .chain(
                casebook
                    .ritual
                    .iter()
                    .map(|ritual| (ritual.key, ritual.servings)),
            )
        {
            ensure!(
                keys.insert(key),
                "the casebook at {} repeats key {key}",
                path.display()
            );
            ensure!(
                servings.is_finite() && servings >= 0.0,
                "the casebook at {} needs a finite, nonnegative serving count for key {key}",
                path.display()
            );
            casebook.minted = casebook.minted.max(key);
        }
        for ritual in &casebook.ritual {
            ensure!(
                (1..=LONGEST_INTERVAL).contains(&ritual.every_days)
                    && (1..=ritual.every_days).contains(&ritual.first_day),
                "the casebook at {} has an invalid schedule for key {}: a Ritual falls every 1 \
                 to {LONGEST_INTERVAL} days, first within its interval",
                path.display(),
                ritual.key,
            );
        }
        ensure!(
            casebook.cycle_days() <= LONGEST_CYCLE,
            "the Rituals in the casebook at {} line up only every {} days; a Routine spans at \
             most {LONGEST_CYCLE}",
            path.display(),
            casebook.cycle_days(),
        );
        Ok(casebook)
    }

    /// Stage privately in the destination directory and commit a whole record.
    pub fn inscribe(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).context("serialise the casebook")?;
        let target = if path.is_symlink() {
            path.canonicalize()
                .with_context(|| format!("resolve the casebook at {}", path.display()))?
        } else {
            path.to_path_buf()
        };
        let mut options = atomic_write_file::OpenOptions::new();
        #[cfg(unix)]
        {
            use atomic_write_file::unix::OpenOptionsExt as _;
            use std::os::unix::fs::OpenOptionsExt as _;

            options
                .mode(0o600)
                .preserve_mode(false)
                .preserve_owner(false);
        }
        let mut scratch = options
            .open(&target)
            .with_context(|| format!("stage the casebook beside {}", target.display()))?;
        scratch
            .write_all(text.as_bytes())
            .with_context(|| format!("write the casebook beside {}", target.display()))?;
        scratch
            .commit()
            .with_context(|| format!("replace the casebook at {}", target.display()))
    }

    /// Record one usual serving, or leave the Casebook untouched if every
    /// key has been issued. A Routine repeats at the nearest five minutes.
    pub fn take(
        &mut self,
        vehicle: &ledger::Vehicle,
        now: Timestamp,
        zone: &TimeZone,
    ) -> Result<u64> {
        let key = self
            .minted
            .checked_add(1)
            .context("This Casebook has used its last intake key.")?;
        let servings = vehicle.serving.usual;
        let vehicle = vehicle.id.as_str().to_owned();
        match self.chronicle {
            Chronicle::Log => self.intake.push(Entry {
                key,
                at: now,
                vehicle,
                servings,
                fed: false,
            }),
            Chronicle::Routine => {
                let at = now
                    .to_zoned_datetime(zone.clone())
                    .time()
                    .round((jiff::Unit::Minute, 5))
                    .context("round the Ritual to five minutes")?;
                self.ritual.push(Ritual {
                    key,
                    at,
                    every_days: 1,
                    first_day: 1,
                    vehicle,
                    servings,
                    fed: false,
                });
            }
        }
        self.minted = key;
        Ok(key)
    }

    /// The length of the Routine's Cycle, in days.
    pub fn cycle_days(&self) -> u32 {
        cycle(self.ritual.iter().map(|ritual| ritual.every_days))
    }

    /// Zero-based Cycle day at a calendar date.
    pub fn cycle_day(&self, date: Date) -> i64 {
        let days = date.duration_since(CYCLE_EPOCH).as_secs() / 86_400;
        (days + i64::from(self.phase_days)).rem_euclid(i64::from(self.cycle_days()))
    }

    /// Whether the chronicle in use holds nothing taken.
    pub const fn is_blank(&self) -> bool {
        match self.chronicle {
            Chronicle::Log => self.intake.is_empty() && self.ritual.is_empty(),
            Chronicle::Routine => self.ritual.is_empty(),
        }
    }

    /// Per substance, in ledger order, its Presence given what the chronicle
    /// in use holds. `share` gives a route's typical share of its source's
    /// clearance.
    pub fn census(&self, ledger: &Ledger, share: impl Fn(usize) -> f64) -> Vec<Presence> {
        let mut census = vec![Presence::Absent; ledger.substances.len()];
        let carried = self
            .ritual
            .iter()
            .map(|r| r.vehicle.as_str())
            .chain(
                self.intake
                    .iter()
                    .filter(|_| self.chronicle == Chronicle::Log)
                    .map(|e| e.vehicle.as_str()),
            )
            .filter_map(|vehicle| ledger.vehicles.get(&Name::new(vehicle)))
            .flat_map(|vehicle| &vehicle.content)
            .filter_map(|content| ledger.substances.position(&content.substance));
        for substance in carried {
            census[substance] = Presence::Prominent;
        }
        let ends = |route: &Route| {
            let source = ledger.substances.position(&route.source);
            let product = route
                .product
                .as_ref()
                .and_then(|product| ledger.substances.position(product));
            (source, product)
        };
        // What a carried substance mostly becomes is prominent too.
        let mains: Vec<usize> = (0..census.len())
            .filter(|&substance| census[substance] == Presence::Prominent)
            .filter_map(|substance| {
                ledger
                    .routes
                    .iter()
                    .enumerate()
                    .filter(|(_, route)| ends(route).0 == Some(substance))
                    .max_by(|(a, _), (b, _)| share(*a).total_cmp(&share(*b)))
                    .and_then(|(_, route)| ends(route).1)
            })
            .collect();
        for product in mains {
            census[product] = Presence::Prominent;
        }
        // Routes may chain, and need not be listed source before product.
        let mut grew = true;
        while grew {
            grew = false;
            for route in &ledger.routes {
                if let (Some(source), Some(product)) = ends(route)
                    && census[source] != Presence::Absent
                    && census[product] == Presence::Absent
                {
                    census[product] = Presence::Minor;
                    grew = true;
                }
            }
        }
        census
    }

    /// The case the engine runs for `window`, and every stray name met. In a
    /// Routine, `window` counts hours from the start of the Cycle.
    pub fn case(&self, ledger: &Ledger, window: Window, zone: &TimeZone) -> (Case, Vec<String>) {
        let mut strays = Vec::new();
        let midnight = |date: Date| {
            date.to_zoned_datetime(zone.clone())
                .map_or(f64::NAN, |zoned| window.hours(zoned.timestamp()))
        };
        let mut episodes = Vec::new();
        for holding in &self.holding {
            let Some(factor) = ledger.factors.position(&Name::new(&holding.factor)) else {
                strays.push(format!("factor {}", holding.factor));
                continue;
            };
            let Some(level) = ledger.factors[factor]
                .level
                .iter()
                .position(|level| level.id.as_str() == holding.level)
            else {
                strays.push(format!("level {} of {}", holding.level, holding.factor));
                continue;
            };
            // A Routine is kept for good, and holds its Factors throughout.
            let (from, until) = match self.chronicle {
                Chronicle::Log => (
                    holding.since.map_or(f64::NEG_INFINITY, midnight),
                    holding.until.map_or(f64::INFINITY, midnight),
                ),
                Chronicle::Routine => (f64::NEG_INFINITY, f64::INFINITY),
            };
            if from.is_nan() || until.is_nan() {
                strays.push(format!("the dates of {}", holding.factor));
                continue;
            }
            episodes.push(Episode {
                factor,
                level,
                from,
                until,
                share: 1.0,
            });
        }
        for (factor, entry) in ledger.factors.iter().enumerate() {
            for (level, held) in entry.level.iter().enumerate() {
                if let Some(Implication::Sex(sex)) = held.implied
                    && Sex::from(sex) == self.subject.sex
                {
                    episodes.push(Episode {
                        factor,
                        level,
                        from: f64::NEG_INFINITY,
                        until: f64::INFINITY,
                        share: 1.0,
                    });
                }
            }
        }

        let mut vehicle = |name: &str| {
            let found = ledger.vehicles.position(&Name::new(name));
            if found.is_none() {
                strays.push(format!("product {name}"));
            }
            found
        };
        let left = window.left_h;
        let (start, draughts, cycle_h) = match self.chronicle {
            Chronicle::Log => {
                let mut draughts: Vec<Draught> = self
                    .intake
                    .iter()
                    .filter(|entry| {
                        (left - MEMORY_H..=window.right_h()).contains(&window.hours(entry.at))
                    })
                    .filter_map(|entry| {
                        Some(Draught {
                            key: entry.key,
                            at: window.hours(entry.at),
                            vehicle: vehicle(&entry.vehicle)?,
                            servings: entry.servings,
                            fed: entry.fed,
                        })
                    })
                    .collect();
                let start = draughts
                    .iter()
                    .map(|draught| draught.at)
                    .fold(left, f64::min);
                if self.ritual.is_empty() {
                    (start, draughts, None)
                } else {
                    let cycle_h = 24.0 * f64::from(self.cycle_days());
                    // Initialize from a whole, undisturbed Cycle. A daylight-saving
                    // transition is an actual timing change, not a shorter or
                    // longer interval to repeat into the infinite past.
                    let mut horizon = start - MEMORY_H;
                    loop {
                        let candidate = horizon - cycle_h;
                        let clock_change = window
                            .instant(candidate)
                            .and_then(|at| zone.following(at).next())
                            .map(|change| window.hours(change.timestamp()))
                            .filter(|at| *at < horizon);
                        let change = episodes
                            .iter()
                            .flat_map(|e| [e.from, e.until])
                            .chain(clock_change)
                            .filter(|at| *at > candidate && *at < horizon)
                            .min_by(f64::total_cmp);
                        if let Some(at) = change {
                            horizon = at;
                        } else {
                            break;
                        }
                    }
                    let start = horizon - cycle_h;
                    let history = Window {
                        left_h: start,
                        span_h: window.right_h() - start,
                        ..window
                    };
                    for ritual in &self.ritual {
                        if let Some(vehicle) = vehicle(&ritual.vehicle) {
                            draughts.extend(
                                ritual
                                    .dated(history, zone, self.phase_days, self.cycle_days())
                                    .into_iter()
                                    .map(|(key, at)| Draught {
                                        key,
                                        at: window.hours(at),
                                        vehicle,
                                        servings: ritual.servings,
                                        fed: ritual.fed,
                                    }),
                            );
                        }
                    }
                    (start, draughts, Some(cycle_h))
                }
            }
            Chronicle::Routine => {
                let cycle = self.cycle_days();

                let mut draughts = Vec::new();
                for ritual in &self.ritual {
                    let Some(vehicle) = vehicle(&ritual.vehicle) else {
                        continue;
                    };
                    for (fall, at) in (0_u64..).zip(ritual.falls(cycle)) {
                        draughts.push(Draught {
                            key: ritual.key ^ fall.rotate_left(32),
                            at,
                            vehicle,
                            servings: ritual.servings,
                            fed: ritual.fed,
                        });
                    }
                }
                (0.0, draughts, Some(24.0 * f64::from(cycle)))
            }
        };
        let segments = window.segments();
        let case = Case {
            start,
            weight_kg: self.subject.weight_kg,
            episodes,
            draughts,
            grid: (0..=segments)
                .map(|reading| left + window.span_h * (f64::from(reading) / f64::from(segments)))
                .collect(),
            cycle_h,
        };
        (case, strays)
    }
}
