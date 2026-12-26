//! Start profiles: a name for the values a start is made with. No task refers to one; a task
//! keeps the values it was started with itself.
use crate::{AgentMode, AgentsError, AgentsService, chat::settings::plain, service::Result};
use devbox_harness::model::ChosenSettings;
use devbox_protocol::{Done, Fail, Internal};
use rusqlite::{Row, Transaction, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NoParams {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentPreset {
    pub id: String,
    pub version: u32,
    pub name: String,
    pub profile: String,
    pub mode: AgentMode,
    pub settings: ChosenSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentPresets {
    /// By name, without regard to case.
    pub items: Vec<AgentPreset>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavePreset {
    /// With `version`, only to change a stored one.
    #[ts(optional)]
    pub id: Option<String>,
    #[ts(optional)]
    pub version: Option<u32>,
    pub name: String,
    pub profile: String,
    pub mode: AgentMode,
    pub settings: ChosenSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DeletePreset {
    pub id: String,
    pub version: u32,
}

const MAX_PRESETS: u32 = 50;
const NAME_CHARS: usize = 60;

/// What the `body` column holds.
#[derive(Serialize, Deserialize)]
struct Values {
    profile: String,
    mode: AgentMode,
    settings: ChosenSettings,
}

/// `None` for a body this version cannot read. The row still counts and holds its name.
fn read(row: &Row<'_>) -> rusqlite::Result<Option<AgentPreset>> {
    let id: String = row.get(0)?;
    let body = row.get::<_, String>(2).ok();
    let Some(values) = body.and_then(|body| serde_json::from_str::<Values>(&body).ok()) else {
        tracing::warn!(%id, "a start profile cannot be read and is not listed");
        return Ok(None);
    };
    Ok(Some(AgentPreset {
        id,
        name: row.get(1)?,
        version: row.get(3)?,
        profile: values.profile,
        mode: values.mode,
        settings: values.settings,
    }))
}

/// The preset to store. `new` is told apart from the version, which a request may give as 0.
struct Checked {
    preset: AgentPreset,
    new: bool,
}

fn checked(p: SavePreset) -> Result<Checked> {
    let name = p.name.trim();
    let shaped = !name.is_empty()
        && name.chars().count() <= NAME_CHARS
        && !name.chars().any(char::is_control);
    // A tool profile's ID in `config.toml` has no rule of its own, so `identity` would refuse some.
    let profile = !p.profile.is_empty() && plain(Some(&p.profile));
    let chosen = &p.settings;
    let settings = [&chosen.model, &chosen.effort, &chosen.permission]
        .iter()
        .all(|value| plain(value.as_deref()));
    let terminal = p.mode == AgentMode::Cli && p.settings != ChosenSettings::default();
    if !shaped || !profile || !settings || terminal {
        return Err(AgentsError::InvalidInput.into());
    }
    // An ID that no row has, of whatever shape, is a removed preset.
    let (id, version, new) = match (p.id, p.version) {
        (Some(id), Some(version)) => (id, version, false),
        (None, None) => (format!("s{}", uuid::Uuid::new_v4().simple()), 0, true),
        _ => return Err(AgentsError::InvalidInput.into()),
    };
    let preset = AgentPreset {
        id,
        version,
        name: name.into(),
        profile: p.profile,
        mode: p.mode,
        settings: p.settings,
    };
    Ok(Checked { preset, new })
}

/// Whether the stored row of `id` still has `version`. A removed one does not.
fn unchanged(tx: &Transaction<'_>, id: &str, version: u32) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents_presets WHERE id=?1 AND version=?2)",
        params![id, version],
        |row| row.get(0),
    )
}

fn store(
    tx: &Transaction<'_>,
    Checked { mut preset, new }: Checked,
) -> rusqlite::Result<std::result::Result<AgentPreset, AgentsError>> {
    if !new && !unchanged(tx, &preset.id, preset.version)? {
        return Ok(Err(AgentsError::PresetChanged {}));
    }
    // The column's `NOCASE` applies to the comparison.
    let taken: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents_presets WHERE name=?1 AND id!=?2)",
        [&preset.name, &preset.id],
        |row| row.get(0),
    )?;
    if taken {
        return Ok(Err(AgentsError::PresetNameTaken {}));
    }
    let count: u32 = tx.query_row("SELECT count(*) FROM agents_presets", [], |row| row.get(0))?;
    if new && count >= MAX_PRESETS {
        return Ok(Err(AgentsError::PresetLimit { limit: MAX_PRESETS }));
    }
    preset.version += 1;
    let body = serde_json::to_string(&Values {
        profile: preset.profile.clone(),
        mode: preset.mode,
        settings: preset.settings.clone(),
    })
    .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    let sql = if new {
        "INSERT INTO agents_presets(id,name,version,body) VALUES(?1,?2,?3,?4)"
    } else {
        "UPDATE agents_presets SET name=?2,version=?3,body=?4 WHERE id=?1"
    };
    tx.execute(sql, params![preset.id, preset.name, preset.version, body])?;
    Ok(Ok(preset))
}

impl AgentsService {
    pub async fn presets(&self, _: NoParams) -> Result<AgentPresets> {
        let items = self
            .db
            .read(|c| {
                c.prepare("SELECT id,name,body,version FROM agents_presets ORDER BY name")?
                    .query_map([], read)?
                    .filter_map(rusqlite::Result::transpose)
                    .collect()
            })
            .await
            .internal("list start profiles")?;
        Ok(AgentPresets { items })
    }

    pub async fn preset_save(&self, p: SavePreset) -> Result<AgentPreset> {
        let checked = checked(p)?;
        let (preset, _) = self
            .db
            .write_checked(move |tx| store(tx, checked))
            .await
            .internal("save start profile")?
            .map_err(Fail::Domain)?;
        Ok(preset)
    }

    pub async fn preset_delete(&self, p: DeletePreset) -> Result<Done> {
        let (_, rev) = self
            .db
            .write_checked(move |tx| {
                if !unchanged(tx, &p.id, p.version)? {
                    return Ok(Err(AgentsError::PresetChanged {}));
                }
                tx.execute("DELETE FROM agents_presets WHERE id=?1", [&p.id])?;
                Ok(Ok(()))
            })
            .await
            .internal("delete start profile")?
            .map_err(Fail::Domain)?;
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}

#[cfg(test)]
#[path = "presets_tests.rs"]
mod tests;
