import type {
  ArsenyxCatalog,
  ArsenyxItem,
  BuildConfig,
  BuildEquipment,
  BuildShard,
  BuildSlot,
} from "@/types";

// Wire contract: Reuzehagel/arsenyx, build-codec.ts and routes/create.tsx,
// verified at c5766d5af9b453cb669fdcd5cb95eaa535db31e8 (2026-11-01).
// This encodes an unsaved editor URL; it never creates a published build.
type EncodedMod = {
  u: string;
  r: number;
  rv?: {
    p: { s: string; v: number }[];
    n: { s: string; v: number }[];
    d: number;
    pol: string;
  };
};
type EncodedSlot = { p?: string; m?: EncodedMod };
type EncodedVariant = {
  l: string;
  s: EncodedSlot[];
  A?: EncodedSlot[];
  e?: EncodedSlot;
  st?: EncodedSlot;
  ar?: { u: string; r: number }[];
  sh?: number[];
};

export function configName(config: BuildConfig, index: number): string {
  return config.name || `Config ${String.fromCharCode(65 + index)}`;
}

export function matchArsenyxItem(
  equipment: BuildEquipment,
  catalog: ArsenyxCatalog,
): ArsenyxItem | null {
  const path = equipment.unique_name.includes("/RailJack/DefaultHarness")
    ? "/Lotus/Railjacks/Plexus"
    : equipment.unique_name;
  return catalog.items.find((item) => item.uniqueName === path) ?? null;
}

const POLARITIES: Record<string, string> = {
  AP_ATTACK: "madurai",
  AP_DEFENSE: "vazarin",
  AP_TACTIC: "naramon",
  AP_POWER: "zenurik",
  AP_WARD: "unairu",
  AP_PRECEPT: "penjaga",
  AP_UMBRA: "umbra",
  AP_ANY: "any",
  AP_UNIVERSAL: "universal",
};

function polarity(value: string | null): string | undefined {
  return value ? POLARITIES[value] : undefined;
}

function encodeMod(
  slot: BuildSlot,
  mods: Set<string>,
  warnings: string[],
): EncodedSlot {
  const result: EncodedSlot = {};
  const p = polarity(slot.polarity);
  if (p) {
    result.p = p;
  }
  if (!slot.reference) {
    return result;
  }
  if (!slot.unique_name || slot.rank === null) {
    warnings.push(`${slot.name}: identity or rank could not be read; omitted.`);
    return result;
  }
  const isRiven = slot.unique_name.includes("/Randomized/");
  if (!isRiven && !mods.has(slot.unique_name)) {
    warnings.push(`${slot.name}: absent from Arsenyx's catalog; omitted.`);
    return result;
  }
  const m: EncodedMod = { u: slot.unique_name, r: slot.rank };
  if (isRiven) {
    if (
      !slot.riven_attributes.length ||
      slot.riven_attributes.some((stat) => stat.rolled === null || !stat.name)
    ) {
      warnings.push(
        `${slot.name}: Riven stats could not be resolved; omitted.`,
      );
      return result;
    }
    const rp = polarity(slot.riven_polarity);
    if (!rp) {
      warnings.push(
        `${slot.name}: Riven polarity could not be resolved; omitted.`,
      );
      return result;
    }
    const rank = slot.rank;
    const stats = slot.riven_attributes.map((stat) => ({
      s: stat.name ?? stat.tag,
      // Merframe grades at max rank. Arsenyx expects the current card's values,
      // in percentage points (including faction bonuses), or flat units.
      v:
        ((stat.rolled ?? 0) *
          (stat.unit === "multiply" ? 100 : 1) *
          (rank + 1)) /
        9,
      curse: stat.curse,
    }));
    m.u = "/riven";
    m.rv = {
      p: stats.filter((stat) => !stat.curse).map(({ s, v }) => ({ s, v })),
      n: stats.filter((stat) => stat.curse).map(({ s, v }) => ({ s, v })),
      d: 10 + slot.rank,
      pol: rp,
    };
  }
  result.m = m;
  return result;
}

// Arsenyx shard bytes: color in the high nibble, stat index << 1, tau bit.
// Unknown game effects are reported, never substituted with a different stat.
const SHARD_COLORS = ["RED", "YELLOW", "BLUE", "ORANGE", "PURPLE", "GREEN"];
const SHARD_EFFECTS: Record<string, readonly string[]> = {
  RED: [
    "MeleeCritDamage",
    "PrimaryStatusChance",
    "SecondaryCritChance",
    "AbilityStrength",
    "AbilityDuration",
  ],
  YELLOW: [
    "StartingEnergy",
    "HealthPickup",
    "EnergyPickup",
    "CastingSpeed",
    "ParkourVelocity",
  ],
  BLUE: ["HealthMax", "ShieldMax", "EnergyMax", "Armour", "HealthRegen"],
};

export function encodeShard(shard: BuildShard | null): number | null {
  if (!shard) {
    return 0;
  }
  const color = shard.color.replace(/^ACC_/, "").replace(/_MYTHIC$/, "");
  const effect = shard.upgrade_type.match(
    /ArchonCrystalUpgradeWarframe(.+?)(?:Mythic)?$/,
  )?.[1];
  const stat = SHARD_EFFECTS[color]?.indexOf(effect ?? "") ?? -1;
  const ci = SHARD_COLORS.indexOf(color);
  if (stat < 0 || ci < 0) {
    return null;
  }
  return (
    ((ci + 1) << 4) | (stat << 1) | (shard.color.endsWith("_MYTHIC") ? 1 : 0)
  );
}

