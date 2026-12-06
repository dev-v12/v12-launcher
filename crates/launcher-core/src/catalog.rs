//! The apps the launcher manages: `catalog.json`, built into the launcher.

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

use crate::Result;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Catalog {
    pub apps: Vec<CatalogApp>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogApp {
    /// Matches `app` in the app's `latest.json`: lowercase letters, digits and `-`.
    pub id: String,
    pub name: String,
    /// One line under the name, e.g. "Record, edit and mix audio".
    #[serde(default)]
    pub tagline: String,
    /// A sentence or two on the card.
    #[serde(default)]
    pub description: String,
    /// The app's colour as `#rrggbb`, for its icon tile, version and name. A colour from the
    /// launcher's palette when left out.
    #[serde(default)]
    pub color: Option<String>,
    /// A short label beside the name, e.g. "Official" or "Beta".
    #[serde(default)]
    pub badge: Option<String>,
    /// Where the app's signed `latest.json` lives, usually
    /// `https://github.com/<owner>/<repo>/releases/latest/download/latest.json`.
    /// Its signature is read from the same address plus `.sig`.
    pub manifest_url: String,
}

impl Catalog {
    pub fn parse(json: &str) -> Result<Self> {
        let catalog: Catalog = serde_json::from_str(json).context("catalog.json isn't valid")?;
        let mut seen = std::collections::BTreeSet::new();
        for app in &catalog.apps {
            if !crate::manifest::valid_id(&app.id) {
                bail!(
                    "catalog.json: \"{}\" isn't a valid app id (use a-z, 0-9 and -)",
                    app.id
                );
            }
            if !seen.insert(app.id.as_str()) {
                bail!("catalog.json lists \"{}\" twice", app.id);
            }
        }
        Ok(catalog)
    }

    pub fn get(&self, id: &str) -> Option<&CatalogApp> {
        self.apps.iter().find(|a| a.id == id)
    }
}
