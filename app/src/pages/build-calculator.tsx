import { Copy, ExternalLink, RefreshCw } from "lucide-react";
import { useMemo, useState } from "react";
import { ItemImage } from "@/components/item-image";
import { OptionSelect } from "@/components/option-select";
import { EmptyPanel, ErrorNote, Page, Section } from "@/components/page";
import { SearchInput } from "@/components/search-input";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CheckboxField } from "@/components/ui/checkbox";
import { useAsyncData } from "@/hooks/use-async-data";
import { api, openExternal, reportError } from "@/lib/bridge";
import { arsenyxExport, configName } from "@/lib/build-calculator";
import { ago } from "@/lib/format";
import { notify } from "@/lib/toast";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app-store";
import type { ArsenyxCatalog, BuildEquipment } from "@/types";

function EquipmentBuild({
  equipment,
  catalog,
}: {
  equipment: BuildEquipment;
  catalog: ArsenyxCatalog | null;
}) {
  const [configIndex, setConfigIndex] = useState(equipment.active_config ?? 0);
  const [allConfigs, setAllConfigs] = useState(false);
  const index = equipment.configs[configIndex] ? configIndex : 0;
  const config = equipment.configs[index];
  const slots =
    config?.slots.map((slot, position) => ({ ...slot, position })) ?? [];
  const shards = equipment.shards.map((shard, position) => ({
    shard,
    position,
  }));
  const result = useMemo(
    () =>
      catalog ? arsenyxExport(equipment, catalog, index, allConfigs) : null,
    [equipment, catalog, index, allConfigs],
  );
  const copy = async () => {
    if (!result?.url) {
      return;
    }
    try {
      await navigator.clipboard.writeText(result.url);
      notify.success("Calculator link copied");
    } catch (error) {
      reportError(error);
    }
  };
  return (
    <div className="flex w-full min-w-0 flex-1 flex-col gap-4">
      <Section
        title={equipment.custom_name || equipment.name}
        description={`${equipment.category} · ${equipment.forma} Forma · ${equipment.orokin_upgrade ? "Orokin upgrade installed" : "No Orokin upgrade"}`}
      >
        <div className="flex flex-col gap-4">
          <div className="flex flex-wrap items-center gap-3">
            <ItemImage imageName={equipment.image_name} size={72} />
            {equipment.custom_name && (
              <span className="text-muted-foreground text-sm">
                {equipment.name}
              </span>
            )}
            {config && (
              <OptionSelect
                label="Saved configuration"
                value={String(index)}
                onChange={(value) => setConfigIndex(Number(value))}
                options={equipment.configs.map((entry, i) => ({
                  value: String(i),
                  label: `${configName(entry, i)}${equipment.active_config === i ? " · Equipped" : ""}`,
                }))}
              />
            )}
            {equipment.configs.length > 1 && (
              <CheckboxField
                id="all-configs"
                checked={allConfigs}
                onChange={setAllConfigs}
              >
                Include all configurations
              </CheckboxField>
            )}
          </div>
          {config ? (
            <div className="grid gap-2 @lg:grid-cols-2">
              {slots.map((slot) => (
                <div
                  key={slot.position}
                  className="bg-secondary/40 flex items-center justify-between gap-3 rounded-lg border px-3 py-2"
                >
                  <div className="min-w-0">
                    <span className="text-muted-foreground text-xs">
                      Slot {slot.position + 1}
                    </span>
                    <p
                      className={cn(
                        "truncate text-sm",
                        !slot.reference && "text-muted-foreground",
                      )}
                      title={slot.name}
                    >
                      {slot.name}
                    </p>
                  </div>
                  {slot.reference && (
                    <Badge variant={slot.rank === null ? "warning" : "outline"}>
                      {slot.rank === null
                        ? "Unknown rank"
                        : `Rank ${slot.rank}`}
                    </Badge>
                  )}
                </div>
              ))}
              {!config.slots.length && (
                <p className="text-muted-foreground text-sm">
                  This saved configuration has no upgrades.
                </p>
              )}
            </div>
          ) : (
            <EmptyPanel>
              No saved configurations were read for this equipment.
            </EmptyPanel>
          )}
          {config?.ability && (
            <p className="text-sm">
              Helminth:{" "}
              {config.ability.name ||
                config.ability.unique_name.split("/").pop()}{" "}
              · Ability {config.ability.index + 1}
            </p>
          )}
          {equipment.shards.some(Boolean) && (
            <div className="flex flex-wrap gap-2">
              {shards.map(
                ({ shard, position }) =>
                  shard && (
                    <Badge
                      key={position}
                      variant="secondary"
                      title={shard.upgrade_type}
                    >
                      {shard.color
                        .replace("ACC_", "")
                        .replace("_MYTHIC", " · Tauforged")}
                    </Badge>
                  ),
              )}
            </div>
          )}
        </div>
      </Section>
      <Section
        title="Calculate in Arsenyx"
        description="Open this build in Arsenyx's full editor to calculate stats and try changes."
      >
        <div className="flex flex-col gap-3">
          {result?.warnings.length ? (
            <div className="border-warning/40 bg-warning/5 rounded-lg border p-3 text-sm">
              <p className="mb-2 font-medium">
                Check these details in the calculator
              </p>
              <ul className="text-muted-foreground list-disc space-y-1 pl-5">
                {result.warnings.map((warning) => (
                  <li key={warning}>{warning}</li>
                ))}
              </ul>
            </div>
          ) : null}
          <p className="text-muted-foreground text-xs">
            Opening shares the selected equipment and build details with Arsenyx
            through the link. Changes in the calculator stay in Arsenyx. Check
            equipment rank, polarities, and conditional buffs there.
          </p>
          <div className="flex flex-wrap gap-2">
            <Button
              disabled={!result?.url}
              onClick={() => result?.url && openExternal(result.url)}
            >
              <ExternalLink className="size-4" /> Open in Arsenyx
            </Button>
            <Button variant="outline" disabled={!result?.url} onClick={copy}>
              <Copy className="size-4" /> Copy build link
            </Button>
          </div>
        </div>
      </Section>
    </div>
  );
}

