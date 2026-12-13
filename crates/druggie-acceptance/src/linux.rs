//! A synthetic Casebook crosses a process boundary. Only the file and
//! pixels can pass the story; the witness tells us where and when to look.

use std::{env, path::Path, time::Duration};

use anyhow::{Context as _, Result, ensure};
use druggie_contract::{Target, UI_FINGERPRINT};
use egui_tester::{
    AppCommand, Application, Condition, Graphics, Key, Motion, Network, PixelRegion,
    ReactionBudget, Story, Testbed, WindowQuery,
};
use serde::Deserialize;

const WAIT: Duration = Duration::from_secs(30);

const CASEBOOK: &str = "xdg/data/druggie/casebook.toml";

#[derive(Deserialize)]
struct Observation {
    contract: String,
    mode: String,
    intakes: usize,
    apportioned: bool,
}

#[derive(Deserialize, PartialEq)]
struct Record {
    intake: Vec<Intake>,
    holding: Vec<Holding>,
    #[serde(flatten)]
    rest: toml::Table,
}

#[derive(Deserialize, PartialEq)]
struct Intake {
    key: u64,
    fed: bool,
    #[serde(flatten)]
    details: toml::Table,
}

#[derive(Deserialize, PartialEq)]
struct Holding {
    factor: String,
    level: String,
    #[serde(flatten)]
    span: toml::Table,
}

pub fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let binary = args.next().context("missing Druggie binary")?;
    let artifacts = args.next().context("missing artifacts directory")?;
    ensure!(args.next().is_none(), "unexpected argument");
    let binary = Path::new(&binary).canonicalize()?;
    let artifacts = Path::new(&artifacts);
    Testbed::builder().failure_artifacts(artifacts).run(|bed| {
        casebook(bed, &binary, artifacts).map_err(|error| egui_tester::Error::Verdict {
            detail: format!("{error:#}"),
        })
    })?;
    Ok(())
}

fn launch<'a>(bed: &'a Testbed, binary: &Path) -> Result<Application<'a>> {
    Ok(bed.launch(
        AppCommand::new(binary)
            .graphics(Graphics::Software)
            .network(Network::Deny)
            .runtime(Duration::from_secs(180))
            .witness("probes/druggie.observations"),
    )?)
}

fn bind<'app, 'bed>(
    bed: &'bed Testbed,
    app: &'app Application<'bed>,
) -> Result<Story<'app, 'bed, Observation>> {
    let mut story = Story::<Observation>::bind(
        bed,
        app,
        WindowQuery::title_exact("druggie"),
        ReactionBudget::functional(WAIT),
    )?;
    let first = story.ready(WAIT)?;
    ensure!(
        first.state.contract == UI_FINGERPRINT,
        "wrong Druggie UI contract"
    );
    Ok(story)
}

// A presented edit can precede both the worker's answer and the settled
// writer. Observe the file through the Testbed, never via the guest's path.
fn saved(
    bed: &Testbed,
    app: &Application<'_>,
    story: &mut Story<'_, '_, Observation>,
    phase: &str,
    check: impl Fn(&Record) -> bool,
) -> Result<Record> {
    let mut saved = None;
    let _frame = story.probe_mut().wait_checked(app, WAIT, phase, |frame| {
        if !frame.state.apportioned {
            return Err("waiting for the current Scope".to_owned());
        }
        let text = bed
            .read_private_to_string(CASEBOOK)
            .map_err(|error| error.to_string())?;
        let book: Record = toml::from_str(&text).map_err(|error| error.to_string())?;
        if !check(&book) {
            return Err("unexpected Casebook on disk".to_owned());
        }
        saved = Some(book);
        Ok(())
    })?;
    saved.context("no Casebook witnessed")
}

fn casebook(bed: &Testbed, binary: &Path, artifacts: &Path) -> Result<()> {
    let app = launch(bed, binary)?;
    let mut story = bind(bed, &app)?;
    let _logged = story
        .key(Key::Character('n'))?
        .until(Condition::<Observation>::new("first intake", |s| {
            s.intakes == 1
        }))?;
    let mut first = saved(bed, &app, &mut story, "log one intake", |book| {
        matches!(
            book.intake.as_slice(),
            [Intake {
                key: 1,
                fed: false,
                ..
            }]
        ) && book.holding.is_empty()
    })?;
    let _edited = story.click(Target::WithFood)?.next_frame()?;
    first.intake[0].fed = true;
    let _fed = saved(bed, &app, &mut story, "edit only WITH FOOD", |book| {
        book.intake == first.intake && book.holding.is_empty()
    })?;
    let _clicked = story.click(Target::Intake(1))?.next_frame()?;
    let editor = Target::WithFood.to_string();
    let _closed = story
        .probe_mut()
        .wait(&app, WAIT, "intake editor closed", |frame| {
            frame.anchor(&editor).is_none()
        })?;
    let _opened = story.click(Target::AddFactor)?.next_frame()?;
    let _search = story
        .probe_mut()
        .wait_focus(&app, &Target::FactorSearch.to_string(), WAIT)?;
    let _query = story.type_text("liver")?.next_frame()?;
    let _held = story.key(Key::Return)?.next_frame()?;
    let held = saved(bed, &app, &mut story, "hold the selected Factor", |book| {
        book.intake == first.intake
            && matches!(book.holding.as_slice(), [row] if row.factor == "cirrhosis" && row.level == "established" && row.span.is_empty())
    })?;
    let _finished = story.finish()?;
    app.terminate()?;

    let restart = launch(bed, binary)?;
    let mut restored = bind(bed, &restart)?;
    let _current = restored.wait_within(
        WAIT,
        Condition::<Observation>::new("restored Scope", |s| s.intakes == 1 && s.apportioned),
    )?;
    read_scope(&mut restored, artifacts)?;

    // Append after restart: even a valid file left untouched on disk
    // would not show that the application actually recovered every edit.
    let _logged = restored
        .key(Key::Character('n'))?
        .until(Condition::<Observation>::new("second intake", |s| {
            s.intakes == 2
        }))?;
    let _appended = saved(
        bed,
        &restart,
        &mut restored,
        "preserve the original intake and Factor",
        |book| {
            book.holding == held.holding
                && matches!(book.intake.as_slice(), [old, Intake {key: 2, fed: false, ..}] if old == &held.intake[0])
        },
    )?;
    let _finished = restored.finish()?;
    restart.terminate()?;
    handwritten_routine(bed, binary)
}

