use crate::rivens::{AttributeGrade, Grader};
use crate::view::View;
use serde::Serialize;
use std::collections::HashMap;
use wf_inventory::ArchonCrystalSlot;

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
pub struct BuildSlot {
    pub reference: String,
    pub unique_name: Option<String>,
    pub name: String,
    pub rank: Option<u32>,
    pub polarity: Option<String>,
    pub riven_attributes: Vec<AttributeGrade>,
    pub riven_polarity: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
pub struct BuildAbility {
    pub index: usize,
    pub unique_name: String,
    pub name: Option<String>,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
pub struct BuildConfig {
    pub name: Option<String>,
    pub slots: Vec<BuildSlot>,
    pub ability: Option<BuildAbility>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
pub struct BuildShard {
    pub color: String,
    pub upgrade_type: String,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
pub struct BuildEquipment {
    pub item_id: String,
    pub unique_name: String,
    pub name: String,
    pub custom_name: Option<String>,
    pub category: String,
    pub image_name: Option<String>,
    pub configs: Vec<BuildConfig>,
    pub active_config: Option<usize>,
    pub forma: u32,
    pub orokin_upgrade: bool,
    pub modular_parts: Vec<String>,
    pub shards: Vec<Option<BuildShard>>,
    pub has_incarnon: bool,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
pub struct BuildCalculator {
    pub equipment: Vec<BuildEquipment>,
}

pub(crate) fn tab(view: &View<'_>) -> BuildCalculator {
    let inventory = &view.account.inventory;
    let upgrades: HashMap<_, _> = inventory
        .upgrades
        .iter()
        .map(|upgrade| (upgrade.item_id.as_str(), upgrade))
        .collect();
    let grader = Grader::new(view.catalog, view.items, None);
    let active = inventory.equipped_suit();
    let mut equipment: Vec<_> = inventory
        .equipment()
        .chain(&inventory.crew_ship_harnesses)
        .map(|item| {
            let known = view.catalog.item(item.identity_type());
            let configs = item
                .configs
                .iter()
                .map(|config| {
                    let slots = config
                        .upgrades
                        .iter()
                        .enumerate()
                        .map(|(index, reference)| {
                            let upgrade = upgrades.get(reference.as_str());
                            let unique_name = upgrade
                                .map(|upgrade| upgrade.item_type.clone())
                                .or_else(|| {
                                    reference.starts_with("/Lotus/").then(|| reference.clone())
                                });
                            let rank = match upgrade {
                                Some(upgrade) => {
                                    upgrade.fingerprint().map(|fingerprint| fingerprint.lvl)
                                }
                                None => unique_name.as_ref().map(|_| 0),
                            };
                            let riven_attributes = upgrade
                                .filter(|upgrade| {
                                    upgrade.item_type.contains(wf_inventory::RIVEN_MARKER)
                                })
                                .map_or_else(Vec::new, |upgrade| {
                                    grader.calculator_attributes(upgrade, known)
                                });
                            BuildSlot {
                                reference: reference.clone(),
                                name: unique_name.as_deref().map_or_else(
                                    || {
                                        if reference.is_empty() {
                                            "Empty".to_owned()
                                        } else {
                                            "Unresolved upgrade".to_owned()
                                        }
                                    },
                                    |path| view.items.name(path),
                                ),
                                unique_name,
                                rank,
                                polarity: item
                                    .polarity
                                    .iter()
                                    .find(|polarity| polarity.slot == index)
                                    .map(|polarity| polarity.value.clone()),
                                riven_attributes,
                                riven_polarity: upgrade
                                    .and_then(|upgrade| upgrade.fingerprint())
                                    .and_then(|fingerprint| fingerprint.pol),
                            }
                        })
                        .collect();
                    let ability = config.ability_override.as_ref().map(|ability| {
                        let found = view.catalog.items().find_map(|frame| {
                            frame
                                .abilities
                                .iter()
                                .flatten()
                                .find(|entry| entry.unique_name == ability.ability)
                                .map(|entry| {
                                    (
                                        entry.name.clone(),
                                        wf_data::base_warframe_name(&frame.name).to_owned(),
                                    )
                                })
                        });
                        BuildAbility {
                            index: ability.index,
                            unique_name: ability.ability.clone(),
                            name: found.as_ref().map(|(name, _)| name.clone()),
                            source: found.map(|(_, source)| source),
                        }
                    });
                    BuildConfig {
                        name: config.name.clone(),
                        slots,
                        ability,
                    }
                })
                .collect();
            BuildEquipment {
                item_id: item.item_id.as_str().to_owned(),
                unique_name: item.identity_type().to_owned(),
                name: view.items.name(item.identity_type()),
                custom_name: item.custom_name().map(str::to_owned),
                category: known.map_or_else(|| "Other".to_owned(), |known| known.category.clone()),
                image_name: known.and_then(|known| known.image_name.clone()),
                configs,
                active_config: active
                    .filter(|(equipped, _)| equipped.item_id == item.item_id)
                    .map(|(_, index)| index),
                forma: item.polarized.unwrap_or_default(),
                orokin_upgrade: item.has_orokin_upgrade(),
                modular_parts: item.modular_parts.clone(),
                shards: item
                    .archon_crystal_upgrades
                    .iter()
                    .map(|shard| match shard {
                        ArchonCrystalSlot::Installed {
                            color,
                            upgrade_type,
                        } => Some(BuildShard {
                            color: color.clone(),
                            upgrade_type: upgrade_type.clone(),
                        }),
                        ArchonCrystalSlot::Empty(_) => None,
                    })
                    .collect(),
                has_incarnon: item
                    .skill_tree
                    .as_ref()
                    .is_some_and(|tree| !tree.is_empty()),
            }
        })
        .collect();
    equipment.sort_by(|a, b| a.name.cmp(&b.name).then(a.item_id.cmp(&b.item_id)));
    BuildCalculator { equipment }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::fixtures, view::Fixture};