export function BuildCalculatorPage() {
  const { data, error, loading, reload } = useAsyncData(
    "build_calculator",
    api.buildCalculator,
    ["inventoryUpdated"],
  );
  const catalog = useAsyncData("arsenyx_catalog", api.arsenyxCatalog);
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("all");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [scanning, setScanning] = useState(false);
  const status = useAppStore((state) => state.status);
  const setStatus = useAppStore((state) => state.setStatus);
  const categories = useMemo(
    () => [...new Set(data?.equipment.map((item) => item.category))].sort(),
    [data],
  );
  const equipment = useMemo(
    () =>
      (data?.equipment ?? []).filter(
        (item) =>
          (category === "all" || item.category === category) &&
          `${item.name} ${item.custom_name ?? ""}`
            .toLowerCase()
            .includes(query.toLowerCase()),
      ),
    [data, category, query],
  );
  const selected =
    equipment.find((item) => item.item_id === selectedId) ??
    equipment.find((item) => item.active_config !== null) ??
    equipment[0];
  const scan = async () => {
    setScanning(true);
    try {
      setStatus(await api.rescanInventory());
      reload();
    } catch (error) {
      reportError(error);
    } finally {
      setScanning(false);
    }
  };
  return (
    <Page
      title="Build Calculator"
      description="Your game builds, ready for a full build planner."
      loading={loading && !data}
      error={error}
      actions={
        <>
          <Button variant="outline" onClick={reload} disabled={loading}>
            Reload saved data
          </Button>
          <Button
            variant="outline"
            onClick={scan}
            disabled={scanning || status?.scanning}
          >
            <RefreshCw className={cn("size-4", scanning && "animate-spin")} />{" "}
            Pull from game
          </Button>
        </>
      }
    >
      <div className="text-muted-foreground flex flex-wrap items-center gap-2 text-xs">
        <Badge variant={status?.source === "live" ? "secondary" : "outline"}>
          {status?.source === "live" ? "Game inventory" : "Saved inventory"}
        </Badge>
        <span>
          Last read {ago(status?.last_scan_at ?? status?.last_sync_at)}
        </span>
        <span>· {data?.equipment.length ?? 0} equipment items</span>
      </div>
      {catalog.error && (
        <div className="flex flex-wrap items-center gap-3">
          <ErrorNote message={catalog.error} />
          <Button variant="outline" size="sm" onClick={catalog.reload}>
            Retry Arsenyx
          </Button>
        </div>
      )}
      {catalog.loading && !catalog.data && (
        <p className="text-muted-foreground text-sm">
          Loading Arsenyx equipment and upgrades…
        </p>
      )}
      <div className="flex flex-wrap gap-3">
        <SearchInput
          aria-label="Search equipment"
          placeholder="Search equipment…"
          value={query}
          onValueChange={setQuery}
        />
        <OptionSelect
          label="Equipment category"
          value={category}
          onChange={setCategory}
          options={[
            { value: "all", label: "All equipment" },
            ...categories.map((value) => ({ value, label: value })),
          ]}
        />
      </div>
      {selected ? (
        <div className="flex flex-col items-start gap-4 @4xl:flex-row">
          <div className="bg-card max-h-96 w-full shrink-0 overflow-y-auto rounded-xl border @4xl:sticky @4xl:top-4 @4xl:w-64">
            {equipment.map((item) => (
              <button
                type="button"
                key={item.item_id}
                aria-pressed={item.item_id === selected.item_id}
                onClick={() => setSelectedId(item.item_id)}
                className={cn(
                  "hover:bg-secondary/60 flex w-full items-center gap-3 border-b p-3 text-left last:border-b-0",
                  item.item_id === selected.item_id &&
                    "bg-secondary text-primary",
                )}
              >
                <ItemImage imageName={item.image_name} size={32} />
                <span className="min-w-0">
                  <span className="block truncate text-sm font-medium">
                    {item.custom_name || item.name}
                  </span>
                  <span className="text-muted-foreground text-xs">
                    {item.category} · {item.configs.length} configs
                  </span>
                </span>
              </button>
            ))}
          </div>
          <EquipmentBuild
            key={selected.item_id}
            equipment={selected}
            catalog={catalog.data}
          />
        </div>
      ) : (
        <EmptyPanel>
          {data?.equipment.length
            ? "No equipment matches your filters."
            : "Read your inventory from the game to see your saved builds here."}
        </EmptyPanel>
      )}
    </Page>
  );
}
