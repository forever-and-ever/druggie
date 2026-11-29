//! Embeds the ledger and the posterior forged from it. Every TOML leaf under
//! `ledger/` becomes one row of a generated table, so a new study file needs
//! no source edit. Both live inside this crate, since a published package
//! carries nothing from outside its own directory.

use std::{
    env,
    error::Error,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

fn main() -> Result<(), Box<dyn Error>> {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?)
        .join("ledger")
        .canonicalize()?;
    println!("cargo::rerun-if-changed={}", root.display());
    let mut leaves = Vec::new();
    gather(&root, &mut leaves)?;
    leaves.sort();
    let mut table = String::from("&[\n");
    for leaf in &leaves {
        let relative = leaf
            .strip_prefix(&root)?
            .iter()
            .map(|part| part.to_str().ok_or("a ledger path is not UTF-8"))
            .collect::<Result<Vec<_>, _>>()?
            .join("/");
        let leaf = leaf.display().to_string();
        writeln!(table, "    ({relative:?}, include_str!({leaf:?})),")?;
    }
    table.push_str("]\n");
    let out = PathBuf::from(env::var("OUT_DIR")?);
    fs::write(out.join("leaves.rs"), table)?;

    let posterior = root.with_file_name("posterior").join("posterior.bin");
    println!(
        "cargo::rerun-if-changed={}",
        posterior.with_file_name("").display()
    );
    let embedded = if posterior.is_file() {
        let posterior = posterior.display().to_string();
        format!("Some(include_bytes!({posterior:?}))\n")
    } else {
        "None\n".into()
    };
    fs::write(out.join("posterior.rs"), embedded)?;
    Ok(())
}

fn gather(directory: &Path, leaves: &mut Vec<PathBuf>) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            gather(&path, leaves)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension == "toml")
        {
            leaves.push(path);
        }
    }
    Ok(())
}
