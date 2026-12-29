import { describe, expect, it } from "vitest";
import type {
  ArsenyxCatalog,
  AttributeGrade,
  BuildConfig,
  BuildEquipment,
  BuildSlot,
} from "@/types";
import { arsenyxExport, encodeShard } from "./build-calculator";

const MOD = "/Lotus/Upgrades/Mods/Rifle/WeaponDamageAmountMod";
const AURA = "/Lotus/Upgrades/Mods/Aura/Test";
const ARCANE = "/Lotus/Upgrades/CosmeticEnhancers/Test";
const ITEM = "/Lotus/Powersuits/Excalibur/Excalibur";

function slot(
  unique_name: string | null = null,
  rank: number | null = 0,
): BuildSlot {
  return {
    reference: unique_name ?? "",
    unique_name,
    name: unique_name ?? "Empty",
    rank,
    polarity: null,
    riven_attributes: [],
    riven_polarity: null,
  };
}
function config(slots: BuildSlot[]): BuildConfig {
  return { name: null, slots, ability: null };
}
function equipment(overrides: Partial<BuildEquipment> = {}): BuildEquipment {
  return {
    item_id: "private-instance-id",
    unique_name: ITEM,
    name: "Excalibur",
    custom_name: "Private custom name",
    category: "Warframes",
    image_name: null,
    configs: [config([slot(MOD, 5)])],
    active_config: null,
    forma: 3,
    orokin_upgrade: true,
    modular_parts: [],
    shards: [],
    has_incarnon: false,
    ...overrides,
  };
}
function catalog(category = "warframes"): ArsenyxCatalog {
  return {
    items: [
      {
        uniqueName: ITEM,
        name: "Excalibur",
        slug: "excalibur",
        category,
        displayClass: null,
      },
    ],
    mods: [MOD, AURA],
    arcanes: [ARCANE],
  };
}
function decoded(
  item: BuildEquipment,
  cat = catalog(),
  index = 0,
  all = false,
) {
  const result = arsenyxExport(item, cat, index, all);
  expect(result.url).not.toBeNull();
  const url = new URL(result.url ?? "");
  return {
    ...result,
    payload: JSON.parse(
      decodeURIComponent(atob(url.searchParams.get("share") ?? "")),
    ),
  };
}
function attribute(overrides: Partial<AttributeGrade>): AttributeGrade {
  return {
    tag: "WeaponDamageAmountMod",
    name: "Damage",
    slug: null,
    unit: "percent",
    prefix: null,
    suffix: null,
    localization: null,
    value: 0,
    percentile: 0.5,
    grade: "B",
    multiplier: 1,
    rolled: 180,
    display: 180,
    min: null,
    max: null,
    curse: false,
    spliced: false,
    desired: false,
    ...overrides,
  };
}