    #[test]
    fn imports_slots_and_instance_ranks_without_losing_unknown_references() {
        let inventory = fixtures::inventory_with(|value| {
            value["LongGuns"] = serde_json::json!([
                {"ItemType":"/Lotus/Weapons/Tenno/Rifle/BratonPrime", "ItemId":{"$oid":"aaaaaaaaaaaaaaaaaaaaaaaa"},
                 "Polarity":[{"Slot":1,"Value":"AP_ATTACK"}],
                 "Configs":[{"Name":"Test","Upgrades":["", "bbbbbbbbbbbbbbbbbbbbbbbb", "/Lotus/TestMod", "missing-id"]},
                            {"Upgrades":["/Lotus/TestMod"]}]}]);
            value["Upgrades"] = serde_json::json!([
                {"ItemType":"/Lotus/TestMod", "ItemId":{"$oid":"bbbbbbbbbbbbbbbbbbbbbbbb"},
                 "UpgradeFingerprint":"{\"lvl\":4}"}]);
        });
        let fixture = Fixture::new(fixtures::mastery_catalog(), inventory);
        let result = tab(&fixture.view());
        let rifle = result
            .equipment
            .iter()
            .find(|item| item.item_id == "aaaaaaaaaaaaaaaaaaaaaaaa")
            .unwrap();
        assert_eq!(rifle.configs.len(), 2);
        assert_eq!(rifle.configs[0].name.as_deref(), Some("Test"));
        let slots = &rifle.configs[0].slots;
        assert_eq!(slots.len(), 4);
        assert!(slots[0].reference.is_empty());
        assert_eq!(slots[1].unique_name.as_deref(), Some("/Lotus/TestMod"));
        assert_eq!(slots[1].rank, Some(4));
        assert_eq!(slots[1].polarity.as_deref(), Some("AP_ATTACK"));
        assert_eq!(slots[2].rank, Some(0));
        assert_eq!(slots[3].reference, "missing-id");
        assert_eq!(slots[3].unique_name, None);
        assert!(
            result
                .equipment
                .iter()
                .any(|item| item.name == "Equinox Prime" && item.shards.len() == 5)
        );
        assert!(
            result
                .equipment
                .iter()
                .any(|item| item.unique_name.contains("DefaultHarness"))
        );
    }
}
