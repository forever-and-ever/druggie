//! Druggie's native Poolrooms graft.

mod app;
mod application_paths;
mod casebook;
mod commands;
mod configuration;
mod dossier;
mod host;
mod outlook;
mod scope;

/// Run the native application.
pub fn run() -> anyhow::Result<()> {
    match std::env::args_os().nth(1) {
        Some(argument) if argument == "--version" || argument == "-V" => {
            println!("druggie {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(_) => {
            println!(
                "usage: druggie\n\nEstimate caffeine, its metabolites and oral ephedrine remaining in a body."
            );
            Ok(())
        }
        None => {
            let ctx = egui::Context::default();
            brass_poolrooms::chrome::install(&ctx);
            host::run(eternalist_apps::Ingress::Desktop, ctx)
        }
    }
}
