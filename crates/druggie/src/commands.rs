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

const LOG_INTAKE: [Shortcut; 1] = bare('N');
const SHOW_SCOPE: [Shortcut; 1] = bare('1');
const SHOW_LEDGER: [Shortcut; 1] = bare('2');
const SWAP_READING: [Shortcut; 1] = bare('R');

const EDICTS: [CommandSpec<Edict, Context>; 4] = [
    CommandSpec::new(
        Edict::LogIntake,
        "casebook.log_intake",
        "Log an intake",
        CommandScope::Global,
    )
    .with_detail("Adds an intake of the last vehicle used, taken now.")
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
];

const SCOPE_GESTURES: [GuideGesture; 1] = [GuideGesture::new(
    "Read a moment",
    "Rest the pointer on the Scope to read every trace at that time.",
    &[],
)];

pub const SCOPE_GUIDE_GROUPS: [GuideGroup; 1] = [GuideGroup::new("SCOPE", &SCOPE_GESTURES)];
pub const LEDGER_GUIDE_GROUPS: [GuideGroup; 0] = [];

pub fn canon() -> &'static CommandCanon<Edict, Context> {
    static CANON: OnceLock<CommandCanon<Edict, Context>> = OnceLock::new();
    CANON.get_or_init(|| CommandCanon::new(&EDICTS))
}
