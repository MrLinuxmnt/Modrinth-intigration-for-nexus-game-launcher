import * as React from "react";
import { invoke } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  Boxes,
  Download,
  ExternalLink,
  FileUp,
  LayoutGrid,
  List,
  Loader2,
  PackagePlus,
  Plus,
  RefreshCw,
  Search,
  Settings2,
  UserRound,
  X,
} from "lucide-react";
import { useGames } from "@/hooks/useGames";
import { refreshGames } from "@/stores/gameStore";
import { useUiStore, type SortField } from "@/stores/uiStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { useToastStore } from "@/stores/toastStore";
import { sortGames, SORT_OPTIONS } from "@/components/Library/GameGrid";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { isMinecraftGame, minecraftCardMeta } from "@/lib/minecraft";
import { formatPlayTime } from "@/lib/utils";
import type { GameMenuHandlers } from "../library/GameMenuItems";
import { GameGridView } from "../library/GameGridView";
import { EmptyState } from "../library/CompletedTab";
import { MinecraftInstancePanel } from "./MinecraftInstancePanel";
import { useMinecraftProgress, progressLabel, progressFraction, type MinecraftProgress } from "./useMinecraftProgress";

const GREEN = "#1bd96a";

interface SyncResult {
  prismFound: boolean;
  prism: number;
  modrinth: number;
  icons: number;
}

interface ModpackHit {
  projectId: string;
  slug: string;
  title: string;
  description: string;
  author: string;
  iconUrl: string | null;
  downloads: number;
  gameVersions: string[];
  loaders: string[];
}

// New Prism instances should appear without a click: sync once per app run
// when the tab opens, and again whenever the window regains focus (e.g.
// after confirming a modpack import in Prism).
let syncedThisRun = false;

async function runSync(): Promise<SyncResult> {
  const res = await invoke<SyncResult>("sync_minecraft");
  await refreshGames();
  return res;
}

function compact(n: number): string {
  return new Intl.NumberFormat("de-DE", { notation: "compact", maximumFractionDigits: 1 }).format(n);
}

const btn =
  "pressable flex h-9 items-center gap-2 whitespace-nowrap rounded-lg border border-input bg-background/60 px-3 text-sm font-medium text-foreground outline-none hover:bg-accent/60 disabled:opacity-60";

interface Account {
  name: string;
  active: boolean;
}

type SetupState = "checking" | "installing" | "ready" | "failed";

function ProgressBar({ p }: { p: MinecraftProgress | undefined }) {
  const f = progressFraction(p);
  return (
    <div className="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-secondary">
      <div
        className={f == null ? "h-full w-1/3 animate-pulse rounded-full" : "h-full rounded-full transition-[width]"}
        style={{ width: f == null ? undefined : `${Math.round(f * 100)}%`, backgroundColor: GREEN }}
      />
    </div>
  );
}

