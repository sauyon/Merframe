use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::Context;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::{Shared, ready};
use crate::error::{CommandError, CommandResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ArsenyxItem {
    pub unique_name: String,
    pub name: String,
    pub slug: String,
    pub category: String,
    pub display_class: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
pub struct ArsenyxCatalog {
    pub items: Vec<ArsenyxItem>,
    pub mods: Vec<String>,
    pub arcanes: Vec<String>,
}

#[derive(Deserialize)]
struct Upgrade {
    #[serde(rename = "uniqueName")]
    unique_name: String,
}

static CACHE: Mutex<Option<(Instant, ArsenyxCatalog)>> = Mutex::const_new(None);

async fn fetch<T: serde::de::DeserializeOwned>(
    http: &reqwest::Client,
    file: &str,
) -> anyhow::Result<T> {
    let mut response = http
        .get(format!("https://www.arsenyx.com/data/{file}.json"))
        .timeout(Duration::from_secs(30))
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(
            bytes.len() + chunk.len() <= 4 * 1024 * 1024,
            "Arsenyx catalog is too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).context("Reading the Arsenyx catalog")
}

/// Only public static catalogs are fetched. Inventory never leaves the app here.
#[tauri::command]
pub async fn arsenyx_catalog(state: Shared<'_>) -> CommandResult<ArsenyxCatalog> {
    let state = ready(&state).await?;
    let mut cache = CACHE.lock().await;
    if let Some((at, catalog)) = cache.as_ref()
        && at.elapsed() < Duration::from_secs(3600)
    {
        return Ok(catalog.clone());
    }
    let result: anyhow::Result<ArsenyxCatalog> = async {
        let (items, mods, arcanes) = tokio::try_join!(
            fetch::<HashMap<String, Vec<ArsenyxItem>>>(&state.http, "items-index"),
            fetch::<Vec<Upgrade>>(&state.http, "mods-all"),
            fetch::<Vec<Upgrade>>(&state.http, "arcanes-all"),
        )?;
        Ok(ArsenyxCatalog {
            items: items.into_values().flatten().collect(),
            mods: mods.into_iter().map(|item| item.unique_name).collect(),
            arcanes: arcanes.into_iter().map(|item| item.unique_name).collect(),
        })
    }
    .await;
    let catalog = result
        .context("Loading Arsenyx equipment and upgrades")
        .map_err(CommandError::from)?;
    *cache = Some((Instant::now(), catalog.clone()));
    Ok(catalog)
}
