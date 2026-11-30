import * as React from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Archive,
  Blocks,
  FileWarning,
  FolderOpen,
  Globe,
  Loader2,
  MemoryStick,
  Play,
  RefreshCw,
  Save,
  Server,
  X,
} from "lucide-react";
import type { Game } from "@/stores/gameStore";
import { useToastStore } from "@/stores/toastStore";
import { refreshGames } from "@/stores/gameStore";
import { formatPlayTime } from "@/lib/utils";
import { useMinecraftProgress, progressLabel } from "./useMinecraftProgress";

const GREEN = "#1bd96a";

interface Details {
  isPrism: boolean;
  summary: string | null;
  running: boolean;
  mods: number;
  modsDisabled: number;
  resourcePacks: number;
  shaderPacks: number;
  screenshots: number;
  worlds: { folder: string; lastPlayed: number }[];
  servers: { name: string; ip: string }[];
  crashes: { file: string; time: number }[];
  memoryMb: number | null;
  globalMemoryMb: number | null;
  pack: { source: string; projectId: string; versionId: string; versionName: string; byNexus: boolean } | null;
}

const RAM_STEPS = [2048, 3072, 4096, 6144, 8192, 10240, 12288, 16384];

function ago(unix: number): string {
  if (!unix) return "";
  const d = Math.floor((Date.now() / 1000 - unix) / 86400);
  if (d <= 0) return "heute";
  if (d === 1) return "gestern";
  if (d < 30) return `vor ${d} Tagen`;
  return new Date(unix * 1000).toLocaleDateString("de-DE");
}

const chip =
  "pressable flex h-8 items-center gap-1.5 rounded-md border border-input bg-background/60 px-2.5 text-xs font-medium text-foreground outline-none hover:bg-accent/60 disabled:opacity-50";

function Section({ title, icon, children }: { title: string; icon: React.ReactNode; children: React.ReactNode }) {
  return (
    <section className="border-t border-border px-5 py-4">
      <h3 className="mb-2.5 flex items-center gap-2 text-[13px] font-semibold text-foreground">
        {icon}
        {title}
      </h3>
      {children}
    </section>
  );
}

