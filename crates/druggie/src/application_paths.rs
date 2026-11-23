use anyhow::Result;
pub use eternalist_apps::ApplicationPaths;
use eternalist_apps::ProductIdentity;
use std::path::PathBuf;

pub const PRODUCT: ProductIdentity = ProductIdentity::declare(
    druggie_contract::PRODUCT_IDENTIFIER,
    druggie_contract::PRODUCT_NAME,
);

/// Resolve the platform directories and create every root Druggie writes.
pub fn claim() -> Result<ApplicationPaths> {
    let paths = ApplicationPaths::claim(PRODUCT)?;
    paths.prepare()?;
    Ok(paths)
}

/// Druggie's files beneath the platform directories.
pub trait DruggiePaths {
    /// The subject's record: theirs, and worth backing up.
    fn casebook_path(&self) -> PathBuf;
    fn configuration_path(&self) -> PathBuf;
}

impl DruggiePaths for ApplicationPaths {
    fn casebook_path(&self) -> PathBuf {
        self.data.join("casebook.toml")
    }

    fn configuration_path(&self) -> PathBuf {
        self.config.join("druggie.toml")
    }
}