export function MinecraftPage(menu: GameMenuHandlers) {
  const { games } = useGames();
  const viewMode = useUiStore((s) => s.viewMode);
  const sortField = useUiStore((s) => s.sortField);
  const sortDirection = useUiStore((s) => s.sortDirection);
  const setQuickViewIds = useUiStore((s) => s.setQuickViewIds);
  const hiddenIds = useSettingsStore((s) => s.hiddenGameIds);
  const addToast = useToastStore((s) => s.addToast);

  const [query, setQuery] = React.useState("");
  const [syncing, setSyncing] = React.useState(false);
  const [prismMissing, setPrismMissing] = React.useState(false);
  const [showInstall, setShowInstall] = React.useState(false);
  const [showCreate, setShowCreate] = React.useState(false);
  const [panelId, setPanelId] = React.useState<string | null>(null);
  const [setup, setSetup] = React.useState<SetupState>("checking");
  const [setupError, setSetupError] = React.useState<string | null>(null);
  const [accounts, setAccounts] = React.useState<Account[]>([]);
  const [account, setAccount] = React.useState<string>("");
  const progress = useMinecraftProgress();

  const instances = React.useMemo(
    () => games.filter((g) => isMinecraftGame(g) && !hiddenIds.includes(g.id) && g.status !== "removed"),
    [games, hiddenIds],
  );

  const filtered = React.useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = q
      ? instances.filter((g) => `${g.name} ${g.description ?? ""}`.toLowerCase().includes(q))
      : instances;
    return sortGames(list, sortField, sortDirection);
  }, [instances, query, sortField, sortDirection]);

  React.useEffect(() => {
    setQuickViewIds(filtered.map((g) => g.id));
  }, [filtered, setQuickViewIds]);

  const loadAccounts = React.useCallback(async () => {
    try {
      setAccounts(await invoke<Account[]>("prism_accounts"));
      setAccount((await invoke<string | null>("get_minecraft_account")) ?? "");
    } catch {
      // no Prism yet
    }
  }, []);

  /** Installs Prism (and lets it fetch Java) when it is missing. */
  const runSetup = React.useCallback(async () => {
    setSetup("installing");
    setSetupError(null);
    try {
      await invoke("minecraft_setup");
      await runSync();
      await loadAccounts();
      setPrismMissing(false);
      setSetup("ready");
      addToast({ type: "success", message: "Prism Launcher ist eingerichtet." });
    } catch (e) {
      setSetup("failed");
      setSetupError(String(e));
    }
  }, [addToast, loadAccounts]);

  const sync = React.useCallback(
    async (manual: boolean) => {
      setSyncing(true);
      try {
        const res = await runSync();
        setPrismMissing(!res.prismFound);
        if (!res.prismFound) {
          void runSetup();
        } else {
          setSetup("ready");
          void loadAccounts();
        }
        if (manual) {
          addToast({
            type: "success",
            message: `Minecraft synchronisiert: ${res.prism} Prism-Instanzen, ${res.modrinth} Modrinth-Profile`,
          });
        }
      } catch (e) {
        addToast({ type: "error", message: `Minecraft-Sync fehlgeschlagen: ${String(e)}` });
      } finally {
        setSyncing(false);
      }
    },
    [addToast, runSetup, loadAccounts],
  );

  React.useEffect(() => {
    if (!syncedThisRun) {
      syncedThisRun = true;
      void sync(false);
    } else {
      void invoke<SyncResult>("sync_minecraft")
        .then((r) => {
          setPrismMissing(!r.prismFound);
          setSetup(r.prismFound ? "ready" : "failed");
          return refreshGames();
        })
        .catch(() => {});
      void loadAccounts();
    }
    const onFocus = () => {
      void runSync().catch(() => {});
      void loadAccounts();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [sync, loadAccounts]);

  const chooseAccount = React.useCallback(
    async (name: string) => {
      setAccount(name);
      try {
        await invoke("set_minecraft_account", { name: name || null });
      } catch (e) {
        addToast({ type: "error", message: String(e) });
      }
    },
    [addToast],
  );

  const openPrism = React.useCallback(async () => {
    try {
      await invoke("open_prism", { gameId: null });
    } catch (e) {
      addToast({ type: "error", message: String(e) });
    }
  }, [addToast]);

  const openQuickView = React.useCallback((id: string) => setPanelId(id), []);
  const panelGame = panelId ? instances.find((g) => g.id === panelId) ?? null : null;
  const openFull = React.useCallback((id: string) => useUiStore.getState().setDetailOverlayGameId(id), []);

  return (
    <div data-testid="minecraft-page" className="relative flex flex-col">
      <div className="flex flex-col gap-0 px-6 pt-6">
        <div className="flex flex-wrap items-end justify-between gap-x-6 gap-y-3 border-b border-border pb-4">
          <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
            <h1 className="flex items-center gap-2.5 text-[26px] font-semibold leading-tight tracking-[-0.02em] text-foreground">
              <Boxes className="size-6" style={{ color: GREEN }} strokeWidth={1.8} />
              Minecraft
            </h1>
            <span className="text-[13px] text-muted-foreground">
              {instances.length} {instances.length === 1 ? "Instanz" : "Instanzen"}
            </span>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <div className="relative">
              <Search className="pointer-events-none absolute left-3 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Instanzen suchen..."
                className="h-9 w-48 rounded-lg border border-input bg-background/60 pl-8 pr-3 text-sm text-foreground outline-none focus:ring-2 focus:ring-ring"
              />
            </div>

            <button
              type="button"
              onClick={() => setShowInstall((v) => !v)}
              className="pressable flex h-9 items-center gap-2 whitespace-nowrap rounded-lg px-3 text-sm font-semibold text-black outline-none hover:brightness-110"
              style={{ backgroundColor: GREEN }}
            >
              <PackagePlus className="size-4" strokeWidth={1.8} />
              Modpack installieren
            </button>

            <button type="button" onClick={() => setShowCreate((v) => !v)} className={btn} title="Neue Instanz anlegen">
              <Plus className="size-4" strokeWidth={1.8} />
              Neue Instanz
            </button>

            {accounts.length > 0 && (
              <label className="flex h-9 items-center gap-1.5 rounded-lg border border-input bg-background/60 px-2 text-sm text-foreground">
                <UserRound className="size-4 text-muted-foreground" strokeWidth={1.7} />
                <span className="sr-only">Minecraft-Konto</span>
                <select
                  value={account}
                  onChange={(e) => void chooseAccount(e.target.value)}
                  className="bg-transparent text-sm outline-none"
                  title="Mit welchem Konto gespielt wird"
                >
                  <option value="">{accounts.find((a) => a.active)?.name ?? "Standardkonto"} (Standard)</option>
                  {accounts.map((a) => (
                    <option key={a.name} value={a.name}>
                      {a.name}
                    </option>
                  ))}
                </select>
              </label>
            )}

            <button type="button" onClick={() => void sync(true)} disabled={syncing} className={btn} title="Instanzen neu einlesen">
              {syncing ? (
                <Loader2 className="size-4 animate-spin" style={{ color: GREEN }} />
              ) : (
                <RefreshCw className="size-4" style={{ color: GREEN }} strokeWidth={1.7} />
              )}
              Synchronisieren
            </button>

            <button type="button" onClick={openPrism} className={btn} title="Prism Launcher öffnen (Konten, Java, neue Instanz)">
              <Settings2 className="size-4" strokeWidth={1.7} />
              Prism
            </button>

            <Select value={sortField} onValueChange={(v) => useUiStore.getState().setSortField(v as SortField)}>
              <SelectTrigger aria-label="Sortierung" className="min-w-44">
                <span className="text-muted-foreground">Sort</span>
                <SelectValue />
              </SelectTrigger>
              <SelectContent align="end">
                {SORT_OPTIONS.map((o) => (
                  <SelectItem key={o.value} value={o.value}>
                    {o.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>

            <SegmentedControl
              aria-label="Layout"
              value={viewMode}
              onValueChange={(v) => useUiStore.getState().setViewMode(v)}
              options={[
                { value: "grid", label: "Grid view", icon: <LayoutGrid className="size-3.5" strokeWidth={1.5} />, iconOnly: true },
                { value: "list", label: "List view", icon: <List className="size-3.5" strokeWidth={1.5} />, iconOnly: true },
              ]}
            />
          </div>
        </div>
      </div>

      {showInstall && (
        <ModpackInstaller
          progress={progress}
          onClose={() => setShowInstall(false)}
          onInstalled={(id) => {
            void runSync().then(() => setPanelId(id));
          }}
        />
      )}
      {showCreate && (
        <CreateInstance
          onClose={() => setShowCreate(false)}
          onCreated={(id) => {
            setShowCreate(false);
            void runSync().then(() => setPanelId(id));
          }}
        />
      )}
      {panelGame && <MinecraftInstancePanel game={panelGame} onClose={() => setPanelId(null)} onPlay={menu.onPlay} />}

      <div className="px-6 pb-10 pt-5">
        {setup === "installing" && (
          <div className="mb-4 rounded-lg border border-border bg-card/60 px-4 py-3 text-sm text-foreground">
            <div className="flex items-center gap-2">
              <Loader2 className="size-4 animate-spin" style={{ color: GREEN }} />
              Minecraft wird eingerichtet: {progressLabel(progress["prism"]) ?? "Prism Launcher wird installiert"}
            </div>
            <ProgressBar p={progress["prism"]} />
          </div>
        )}
        {setup === "failed" && prismMissing && (
          <div className="mb-4 rounded-lg border border-red-500/40 bg-red-500/10 px-4 py-3 text-sm text-foreground">
            Einrichtung fehlgeschlagen{setupError ? `: ${setupError}` : "."}{" "}
            <button type="button" className="underline" onClick={() => void runSetup()}>
              Nochmal versuchen
            </button>
          </div>
        )}
        {setup === "ready" && !prismMissing && accounts.length === 0 && (
          <div className="mb-4 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-yellow-500/40 bg-yellow-500/10 px-4 py-3 text-sm text-foreground">
            <span>
              Noch kein Minecraft-Konto. Melde dich einmal in Prism an (Konten → Microsoft hinzufügen). Danach startet
              alles aus Nexus.
            </span>
            <button type="button" className={btn} onClick={openPrism}>
              Anmelden
            </button>
          </div>
        )}
        {filtered.length === 0 ? (
          <EmptyState
            title={query ? "Keine Treffer" : "Noch keine Minecraft-Instanzen"}
            body={
              query
                ? `Keine Instanz passt zu „${query}“.`
                : "Installiere ein Modpack oder lege in Prism eine Instanz an. Sie erscheint dann automatisch hier."
            }
          />
        ) : (
          <GameGridView
            games={filtered}
            viewMode={viewMode}
            selectedId={panelId}
            metaFor={(g) => {
              const extra = minecraftCardMeta(g);
              const played = g.totalPlayTimeS > 0 ? formatPlayTime(g.totalPlayTimeS) : "neu";
              return <span className="truncate">{extra ? `${extra} · ${played}` : played}</span>;
            }}
            onOpen={openQuickView}
            onOpenFull={openFull}
            {...menu}
          />
        )}
        <p className="mt-6 text-xs text-muted-foreground">
          Klick auf eine Instanz öffnet Welten, Server, Backups, RAM und Ordner. „Mods verwalten“ öffnet Mods,
          Resource Packs und Shader mit Download von Modrinth und CurseForge.
        </p>
      </div>
    </div>
  );
}

function ModpackInstaller({
  onClose,
  onInstalled,
  progress,
}: {
  onClose: () => void;
  onInstalled: (gameId: string) => void;
  progress: Record<string, MinecraftProgress>;
}) {
  const addToast = useToastStore((s) => s.addToast);
  const [q, setQ] = React.useState("");
  const [hits, setHits] = React.useState<ModpackHit[]>([]);
  const [loading, setLoading] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const [busyId, setBusyId] = React.useState<string | null>(null);
  const [link, setLink] = React.useState("");

  // Debounced Modrinth search; an empty query lists the most downloaded packs.
  React.useEffect(() => {
    let cancelled = false;
    const t = window.setTimeout(async () => {
      setLoading(true);
      setError(null);
      try {
        const res = await invoke<ModpackHit[]>("search_modrinth_modpacks", { query: q });
        if (!cancelled) setHits(res);
      } catch (e) {
        if (!cancelled) setError(String(e));
      } finally {
        if (!cancelled) setLoading(false);
      }
    }, 350);
    return () => {
      cancelled = true;
      window.clearTimeout(t);
    };
  }, [q]);

  const [installed, setInstalled] = React.useState<Record<string, boolean>>({});
  const imported = React.useCallback(() => {
    addToast({
      type: "success",
      message: "Prism öffnet den Import. Dort mit OK bestätigen, danach erscheint die Instanz hier.",
    });
  }, [addToast]);

  const install = React.useCallback(
    async (hit: ModpackHit) => {
      setBusyId(hit.projectId);
      try {
        const gameId = await invoke<string>("install_modrinth_modpack", { projectId: hit.projectId, versionId: null });
        setInstalled((m) => ({ ...m, [hit.projectId]: true }));
        addToast({ type: "success", message: `${hit.title} ist installiert und spielbereit.` });
        onInstalled(gameId);
      } catch (e) {
        addToast({ type: "error", message: String(e) });
      } finally {
        setBusyId(null);
      }
    },
    [addToast, onInstalled],
  );

  const importInput = React.useCallback(
    async (input: string) => {
      try {
        await invoke("import_modpack", { input });
        setLink("");
        imported();
      } catch (e) {
        addToast({ type: "error", message: String(e) });
      }
    },
    [addToast, imported],
  );

  const pickFile = React.useCallback(async () => {
    const picked = await openDialog({
      multiple: false,
      filters: [{ name: "Modpack", extensions: ["mrpack", "zip"] }],
    });
    if (typeof picked === "string") void importInput(picked);
  }, [importInput]);

  const site = (s: string) => invoke("open_modpack_site", { site: s }).catch(() => {});

  return (
    <section className="mx-6 mt-5 rounded-xl border border-border bg-card/60 p-4" aria-label="Modpack installieren">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="relative min-w-[260px] flex-1">
          <Search className="pointer-events-none absolute left-3 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
          <input
            autoFocus
            type="text"
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Modpacks auf Modrinth suchen (z. B. Fabulously Optimized, Cobblemon)..."
            className="h-9 w-full rounded-lg border border-input bg-background/60 pl-8 pr-3 text-sm text-foreground outline-none focus:ring-2 focus:ring-ring"
          />
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button type="button" className={btn} onClick={() => site("curseforge")} title="CurseForge im Browser – „Install“ öffnet Prism">
            <ExternalLink className="size-4 text-[#f16436]" strokeWidth={1.7} />
            CurseForge
          </button>
          <button type="button" className={btn} onClick={() => site("ftb")} title="Feed The Beast im Browser">
            <ExternalLink className="size-4" strokeWidth={1.7} />
            FTB
          </button>
          <button type="button" className={btn} onClick={pickFile} title=".mrpack oder CurseForge-.zip importieren">
            <FileUp className="size-4" strokeWidth={1.7} />
            Datei
          </button>
          <button type="button" aria-label="Schließen" className={btn} onClick={onClose}>
            <X className="size-4" strokeWidth={1.7} />
          </button>
        </div>
      </div>

      <form
        className="mt-3 flex gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (link.trim()) void importInput(link);
        }}
      >
        <input
          type="text"
          value={link}
          onChange={(e) => setLink(e.target.value)}
          placeholder="Oder Link einfügen: modrinth.com/modpack/…, Download-Link, curseforge://…"
          className="h-9 flex-1 rounded-lg border border-input bg-background/60 px-3 text-sm text-foreground outline-none focus:ring-2 focus:ring-ring"
        />
        <button type="submit" className={btn} disabled={!link.trim()}>
          <Download className="size-4" strokeWidth={1.7} />
          Importieren
        </button>
      </form>

      <div className="mt-4 max-h-[420px] overflow-y-auto pr-1">
        {loading && hits.length === 0 ? (
          <div className="flex items-center gap-2 py-6 text-sm text-muted-foreground">
            <Loader2 className="size-4 animate-spin" /> Suche auf Modrinth…
          </div>
        ) : error ? (
          <p className="py-4 text-sm text-red-400">{error}</p>
        ) : hits.length === 0 ? (
          <p className="py-4 text-sm text-muted-foreground">Keine Modpacks gefunden.</p>
        ) : (
          <ul className="grid grid-cols-[repeat(auto-fill,minmax(320px,1fr))] gap-2.5">
            {hits.map((h) => (
              <li key={h.projectId} className="flex gap-3 rounded-lg border border-border bg-background/40 p-3">
                {h.iconUrl ? (
                  <img src={h.iconUrl} alt="" className="size-14 shrink-0 rounded-md object-cover" loading="lazy" />
                ) : (
                  <div className="flex size-14 shrink-0 items-center justify-center rounded-md bg-secondary">
                    <Boxes className="size-6 text-muted-foreground" />
                  </div>
                )}
                <div className="flex min-w-0 flex-1 flex-col">
                  <div className="flex items-baseline gap-2">
                    <span className="truncate text-sm font-semibold text-foreground">{h.title}</span>
                    <span className="shrink-0 text-xs text-muted-foreground">von {h.author}</span>
                  </div>
                  <p className="line-clamp-2 text-xs text-muted-foreground">{h.description}</p>
                  {busyId === h.projectId && (
                    <div className="pt-1">
                      <span className="text-[11px] text-muted-foreground">
                        {progressLabel(progress[`pack:${h.projectId}`]) ?? "Wird vorbereitet…"}
                      </span>
                      <ProgressBar p={progress[`pack:${h.projectId}`]} />
                    </div>
                  )}
                  <div className="mt-auto flex items-center justify-between gap-2 pt-1.5">
                    <span className="truncate text-[11px] text-muted-foreground">
                      {compact(h.downloads)} Downloads
                      {h.gameVersions.length > 0 && ` · ${h.gameVersions[0]}`}
                      {h.loaders.length > 0 && ` · ${h.loaders.join(", ")}`}
                    </span>
                    <button
                      type="button"
                      disabled={busyId !== null || installed[h.projectId]}
                      onClick={() => void install(h)}
                      className="pressable flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2.5 text-xs font-semibold text-black outline-none hover:brightness-110 disabled:opacity-60"
                      style={{ backgroundColor: GREEN }}
                    >
                      {busyId === h.projectId ? <Loader2 className="size-3.5 animate-spin" /> : <Download className="size-3.5" />}
                      {installed[h.projectId] ? "Installiert" : "Installieren"}
                    </button>
                  </div>
                </div>
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}

interface McVersion {
  id: string;
  kind: string;
}

const LOADERS = [
  { value: "vanilla", label: "Vanilla" },
  { value: "fabric", label: "Fabric" },
  { value: "quilt", label: "Quilt" },
  { value: "neoforge", label: "NeoForge" },
  { value: "forge", label: "Forge" },
];

function CreateInstance({ onClose, onCreated }: { onClose: () => void; onCreated: (gameId: string) => void }) {
  const addToast = useToastStore((s) => s.addToast);
  const [versions, setVersions] = React.useState<McVersion[]>([]);
  const [snapshots, setSnapshots] = React.useState(false);
  const [version, setVersion] = React.useState("");
  const [loader, setLoader] = React.useState("fabric");
  const [name, setName] = React.useState("");
  const [busy, setBusy] = React.useState(false);

  React.useEffect(() => {
    invoke<McVersion[]>("minecraft_versions", { snapshots })
      .then((v) => {
        setVersions(v);
        setVersion((cur) => (cur && v.some((x) => x.id === cur) ? cur : v[0]?.id ?? ""));
      })
      .catch((e) => addToast({ type: "error", message: String(e) }));
  }, [snapshots, addToast]);

  const create = async () => {
    if (!version) return;
    setBusy(true);
    try {
      const id = await invoke<string>("create_minecraft_instance", { name, mcVersion: version, loader });
      addToast({ type: "success", message: "Instanz angelegt. Beim ersten Start lädt Prism Minecraft und Java." });
      onCreated(id);
    } catch (e) {
      addToast({ type: "error", message: String(e) });
    } finally {
      setBusy(false);
    }
  };

  const field =
    "h-9 rounded-lg border border-input bg-background/60 px-3 text-sm text-foreground outline-none focus:ring-2 focus:ring-ring";

  return (
    <section className="mx-6 mt-5 rounded-xl border border-border bg-card/60 p-4" aria-label="Neue Instanz">
      <div className="flex flex-wrap items-end gap-3">
        <label className="flex flex-col gap-1 text-xs text-muted-foreground">
          Name
          <input className={field + " w-56"} value={name} onChange={(e) => setName(e.target.value)} placeholder="z. B. Survival 1.21" />
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted-foreground">
          Minecraft-Version
          <select className={field + " w-40"} value={version} onChange={(e) => setVersion(e.target.value)}>
            {versions.map((v) => (
              <option key={v.id} value={v.id}>
                {v.id}
                {v.kind === "snapshot" ? " (Snapshot)" : ""}
              </option>
            ))}
          </select>
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted-foreground">
          Mod-Loader
          <select className={field + " w-36"} value={loader} onChange={(e) => setLoader(e.target.value)}>
            {LOADERS.map((l) => (
              <option key={l.value} value={l.value}>
                {l.label}
              </option>
            ))}
          </select>
        </label>
        <label className="flex h-9 items-center gap-2 text-xs text-muted-foreground">
          <input type="checkbox" checked={snapshots} onChange={(e) => setSnapshots(e.target.checked)} />
          Snapshots
        </label>
        <div className="ml-auto flex gap-2">
          <button
            type="button"
            disabled={busy || !version}
            onClick={() => void create()}
            className="pressable flex h-9 items-center gap-2 rounded-lg px-4 text-sm font-semibold text-black outline-none hover:brightness-110 disabled:opacity-60"
            style={{ backgroundColor: GREEN }}
          >
            {busy ? <Loader2 className="size-4 animate-spin" /> : <Plus className="size-4" />}
            Anlegen
          </button>
          <button type="button" aria-label="Schließen" className={btn} onClick={onClose}>
            <X className="size-4" strokeWidth={1.7} />
          </button>
        </div>
      </div>
    </section>
  );
}
