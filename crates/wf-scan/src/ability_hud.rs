//! Custom ability HUDs: widgets an ability's Lua script draws for buffs it keeps up, like
//! Tribute's quiver of buffs above the weapon. Such a script names the suit ability it
//! belongs to and keeps a list of entries, each with the seconds it has left and where the
//! widget draws it; that shape is all this looks for, not any one ability.

use wf_mem::MemoryReader;

use crate::lua::{LuaState, LuaTable, LuaValue};

const ABILITY_INDEX: &str = "mPowerSuitAbilityIndex";
const TIMER: &str = "Timer";
const SCALE: &str = "xScale";
const TOP: &str = "Y";

/// One buff an ability HUD shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudEntry {
    /// Seconds left.
    pub seconds: f32,
    /// Its place in the widget as the game draws it now: 0 for the one it shows largest,
    /// then the rest from the top. Cycling between buffs in game moves these.
    pub rank: usize,
}

/// The scripts drawing ability HUDs, as their tables.
pub fn ability_huds<R: MemoryReader + ?Sized>(reader: &R, lua: &LuaState) -> Vec<LuaTable> {
    lua.scripts(reader)
        .into_iter()
        .flat_map(|script| script.locals(reader))
        .filter(|table| ability_hud(reader, *table).is_some())
        .collect()
}

/// The suit ability, from 0, that the HUD `table` belongs to, and its entries. `None` once the
/// table no longer looks like an ability HUD.
pub fn ability_hud<R: MemoryReader + ?Sized>(
    reader: &R,
    table: LuaTable,
) -> Option<(usize, Vec<HudEntry>)> {
    let index = table.field(reader, ABILITY_INDEX)?.whole()?;
    let timers: Vec<HudEntry> = table
        .entries(reader)
        .into_iter()
        .filter_map(|(_, value)| value.table())
        .map(|list| timers(reader, list))
        .find(|found| !found.is_empty())?;
    Some((usize::try_from(index).ok()?, timers))
}

/// Each entry of `list`, if every entry has a `Timer`.
fn timers<R: MemoryReader + ?Sized>(reader: &R, list: LuaTable) -> Vec<HudEntry> {
    let entries: Vec<LuaValue> = list.items(reader);
    let count = entries.len();
    let found: Vec<(f32, f32, f32)> = entries
        .into_iter()
        .filter_map(|entry| {
            let entry = entry.table()?;
            let number = |name| entry.field(reader, name).and_then(LuaValue::number);
            let seconds = number(TIMER).filter(|seconds| seconds.is_finite())?;
            Some((
                seconds,
                number(SCALE).unwrap_or(0.0),
                number(TOP).unwrap_or(0.0),
            ))
        })
        .collect();
    if found.len() != count {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|&a, &b| {
        let (_, scale_a, top_a) = found[a];
        let (_, scale_b, top_b) = found[b];
        scale_b.total_cmp(&scale_a).then(top_a.total_cmp(&top_b))
    });
    found
        .iter()
        .enumerate()
        .map(|(index, &(seconds, _, _))| HudEntry {
            seconds,
            rank: order.iter().position(|&at| at == index).unwrap_or(index),
        })
        .collect()
}
