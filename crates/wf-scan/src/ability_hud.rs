//! Custom ability HUDs: widgets an ability's Lua script draws for buffs it keeps up, like
//! Tribute's quiver of buffs above the weapon. Such a script names the suit ability it
//! belongs to and keeps a list of entries, each with the seconds it has left; that shape is
//! all this looks for, not any one ability.

use wf_mem::MemoryReader;

use crate::lua::{LuaState, LuaTable, LuaValue};

const ABILITY_INDEX: &str = "mPowerSuitAbilityIndex";
const TIMER: &str = "Timer";

/// The scripts drawing ability HUDs, as their tables.
pub fn ability_huds<R: MemoryReader + ?Sized>(reader: &R, lua: &LuaState) -> Vec<LuaTable> {
    lua.scripts(reader)
        .into_iter()
        .flat_map(|script| script.locals(reader))
        .filter(|table| ability_hud(reader, *table).is_some())
        .collect()
}

/// The suit ability, from 0, that the HUD `table` belongs to, and each of its entries' seconds
/// left. `None` once the table no longer looks like an ability HUD.
pub fn ability_hud<R: MemoryReader + ?Sized>(
    reader: &R,
    table: LuaTable,
) -> Option<(usize, Vec<f32>)> {
    let index = table.field(reader, ABILITY_INDEX)?.whole()?;
    let timers: Vec<f32> = table
        .entries(reader)
        .into_iter()
        .filter_map(|(_, value)| value.table())
        .map(|list| timers(reader, list))
        .find(|found| !found.is_empty())?;
    Some((usize::try_from(index).ok()?, timers))
}

/// The `Timer` of each entry of `list`, if every entry has one.
fn timers<R: MemoryReader + ?Sized>(reader: &R, list: LuaTable) -> Vec<f32> {
    let entries: Vec<LuaValue> = list.items(reader);
    let count = entries.len();
    let found: Vec<f32> = entries
        .into_iter()
        .filter_map(|entry| entry.table()?.field(reader, TIMER)?.number())
        .filter(|seconds| seconds.is_finite())
        .collect();
    if found.len() == count {
        found
    } else {
        Vec::new()
    }
}
