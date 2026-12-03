use eternalist_apps::commands::RepeatPolicy;

use std::sync::OnceLock;

use eternalist_apps::{
    command_guide::{GuideGesture, GuideGroup},
    commands::{CommandCanon, CommandScope, CommandSpec, Shortcut, ShortcutKey, ShortcutModifiers},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edict {
    LogIntake,
    ShowScope,
    ShowLedger,
    SwapReading,
    ZoomIn,
    ZoomOut,
    PanBack,
    PanAhead,
    BackToNow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Context {
    Scope,
    Ledger,
}

const fn bare(key: char) -> [Shortcut; 1] {
    [Shortcut::new(
        ShortcutModifiers::NONE,
        ShortcutKey::Character(key),
    )]
}

const fn alt(key: ShortcutKey) -> [Shortcut; 1] {
    [Shortcut::new(ShortcutModifiers::ALT, key)]
}

const LOG_INTAKE: [Shortcut; 1] = bare('N');
const SHOW_SCOPE: [Shortcut; 1] = bare('1');
const SHOW_LEDGER: [Shortcut; 1] = bare('2');
const SWAP_READING: [Shortcut; 1] = bare('R');
const ZOOM_IN: [Shortcut; 1] = alt(ShortcutKey::ArrowUp);
const ZOOM_OUT: [Shortcut; 1] = alt(ShortcutKey::ArrowDown);
const PAN_BACK: [Shortcut; 1] = alt(ShortcutKey::ArrowLeft);
const PAN_AHEAD: [Shortcut; 1] = alt(ShortcutKey::ArrowRight);
const BACK_TO_NOW: [Shortcut; 1] = alt(ShortcutKey::Home);

const EDICTS: [CommandSpec<Edict, Context>; 9] = [
    CommandSpec::new(
        Edict::LogIntake,
        "casebook.log_intake",
        "Log an intake",
        CommandScope::Global,
    )
    .with_detail("Adds another of what you last had, taken now.")
    .with_default_shortcuts(&LOG_INTAKE),
    CommandSpec::new(
        Edict::ShowScope,
        "view.scope",
        "Scope",
        CommandScope::Global,
    )
    .with_detail("Shows what remains in the body over time.")
    .with_default_shortcuts(&SHOW_SCOPE),
    CommandSpec::new(
        Edict::ShowLedger,
        "view.ledger",
        "Ledger",
        CommandScope::Global,
    )
    .with_detail("Shows the model, its evidence and what it assumes.")
    .with_default_shortcuts(&SHOW_LEDGER),
    CommandSpec::new(
        Edict::SwapReading,
        "scope.swap_reading",
        "Swap amount and concentration",
        CommandScope::Context(Context::Scope),
    )
    .with_detail("Draws milligrams in the body, or milligrams per litre of plasma.")
    .with_default_shortcuts(&SWAP_READING),
    CommandSpec::new(
        Edict::ZoomIn,
        "scope.zoom_in",
        "Zoom in time",
        CommandScope::Context(Context::Scope),
    )
    .with_default_shortcuts(&ZOOM_IN)
    .with_repeat(RepeatPolicy::Allow),
    CommandSpec::new(
        Edict::ZoomOut,
        "scope.zoom_out",
        "Zoom out in time",
        CommandScope::Context(Context::Scope),
    )
    .with_default_shortcuts(&ZOOM_OUT)
    .with_repeat(RepeatPolicy::Allow),
    CommandSpec::new(
        Edict::PanBack,
        "scope.pan_back",
        "Pan back in time",
        CommandScope::Context(Context::Scope),
    )
    .with_default_shortcuts(&PAN_BACK)
    .with_repeat(RepeatPolicy::Allow),
    CommandSpec::new(
        Edict::PanAhead,
        "scope.pan_ahead",
        "Pan ahead in time",
        CommandScope::Context(Context::Scope),
    )
    .with_default_shortcuts(&PAN_AHEAD)
    .with_repeat(RepeatPolicy::Allow),
    CommandSpec::new(
        Edict::BackToNow,
        "scope.back_to_now",
        "Back to now",
        CommandScope::Context(Context::Scope),
    )
    .with_default_shortcuts(&BACK_TO_NOW),
];

const SCOPE_GESTURES: [GuideGesture; 4] = [
    GuideGesture::new(
        "Read a moment",
        "Rest the pointer on the Scope to read every trace at that time.",
        &[],
    ),
    GuideGesture::new(
        "Zoom in time",
        "Scroll to zoom about the pointer, or pinch to zoom around your fingers.",
        &[],
    ),
    GuideGesture::new(
        "Pan in time",
        "Drag or scroll sideways to move through time.",
        &[],
    ),
    GuideGesture::new(
        "Back to now",
        "Double-click the Scope to return to now.",
        &[],
    ),
];

pub const SCOPE_GUIDE_GROUPS: [GuideGroup; 1] = [GuideGroup::new("SCOPE", &SCOPE_GESTURES)];
pub const LEDGER_GUIDE_GROUPS: [GuideGroup; 0] = [];

pub fn canon() -> &'static CommandCanon<Edict, Context> {
    static CANON: OnceLock<CommandCanon<Edict, Context>> = OnceLock::new();
    CANON.get_or_init(|| CommandCanon::new(&EDICTS))
}