describe("Arsenyx editor handoff", () => {
  it("preserves mod order, empty slots, aura, exilus, ranks and arcanes", () => {
    const slots = Array.from({ length: 12 }, () => slot());
    slots[2] = { ...slot(MOD, 5), polarity: "AP_TACTIC" };
    slots[8] = slot(AURA, 5);
    slots[9] = slot(MOD, 3);
    slots[10] = slot(ARCANE, 4);
    const { payload, warnings, url } = decoded(
      equipment({ configs: [config(slots)] }),
    );
    expect(warnings).toEqual([]);
    expect(payload.v).toBe(2);
    expect(payload.vs[0].s).toHaveLength(8);
    expect(payload.vs[0].s[0]).toEqual({});
    expect(payload.vs[0].s[2]).toEqual({ p: "naramon", m: { u: MOD, r: 5 } });
    expect(payload.vs[0].A).toEqual([{ m: { u: AURA, r: 5 } }]);
    expect(payload.vs[0].e.m.r).toBe(3);
    expect(payload.vs[0].ar).toEqual([{ u: ARCANE, r: 4 }]);
    expect(url).not.toContain("private-instance-id");
    expect(JSON.stringify(payload)).not.toContain("Private custom name");
    expect(new URL(url ?? "").pathname).toBe("/create");
  });

  it("reports unresolved IDs, missing ranks and absent catalog entries without moving slots", () => {
    const slots = [
      { ...slot(), reference: "unresolved-id" },
      slot(MOD, null),
      slot("/Lotus/NewMod"),
      slot(MOD, 1),
    ];
    const { payload, warnings } = decoded(
      equipment({ configs: [config(slots)] }),
    );
    expect(warnings).toHaveLength(3);
    expect(payload.vs[0].s.slice(0, 3)).toEqual([{}, {}, {}]);
    expect(payload.vs[0].s[3].m.r).toBe(1);
  });

  it("opens selected or all configs and preserves Unicode labels and active index", () => {
    const item = equipment({
      configs: [
        { ...config([slot(MOD)]), name: "A · 火" },
        config([slot(MOD, 5)]),
      ],
    });
    expect(decoded(item, catalog(), 1).payload.vs).toHaveLength(1);
    const payload = decoded(item, catalog(), 1, true).payload;
    expect(payload.vs).toHaveLength(2);
    expect(payload.ai).toBe(1);
    expect(payload.vs[0].l).toBe("A · 火");
  });

  it("keeps per-config Helminth differences from becoming a shared replacement", () => {
    const a = {
      ...config([]),
      ability: {
        index: 2,
        unique_name: "/Lotus/Ability",
        name: "Roar",
        source: "Rhino",
      },
    };
    const item = equipment({ configs: [a, config([])] });
    expect(decoded(item).payload.h).toEqual({
      si: 2,
      u: "/Lotus/Ability",
      n: "Roar",
      s: "Rhino",
    });
    const all = decoded(item, catalog(), 0, true);
    expect(all.payload.h).toBeUndefined();
    expect(all.warnings[0]).toContain("Helminth");
  });

  it("encodes Riven current-rank stats, faction percentages, polarity and current drain", () => {
    const riven = {
      ...slot("/Lotus/Upgrades/Mods/Randomized/Rifle", 4),
      riven_polarity: "AP_ATTACK",
      riven_attributes: [
        attribute({}),
        attribute({ name: "Damage to Corpus", unit: "multiply", rolled: 0.45 }),
        attribute({ name: "Magazine Capacity", rolled: -45, curse: true }),
      ],
    };
    const { payload } = decoded(equipment({ configs: [config([riven])] }));
    expect(payload.vs[0].s[0].m).toEqual({
      u: "/riven",
      r: 4,
      rv: {
        p: [
          { s: "Damage", v: 100 },
          { s: "Damage to Corpus", v: 25 },
        ],
        n: [{ s: "Magazine Capacity", v: -25 }],
        d: 14,
        pol: "madurai",
      },
    });
  });

  it.each([
    ["companions", 10],
    ["necramechs", 12],
    ["archwing", 8],
  ])("uses the %s normal slot layout", (category, count) => {
    const slots = Array.from({ length: Number(count) }, () => slot(MOD, 2));
    const { payload, warnings } = decoded(
      equipment({ configs: [config(slots)] }),
      catalog(String(category)),
    );
    expect(payload.vs[0].s).toHaveLength(Number(count));
    expect(warnings).toEqual([]);
  });

  it("separates melee stance, exilus and arcane", () => {
    const slots = Array.from({ length: 11 }, () => slot());
    slots[8] = slot(MOD, 3);
    slots[9] = slot(MOD, 2);
    slots[10] = slot(ARCANE, 5);
    const { payload } = decoded(
      equipment({ configs: [config(slots)] }),
      catalog("melee"),
    );
    expect(payload.vs[0].st.m.r).toBe(3);
    expect(payload.vs[0].e.m.r).toBe(2);
    expect(payload.vs[0].ar[0].r).toBe(5);
  });

  it("maps the game Plexus identity and shifts battle/tactical past the aura", () => {
    const item = equipment({
      unique_name: "/Lotus/Types/Game/CrewShip/RailJack/DefaultHarness",
      configs: [
        config(
          Array.from({ length: 15 }, (_, i) =>
            slot(i === 8 ? AURA : MOD, i % 5),
          ),
        ),
      ],
    });
    const cat = catalog("railjack");
    for (const item of cat.items) {
      item.uniqueName = "/Lotus/Railjacks/Plexus";
    }
    const { payload, warnings } = decoded(item, cat);
    expect(warnings).toEqual([]);
    expect(payload.vs[0].s).toHaveLength(14);
    expect(payload.vs[0].s[8].m.r).toBe(4);
    expect(payload.vs[0].A[0].m.u).toBe(AURA);
  });

  it("maps known shard effects and leaves unknown effects explicit", () => {
    const shard = {
      color: "ACC_RED_MYTHIC",
      upgrade_type:
        "/Lotus/Upgrades/Invigorations/ArchonCrystalUpgrades/ArchonCrystalUpgradeWarframeAbilityStrengthMythic",
    };
    expect(encodeShard(shard)).toBe(23);
    expect(
      encodeShard({ ...shard, upgrade_type: "/Lotus/Unknown" }),
    ).toBeNull();
    const result = decoded(
      equipment({
        shards: [shard, { ...shard, upgrade_type: "/Lotus/Unknown" }],
      }),
    );
    expect(result.payload.vs[0].sh).toEqual([23, 0]);
    expect(result.warnings[0]).toContain("Shard");
  });

  it("refuses unmapped equipment and missing configs", () => {
    expect(
      arsenyxExport(equipment({ unique_name: "/Lotus/Unknown" }), catalog(), 0)
        .url,
    ).toBeNull();
    expect(
      arsenyxExport(equipment({ configs: [] }), catalog(), 0).url,
    ).toBeNull();
  });
});
