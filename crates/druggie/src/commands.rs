use std::sync::OnceLock;

use eternalist_apps::{
    command_guide::{GuideGesture, GuideGroup},
    commands::{CommandCanon, CommandScope, CommandSpec, Shortcut, ShortcutKey, ShortcutModifiers},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edict {
    Take,
    ShowScope,
    ShowLedger,
    SwapReading,
    ResetView,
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

const TAKE: [Shortcut; 1] = bare('N');
const SHOW_SCOPE: [Shortcut; 1] = bare('1');
const SHOW_LEDGER: [Shortcut; 1] = bare('2');
const SWAP_READING: [Shortcut; 1] = bare('R');
const RESET_VIEW: [Shortcut; 1] = [Shortcut::new(ShortcutModifiers::ALT, ShortcutKey::Home)];

const EDICTS: [CommandSpec<Edict, Context>; 5] = [
    CommandSpec::new(
        Edict::Take,
        "casebook.log_intake",
        "Add an intake",
        CommandScope::Global,
    )
    .with_detail(
        "Adds another of what you last had: taken now, or in a routine daily at this time.",
    )
    .with_default_shortcuts(&TAKE),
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
        "Cycle graph reading",
        CommandScope::Context(Context::Scope),
    )
    .with_detail("Cycles through amount, plasma concentration and the caffeine pressure response.")
    .with_default_shortcuts(&SWAP_READING),
    CommandSpec::new(
        Edict::ResetView,
        "scope.back_to_now",
        "Reset the view",
        CommandScope::Context(Context::Scope),
    )
    .with_detail(
        "Returns the Scope to now, or to the whole routine. Double-clicking the Scope does the \
         same.",
    )
    .with_default_shortcuts(&RESET_VIEW),
];

const SCOPE_GESTURES: [GuideGesture; 3] = [
    GuideGesture::new(
        "Read a moment",
        "Rest the pointer on the Scope to read every trace at that time.",
        &[],
    ),
    GuideGesture::new(
        "Zoom",
        "Scroll or pinch over the Scope to zoom about the pointer.",
        &[],
    ),
    GuideGesture::new(
        "Move through time",
        "Drag the Scope, or scroll sideways.",
        &[],
    ),
];

pub const SCOPE_GUIDE_GROUPS: [GuideGroup; 1] = [GuideGroup::new("SCOPE", &SCOPE_GESTURES)];
pub const LEDGER_GUIDE_GROUPS: [GuideGroup; 0] = [];

pub fn canon() -> &'static CommandCanon<Edict, Context> {
    static CANON: OnceLock<CommandCanon<Edict, Context>> = OnceLock::new();
    CANON.get_or_init(|| CommandCanon::new(&EDICTS))
}