export function MinecraftInstancePanel({
  game,
  onClose,
  onPlay,
}: {
  game: Game;
  onClose: () => void;
  onPlay: (game: Game) => void;
}) {
  const addToast = useToastStore((s) => s.addToast);
  const progress = useMinecraftProgress();
  const [details, setDetails] = React.useState<Details | null>(null);
  const [error, setError] = React.useState<string | null>(null);
  const [busy, setBusy] = React.useState<string | null>(null);
  const [update, setUpdate] = React.useState<{ versionId: string; versionName: string } | null | undefined>(undefined);

  const load = React.useCallback(async () => {
    try {
      setDetails(await invoke<Details>("minecraft_details", { gameId: game.id }));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [game.id]);

  React.useEffect(() => {
    setDetails(null);
    setUpdate(undefined);
    void load();
  }, [load]);

  React.useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const run = React.useCallback(
    async (key: string, fn: () => Promise<unknown>, ok?: string) => {
      setBusy(key);
      try {
        await fn();
        if (ok) addToast({ type: "success", message: ok });
      } catch (e) {
        addToast({ type: "error", message: String(e) });
      } finally {
        setBusy(null);
      }
    },
    [addToast],
  );

  const play = React.useCallback(
    async (options: { world?: string; server?: string } | null) => {
      try {
        await invoke("set_minecraft_launch_options", { options });
      } catch {
        // launch without extras
      }
      onPlay(game);
    },
    [game, onPlay],
  );

  const open = (target: string) =>
    invoke("minecraft_open", { gameId: game.id, target }).catch((e) => addToast({ type: "error", message: String(e) }));

  const cover = game.coverUrl; // already resolved (custom cover first) by the store
  const d = details;
  const updateTask = progress[`update:${game.id}`];

  return (
    <div className="fixed inset-0 z-40 flex justify-end" role="dialog" aria-label={`${game.name} – Instanz`}>
      <button type="button" aria-label="Schließen" className="absolute inset-0 bg-black/40" onClick={onClose} />
      <aside className="relative flex h-full w-[460px] max-w-full flex-col overflow-y-auto border-l border-border bg-background shadow-2xl">
        <header className="flex items-start gap-4 px-5 pb-4 pt-5">
          {cover ? (
            <img src={cover} alt="" className="size-16 shrink-0 rounded-lg object-cover" />
          ) : (
            <div className="flex size-16 shrink-0 items-center justify-center rounded-lg bg-secondary">
              <Blocks className="size-7 text-muted-foreground" />
            </div>
          )}
          <div className="min-w-0 flex-1">
            <h2 className="truncate text-lg font-semibold text-foreground">{game.name}</h2>
            <p className="text-xs text-muted-foreground">{d?.summary ?? game.description ?? ""}</p>
            <p className="mt-1 text-xs text-muted-foreground">
              {formatPlayTime(game.totalPlayTimeS)} gespielt
              {d?.running && <span className="ml-2 font-semibold" style={{ color: GREEN }}>● läuft</span>}
            </p>
          </div>
          <button type="button" aria-label="Schließen" onClick={onClose} className="rounded-md p-1 text-muted-foreground hover:bg-accent/60">
            <X className="size-4" />
          </button>
        </header>

        <div className="flex flex-wrap gap-2 px-5 pb-4">
          <button
            type="button"
            onClick={() => void play(null)}
            disabled={d?.running}
            className="pressable flex h-9 items-center gap-2 rounded-lg px-4 text-sm font-semibold text-black outline-none hover:brightness-110 disabled:opacity-60"
            style={{ backgroundColor: GREEN }}
          >
            <Play className="size-4" fill="currentColor" /> Spielen
          </button>
          {d?.isPrism && (
            <button type="button" className={chip + " h-9"} onClick={() => void invoke("open_prism", { gameId: game.id })}>
              <Blocks className="size-4" /> Mods verwalten
            </button>
          )}
          <button type="button" className={chip + " h-9"} onClick={() => void load()} title="Neu einlesen">
            <RefreshCw className="size-4" />
          </button>
        </div>

        {error && <p className="px-5 pb-4 text-sm text-red-400">{error}</p>}
        {!d && !error && (
          <div className="flex items-center gap-2 px-5 py-6 text-sm text-muted-foreground">
            <Loader2 className="size-4 animate-spin" /> Instanz wird gelesen…
          </div>
        )}

        {d && (
          <>
            <dl className="grid grid-cols-4 gap-2 px-5 pb-4 text-center">
              {[
                ["Mods", d.mods + (d.modsDisabled ? ` (+${d.modsDisabled} aus)` : "")],
                ["Welten", String(d.worlds.length)],
                ["Packs", String(d.resourcePacks)],
                ["Shader", String(d.shaderPacks)],
              ].map(([k, v]) => (
                <div key={k} className="rounded-lg bg-secondary/60 px-2 py-2">
                  <dt className="text-[11px] text-muted-foreground">{k}</dt>
                  <dd className="text-sm font-semibold text-foreground">{v}</dd>
                </div>
              ))}
            </dl>

            {d.pack && (
              <Section title="Modpack" icon={<Archive className="size-4" />}>
                <p className="text-xs text-muted-foreground">
                  {d.pack.source === "modrinth" ? "Modrinth" : d.pack.source} · installierte Version {d.pack.versionName || "?"}
                </p>
                <div className="mt-2 flex flex-wrap items-center gap-2">
                  {update === undefined ? (
                    <button
                      type="button"
                      className={chip}
                      disabled={busy === "check"}
                      onClick={() =>
                        void run("check", async () => {
                          const u = await invoke<{ versionId: string; versionName: string } | null>("check_modpack_update", { gameId: game.id });
                          setUpdate(u);
                          if (!u) addToast({ type: "success", message: "Modpack ist aktuell." });
                        })
                      }
                    >
                      {busy === "check" ? <Loader2 className="size-3.5 animate-spin" /> : <RefreshCw className="size-3.5" />}
                      Auf Updates prüfen
                    </button>
                  ) : update ? (
                    d.pack.byNexus ? (
                      <button
                        type="button"
                        className={chip}
                        style={{ borderColor: GREEN }}
                        disabled={busy === "update" || d.running}
                        onClick={() =>
                          void run("update", async () => {
                            const v = await invoke<string>("update_modpack", { gameId: game.id });
                            setUpdate(null);
                            await refreshGames();
                            await load();
                            addToast({ type: "success", message: `${game.name} ist jetzt auf Version ${v}.` });
                          })
                        }
                      >
                        {busy === "update" ? <Loader2 className="size-3.5 animate-spin" /> : <RefreshCw className="size-3.5" />}
                        Auf {update.versionName} aktualisieren
                      </button>
                    ) : (
                      <button type="button" className={chip} onClick={() => void invoke("open_prism", { gameId: game.id })}>
                        Update {update.versionName} in Prism installieren
                      </button>
                    )
                  ) : (
                    <span className="text-xs text-muted-foreground">Aktuell.</span>
                  )}
                  {busy === "update" && <span className="text-xs text-muted-foreground">{progressLabel(updateTask)}</span>}
                </div>
              </Section>
            )}

            <Section title="Welten" icon={<Globe className="size-4" />}>
              {d.worlds.length === 0 ? (
                <p className="text-xs text-muted-foreground">Noch keine Welt.</p>
              ) : (
                <ul className="flex flex-col gap-1.5">
                  {d.worlds.slice(0, 12).map((w) => (
                    <li key={w.folder} className="flex items-center gap-2 rounded-md bg-secondary/40 px-2.5 py-1.5">
                      <span className="min-w-0 flex-1 truncate text-sm text-foreground">{w.folder}</span>
                      <span className="shrink-0 text-[11px] text-muted-foreground">{ago(w.lastPlayed)}</span>
                      {d.isPrism && (
                        <button type="button" className={chip} title="Direkt in diese Welt" disabled={d.running} onClick={() => void play({ world: w.folder })}>
                          <Play className="size-3.5" />
                        </button>
                      )}
                      <button
                        type="button"
                        className={chip}
                        title="Welt als ZIP sichern"
                        disabled={busy === `bk:${w.folder}`}
                        onClick={() =>
                          void run(
                            `bk:${w.folder}`,
                            () => invoke("backup_world", { gameId: game.id, world: w.folder }),
                            `„${w.folder}“ gesichert (Dokumente\\Nexus\\Minecraft-Backups).`,
                          )
                        }
                      >
                        {busy === `bk:${w.folder}` ? <Loader2 className="size-3.5 animate-spin" /> : <Save className="size-3.5" />}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
              <button type="button" className={chip + " mt-2"} onClick={() => open("backups")}>
                <FolderOpen className="size-3.5" /> Backups öffnen
              </button>
            </Section>

            {d.servers.length > 0 && (
              <Section title="Server" icon={<Server className="size-4" />}>
                <ul className="flex flex-col gap-1.5">
                  {d.servers.map((s) => (
                    <li key={s.ip + s.name} className="flex items-center gap-2 rounded-md bg-secondary/40 px-2.5 py-1.5">
                      <span className="min-w-0 flex-1 truncate text-sm text-foreground">{s.name}</span>
                      <span className="max-w-[140px] shrink-0 truncate text-[11px] text-muted-foreground">{s.ip}</span>
                      {d.isPrism && (
                        <button type="button" className={chip} title="Direkt beitreten" disabled={d.running} onClick={() => void play({ server: s.ip })}>
                          <Play className="size-3.5" />
                        </button>
                      )}
                    </li>
                  ))}
                </ul>
              </Section>
            )}

            {d.isPrism && (
              <Section title="Arbeitsspeicher" icon={<MemoryStick className="size-4" />}>
                <select
                  aria-label="RAM für diese Instanz"
                  value={d.memoryMb ?? ""}
                  onChange={(e) =>
                    void run("ram", async () => {
                      const v = e.target.value ? Number(e.target.value) : null;
                      await invoke("set_instance_memory", { gameId: game.id, maxMb: v });
                      await load();
                    })
                  }
                  className="h-8 rounded-md border border-input bg-background/60 px-2 text-sm text-foreground outline-none"
                >
                  <option value="">
                    Standard von Prism{d.globalMemoryMb ? ` (${Math.round(d.globalMemoryMb / 1024)} GB)` : ""}
                  </option>
                  {RAM_STEPS.map((mb) => (
                    <option key={mb} value={mb}>
                      {mb / 1024} GB
                    </option>
                  ))}
                </select>
                <p className="mt-1.5 text-[11px] text-muted-foreground">Gilt ab dem nächsten Start.</p>
              </Section>
            )}

            <Section title="Abstürze und Logs" icon={<FileWarning className="size-4" />}>
              {d.crashes.length === 0 ? (
                <p className="text-xs text-muted-foreground">Keine Crash-Reports.</p>
              ) : (
                <p className="text-xs text-muted-foreground">
                  Letzter Absturz {ago(d.crashes[0].time)} ({d.crashes.length} Reports)
                </p>
              )}
              <div className="mt-2 flex flex-wrap gap-2">
                {d.crashes.length > 0 && (
                  <button type="button" className={chip} onClick={() => open("crash")}>
                    Letzten Crash-Report öffnen
                  </button>
                )}
                <button type="button" className={chip} onClick={() => open("latest-log")}>
                  Log öffnen
                </button>
              </div>
            </Section>

            <Section title="Ordner" icon={<FolderOpen className="size-4" />}>
              <div className="flex flex-wrap gap-2">
                {[
                  ["instance", "Instanz"],
                  ["mods", "Mods"],
                  ["saves", "Welten"],
                  ["screenshots", `Screenshots (${d.screenshots})`],
                  ["resourcepacks", "Resource Packs"],
                  ["shaderpacks", "Shader"],
                  ["config", "Config"],
                ].map(([t, label]) => (
                  <button key={t} type="button" className={chip} onClick={() => open(t)}>
                    {label}
                  </button>
                ))}
              </div>
            </Section>
          </>
        )}
      </aside>
    </div>
  );
}