function encodeConfig(
  config: BuildConfig,
  index: number,
  item: ArsenyxItem,
  equipment: BuildEquipment,
  catalog: ArsenyxCatalog,
  warnings: string[],
): EncodedVariant {
  const mods = new Set(catalog.mods);
  const arcanes = new Set(catalog.arcanes);
  const count =
    item.category === "companions"
      ? 10
      : item.category === "necramechs"
        ? 12
        : item.category === "railjack"
          ? 14
          : 8;
  const variant: EncodedVariant = {
    l: configName(config, index),
    s: Array.from({ length: count }, () => ({})),
  };
  const auras: EncodedSlot[] = [];
  config.slots.forEach((slot, si) => {
    // Game Plexus: integrated 0..7, aura 8, battle 9..11, tactical 12..14.
    const normal =
      item.category === "railjack"
        ? si < 8
          ? si
          : si > 8 && si < 15
            ? si - 1
            : -1
        : si < count
          ? si
          : -1;
    if (normal >= 0) {
      variant.s[normal] = encodeMod(slot, mods, warnings);
      return;
    }
    if (!slot.reference && !slot.polarity) {
      return;
    }
    if (slot.unique_name && arcanes.has(slot.unique_name)) {
      if (slot.rank === null) {
        warnings.push(`${slot.name}: unknown arcane rank; omitted.`);
      } else {
        variant.ar ??= [];
        variant.ar.push({ u: slot.unique_name, r: slot.rank });
      }
      return;
    }
    const encoded = encodeMod(slot, mods, warnings);
    if (item.category === "warframes") {
      if (si === 8 || slot.unique_name?.includes("/Aura/")) {
        auras.push(encoded);
      } else if (si === 9 || (si === 10 && auras.length === 2)) {
        variant.e = encoded;
      } else if (slot.reference) {
        warnings.push(`Slot ${si + 1}: unsupported extra slot; omitted.`);
      }
    } else if (item.category === "railjack" && si === 8) {
      auras.push(encoded);
    } else if (
      (item.category === "melee" || item.displayClass === "Claws (Beast)") &&
      si === 8
    ) {
      variant.st = encoded;
    } else if (
      ["primary", "secondary", "melee", "exalted-weapons"].includes(
        item.category,
      ) &&
      si === (item.category === "melee" ? 9 : 8)
    ) {
      variant.e = encoded;
    } else if (slot.reference) {
      warnings.push(`Slot ${si + 1}: unsupported extra slot; omitted.`);
    }
  });
  if (auras.length) {
    variant.A = auras;
  }
  if (equipment.shards.length) {
    variant.sh = equipment.shards.map((shard) => {
      const value = encodeShard(shard);
      if (value === null) {
        warnings.push(
          `Shard ${shard?.color}: effect could not be mapped; omitted.`,
        );
      }
      return value ?? 0;
    });
  }
  return variant;
}

export function arsenyxExport(
  equipment: BuildEquipment,
  catalog: ArsenyxCatalog,
  configIndex: number,
  allConfigs = false,
): { url: string | null; warnings: string[] } {
  const item = matchArsenyxItem(equipment, catalog);
  if (!item) {
    return {
      url: null,
      warnings: ["This equipment is not in Arsenyx's current catalog."],
    };
  }
  if (!equipment.configs[configIndex]) {
    return {
      url: null,
      warnings: ["No saved configuration was read for this equipment."],
    };
  }
  const warnings: string[] = [];
  const configs = allConfigs
    ? equipment.configs
    : [equipment.configs[configIndex]];
  const payload: Record<string, unknown> = {
    v: 2,
    i: item.uniqueName,
    c: item.category,
    r: equipment.orokin_upgrade,
    vs: configs.map((config, i) =>
      encodeConfig(
        config,
        allConfigs ? i : configIndex,
        item,
        equipment,
        catalog,
        warnings,
      ),
    ),
    ai: allConfigs ? configIndex : 0,
  };
  // Helminth is shared by variants in Arsenyx's wire format. Never apply one
  // config's replacement to a different config with another ability.
  const abilities = configs.map((config) => JSON.stringify(config.ability));
  const ability = configs[0]?.ability;
  if (
    ability &&
    abilities.every((entry) => entry === abilities[0]) &&
    ability.name &&
    ability.source
  ) {
    payload.h = {
      si: ability.index,
      u: ability.unique_name,
      n: ability.name,
      s: ability.source,
    };
  } else if (configs.some((config) => config.ability)) {
    warnings.push(
      "Helminth replacement could not be shared across these configs; set it in Arsenyx, or open one config.",
    );
  }
  if (equipment.modular_parts.length) {
    warnings.push(
      "Check modular components in Arsenyx; only the base equipment is transferred.",
    );
  }
  if (equipment.has_incarnon) {
    warnings.push("Select your Incarnon evolution choices in Arsenyx.");
  }
  const url = new URL("https://www.arsenyx.com/create");
  url.searchParams.set("item", item.slug);
  url.searchParams.set("category", item.category);
  url.searchParams.set(
    "share",
    btoa(encodeURIComponent(JSON.stringify(payload))),
  );
  if (url.href.length > 24000) {
    return {
      url: null,
      warnings: [
        ...new Set(warnings),
        "This link is too long. Open a single config instead.",
      ],
    };
  }
  return { url: url.href, warnings: [...new Set(warnings)] };
}