// The controls have coarser stops than a hand-authored Casebook. A single
// edit must not replace neighboring values with their displayed detents.
fn handwritten_routine(bed: &Testbed, binary: &Path) -> Result<()> {
    const BOOK: &str = r#"# Handwritten
chronicle = "routine"
minted = 1
phase_days = 2
intake = []
holding = []

[subject]
weight_kg = 70.0
sex = "male"

[[ritual]]
key = 1
vehicle = "caffeine"
at = "11:43:53.432"
every_days = 2
first_day = 1
servings = 25.0
fed = false
"#;
    let _fixture = bed.write_private(CASEBOOK, BOOK)?;
    let app = launch(bed, binary)?;
    let mut story = bind(bed, &app)?;
    let _open = story.click(Target::Intake(1))?.next_frame()?;
    let editor = Target::WithFood.to_string();
    let _shown = story.probe_mut().wait(&app, WAIT, "Ritual open", |frame| {
        frame.anchor(&editor).is_some() && frame.state.apportioned
    })?;
    ensure!(
        bed.read_private_to_string(CASEBOOK)? == BOOK,
        "viewing the Routine rewrote the Casebook"
    );
    let expected: Record = toml::from_str(&BOOK.replace("fed = false", "fed = true"))?;
    let _edited = story.click(Target::WithFood)?.next_frame()?;
    let _fed = saved(
        bed,
        &app,
        &mut story,
        "edit only the Ritual's food flag",
        |book| *book == expected,
    )?;
    let _finished = story.finish()?;
    app.terminate()?;
    Ok(())
}

fn read_scope(story: &mut Story<'_, '_, Observation>, artifacts: &Path) -> Result<()> {
    let _away = story
        .point(Target::Intake(1), Motion::default())?
        .next_frame()?;
    let plot = PixelRegion::anchor(&story.anchor(Target::Plot)?);
    let clear = story.capture()?;
    clear.save_png(artifacts.join("restored.png"))?;
    let _read = story.point(Target::Plot, Motion::default())?.next_frame()?;
    // Surface submission can precede X11 readback. Fence on the plot,
    // not the water or the moving hands in the inspector.
    let reticle = story
        .session()
        .wait_changed_region(&clear, plot, 0.002, 32, WAIT)?;
    reticle.save_png(artifacts.join("reticle.png"))?;
    let _ledger = story
        .key(Key::Character('2'))?
        .until(Condition::<Observation>::new("Ledger", |s| {
            s.mode == "ledger"
        }))?;
    let ledger = story
        .session()
        .wait_changed_region(&clear, plot, 0.04, 32, WAIT)?;
    ledger.save_png(artifacts.join("ledger.png"))?;

    // Count ink, not motion: a moving hairline, a blank replacement
    // panel or the border of a card cannot stand in for its contents.
    let traces = ink(&clear.crop(plot)?);
    let card = ink(&reticle.crop(plot)?);
    let page = ink(&ledger.crop(plot)?);
    ensure!(
        traces.amber > 400 && traces.green > 400,
        "missing restored traces: {traces:?}"
    );
    ensure!(
        card.amber > traces.amber + 80 && card.green > traces.green + 100,
        "missing Reticle readings: {traces:?} to {card:?}"
    );
    ensure!(
        page.text > 3_000 && page.green < 100,
        "Ledger text did not replace the Scope: {page:?}"
    );
    Ok(())
}

#[derive(Debug, Default)]
struct Ink {
    amber: usize,
    green: usize,
    text: usize,
}

fn ink(frame: &egui_tester::Frame) -> Ink {
    let mut ink = Ink::default();
    for rgb in frame.rgba().as_chunks::<4>().0 {
        let (r, g, b) = (rgb[0], rgb[1], rgb[2]);
        if r > 150 && r.saturating_sub(b) > 80 && r.saturating_sub(g) > 26 {
            ink.amber += 1;
        } else if g > 135 && g.saturating_sub(r) > 50 {
            ink.green += 1;
        } else if r > 128 && r.abs_diff(g) < 33 && g.abs_diff(b) < 37 {
            ink.text += 1;
        }
    }
    ink
}
