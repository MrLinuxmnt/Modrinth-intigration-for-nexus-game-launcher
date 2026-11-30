//! Minecraft in Nexus: Prism Launcher instances (plus Modrinth App profiles,
//! see `modrinth.rs`) show up as games in their own tab.
//!
//! Prism stays the engine: it owns accounts, Java, mod loaders, modpack
//! installs (Modrinth, CurseForge, FTB, ...) and per-instance mod management.
//! Nexus only reads Prism's files and drives it through its command line
//! (`-l` launch, `--show` instance window, `-I` import), so nothing in
//! Prism's data is ever written by Nexus.

use crate::db::DbState;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

pub const PRISM_PREFIX: &str = "prism_";
pub const MODRINTH_PREFIX: &str = "modrinth_";

pub const MODRINTH_API: &str = "https://api.modrinth.com/v2";
pub const USER_AGENT: &str = "Henner4746/nexus_game-launcher (minecraft integration)";

pub fn is_minecraft_id(id: &str) -> bool {
    id.starts_with(PRISM_PREFIX) || id.starts_with(MODRINTH_PREFIX)
}

/// Folder name -> stable game-id suffix (`26.3-Modpack` -> `26_3_modpack`).
pub fn safe_id(folder: &str) -> String {
    folder
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

pub fn now_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    crate::commands::modrinth::unix_to_iso8601(secs)
}

/// Icons go below `%APPDATA%\nexus\cache`, the only place the asset protocol
/// scope (tauri.conf.json) allows, so covers survive a restart.
pub fn icon_cache_dir() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    let dir = Path::new(&appdata).join("nexus").join("cache").join("minecraft_icons");
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

// ── Prism discovery ───────────────────────────────────────────────

pub struct Prism {
    pub root: PathBuf,
    pub exe: PathBuf,
    pub instances: PathBuf,
    pub icons: PathBuf,
}

fn prism_exe() -> Option<PathBuf> {
    // The installer registers the prismlauncher:// handler; its command line
    // names the exe wherever Prism was installed.
    if let Ok(key) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Classes\prismlauncher\shell\open\command")
    {
        if let Ok(cmd) = key.get_value::<String, _>("") {
            let exe = cmd
                .trim()
                .strip_prefix('"')
                .and_then(|s| s.split('"').next())
                .map(str::to_string)
                .unwrap_or_else(|| cmd.split_whitespace().next().unwrap_or("").to_string());
            let p = PathBuf::from(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let local = std::env::var("LOCALAPPDATA").ok()?;
    let p = Path::new(&local).join(r"Programs\PrismLauncher\prismlauncher.exe");
    p.is_file().then_some(p)
}

/// Reads `key=value` pairs of a Prism/Qt ini file (sections ignored).
pub fn read_ini(path: &Path) -> Vec<(String, String)> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with('[') || line.starts_with('#') || line.starts_with(';') {
                return None;
            }
            let (k, v) = line.split_once('=')?;
            Some((k.trim().to_string(), unquote(v.trim())))
        })
        .collect()
}

fn unquote(v: &str) -> String {
    let inner = v
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(v);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn ini_get<'a>(ini: &'a [(String, String)], key: &str) -> Option<&'a str> {
    ini.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

pub fn find_prism() -> Option<Prism> {
    let exe = prism_exe()?;
    let exe_dir = exe.parent()?.to_path_buf();
    let root = if exe_dir.join("portable.txt").is_file() {
        exe_dir
    } else {
        Path::new(&std::env::var("APPDATA").ok()?).join("PrismLauncher")
    };
    let cfg = read_ini(&root.join("prismlauncher.cfg"));
    let resolve = |key: &str, default: &str| {
        let v = ini_get(&cfg, key).filter(|v| !v.is_empty()).unwrap_or(default);
        let p = PathBuf::from(v);
        if p.is_absolute() {
            p
        } else {
            root.join(p)
        }
    };
    Some(Prism {
        instances: resolve("InstanceDir", "instances"),
        icons: resolve("IconsDir", "icons"),
        exe,
        root,
    })
}

// ── Prism instances ───────────────────────────────────────────────

pub struct PrismInstance {
    pub folder: String,
    pub dir: PathBuf,
    pub name: String,
    pub icon_key: Option<String>,
    pub play_secs: i64,
    pub last_launch_ms: i64,
    pub summary: Option<String>,
}

/// "Minecraft 26.3 · Fabric 0.17.2" from the instance's mmc-pack.json.
pub fn pack_summary(dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(dir.join("mmc-pack.json")).ok()?;
    let json: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let mut mc = None;
    let mut loader = None;
    for c in json["components"].as_array()? {
        let uid = c["uid"].as_str().unwrap_or("");
        let ver = c["version"].as_str().unwrap_or("");
        let label = match uid {
            "net.minecraft" => {
                mc = Some(ver.to_string());
                continue;
            }
            "net.fabricmc.fabric-loader" => "Fabric",
            "org.quiltmc.quilt-loader" => "Quilt",
            "net.neoforged" => "NeoForge",
            "net.minecraftforge" => "Forge",
            "com.mumfrey.liteloader" => "LiteLoader",
            _ => continue,
        };
        loader = Some(format!("{label} {ver}"));
    }
    let mc = mc?;
    Some(match loader {
        Some(l) => format!("Minecraft {mc} · {l}"),
        None => format!("Minecraft {mc} · Vanilla"),
    })
}

pub fn list_prism_instances(prism: &Prism) -> Vec<PrismInstance> {
    let Ok(entries) = fs::read_dir(&prism.instances) else {
        return Vec::new();
    };
    let mut out: Vec<PrismInstance> = entries
        .flatten()
        .filter_map(|e| {
            let dir = e.path();
            let cfg = read_ini(&dir.join("instance.cfg"));
            if cfg.is_empty() {
                return None; // not an instance (e.g. `_LAUNCHER_TEMP`, `.tmp`)
            }
            let folder = e.file_name().to_string_lossy().to_string();
            if folder.starts_with('.') || folder.starts_with('_') {
                return None;
            }
            let num = |k: &str| ini_get(&cfg, k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0).max(0);
            Some(PrismInstance {
                name: ini_get(&cfg, "name").filter(|n| !n.is_empty()).unwrap_or(&folder).to_string(),
                icon_key: ini_get(&cfg, "iconKey").filter(|k| !k.is_empty()).map(str::to_string),
                play_secs: num("totalTimePlayed"),
                last_launch_ms: num("lastLaunchTime"),
                summary: pack_summary(&dir),
                folder,
                dir,
            })
        })
        .collect();
    out.sort_by(|a, b| a.folder.cmp(&b.folder));
    out
}

/// Copies a custom Prism icon (`icons/<key>.<ext>`) into the Nexus cache.
/// Built-in keys like `default` or `grass` live inside the Prism exe: none.
fn copy_prism_icon(prism: &Prism, key: &str, game_id: &str, dest_dir: &Path) -> Option<String> {
    let entries = fs::read_dir(&prism.icons).ok()?;
    for e in entries.flatten() {
        let p = e.path();
        if p.file_stem().and_then(|s| s.to_str()) != Some(key) {
            continue;
        }
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("png").to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "svg") {
            continue;
        }
        let dest = dest_dir.join(format!("{game_id}.{ext}"));
        if fs::copy(&p, &dest).is_ok() {
            return Some(dest.to_string_lossy().to_string());
        }
    }
    None
}

pub fn find_prism_instance(game_id: &str) -> Option<(Prism, PrismInstance)> {
    let prism = find_prism()?;
    let inst = list_prism_instances(&prism)
        .into_iter()
        .find(|i| format!("{PRISM_PREFIX}{}", safe_id(&i.folder)) == game_id)?;
    Some((prism, inst))
}

/// Upserts every Prism instance as a game. Returns (synced, icons, ids).
fn sync_prism_into(conn: &Connection, now: &str) -> Result<(usize, usize, HashSet<String>), String> {
    let mut ids = HashSet::new();
    let Some(prism) = find_prism() else {
        return Ok((0, 0, ids));
    };
    let icon_dir = icon_cache_dir();
    let mut icons = 0usize;

    for inst in list_prism_instances(&prism) {
        let game_id = format!("{PRISM_PREFIX}{}", safe_id(&inst.folder));
        let cover = match (&inst.icon_key, &icon_dir) {
            (Some(key), Some(dir)) => copy_prism_icon(&prism, key, &game_id, dir),
            _ => None,
        };
        if cover.is_some() {
            icons += 1;
        }
        let last_played = (inst.last_launch_ms > 0)
            .then(|| crate::commands::modrinth::unix_to_iso8601((inst.last_launch_ms / 1000) as u64));
        let status = if inst.play_secs > 0 { "playing" } else { "backlog" };

        conn.execute(
            "INSERT INTO games (
                id, name, source, source_id, source_hint,
                folder_path, exe_path, exe_name,
                developer, publisher, description,
                custom_cover, status,
                total_play_time, last_played, is_hidden,
                added_at, updated_at
            ) VALUES (
                ?1, ?2, 'standalone', ?3, 'Prism',
                ?4, ?5, NULL,
                'Mojang', 'Prism Launcher', ?6,
                ?7, ?8,
                ?9, ?10, 0,
                ?11, ?11
            )
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                folder_path = excluded.folder_path,
                exe_path = excluded.exe_path,
                exe_name = NULL,
                description = excluded.description,
                custom_cover = COALESCE(excluded.custom_cover, games.custom_cover),
                status = CASE WHEN games.status = 'removed' THEN excluded.status ELSE games.status END,
                total_play_time = MAX(games.total_play_time, excluded.total_play_time),
                last_played = CASE
                    WHEN games.last_played IS NULL THEN excluded.last_played
                    WHEN excluded.last_played IS NULL THEN games.last_played
                    ELSE MAX(games.last_played, excluded.last_played) END,
                updated_at = excluded.updated_at",
            params![
                game_id,
                inst.name,
                format!("prism:{}", inst.folder),
                inst.dir.to_string_lossy().to_string(),
                prism.exe.to_string_lossy().to_string(),
                inst.summary.unwrap_or_else(|| "Prism-Instanz".to_string()),
                cover,
                status,
                inst.play_secs,
                last_played,
                now
            ],
        )
        .map_err(|e| e.to_string())?;
        ids.insert(game_id);
    }
    Ok((ids.len(), icons, ids))
}

/// Archives Minecraft games of one prefix that no longer exist on disk.
/// Archived, not deleted, so sessions and stats stay.
fn archive_missing(conn: &Connection, prefix: &str, seen: &HashSet<String>, now: &str) -> Result<(), String> {
    let mut stmt = conn
        .prepare("SELECT id FROM games WHERE substr(id, 1, ?1) = ?2 AND status != 'removed'")
        .map_err(|e| e.to_string())?;
    let ids: Vec<String> = stmt
        .query_map(params![prefix.len() as i64, prefix], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .flatten()
        .collect();
    for id in ids.into_iter().filter(|id| !seen.contains(id)) {
        conn.execute(
            "UPDATE games SET status = 'removed', updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MinecraftSyncResult {
    pub prism_found: bool,
    pub prism: usize,
    pub modrinth: usize,
    pub icons: usize,
}

/// Imports Prism instances and Modrinth App profiles into the library.
#[tauri::command(async)]
pub fn sync_minecraft(db: State<'_, DbState>) -> Result<MinecraftSyncResult, String> {
    let now = now_iso();
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let prism_found = find_prism().is_some();

    let (prism, prism_icons, prism_ids) = sync_prism_into(&conn, &now)?;
    if prism_found {
        archive_missing(&conn, PRISM_PREFIX, &prism_ids, &now)?;
    }

    let (modrinth, modrinth_icons, modrinth_ids, modrinth_found) =
        crate::commands::modrinth::sync_modrinth_into(&conn, &now)?;
    if modrinth_found {
        archive_missing(&conn, MODRINTH_PREFIX, &modrinth_ids, &now)?;
    }

    Ok(MinecraftSyncResult {
        prism_found,
        prism,
        modrinth,
        icons: prism_icons + modrinth_icons,
    })
}

// ── Launching and tracking ────────────────────────────────────────

/// One-shot extras for the next Prism launch (set by the instance panel).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchOptions {
    pub world: Option<String>,
    pub server: Option<String>,
}

static NEXT_LAUNCH: Mutex<Option<LaunchOptions>> = Mutex::new(None);

#[tauri::command]
pub fn set_minecraft_launch_options(options: Option<LaunchOptions>) {
    if let Ok(mut slot) = NEXT_LAUNCH.lock() {
        *slot = options;
    }
}

/// Prism arguments for one launch: instance, chosen account, world or server.
pub fn prism_launch_args(folder: &str, account: Option<&str>, opts: &LaunchOptions) -> Vec<String> {
    let mut args = vec!["--launch".to_string(), folder.to_string()];
    if let Some(a) = account.filter(|a| !a.is_empty()) {
        args.push("--profile".into());
        args.push(a.to_string());
    }
    if let Some(w) = opts.world.as_deref().filter(|w| !w.is_empty()) {
        args.push("--world".into());
        args.push(w.to_string());
    } else if let Some(sv) = opts.server.as_deref().filter(|s| !s.is_empty()) {
        args.push("--server".into());
        args.push(sv.to_string());
    }
    args
}

/// `prismlauncher -l <instance>`: Prism refreshes the account, prepares
/// Java and the loader, starts the game and closes itself again afterwards.
pub fn launch_prism_instance(game_id: &str) -> Result<(), String> {
    let (prism, inst) = find_prism_instance(game_id)
        .ok_or_else(|| "Prism-Instanz nicht gefunden. Bitte im Minecraft-Tab neu synchronisieren.".to_string())?;
    let opts = NEXT_LAUNCH.lock().ok().and_then(|mut s| s.take()).unwrap_or_default();
    let account = crate::commands::minecraft_tools::selected_account();
    Command::new(&prism.exe)
        .args(prism_launch_args(&inst.folder, account.as_deref(), &opts))
        .current_dir(prism.exe.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Prism konnte nicht gestartet werden: {e}"))
}

pub fn norm(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// `hay` contains the folder `needle` as a whole path, so `.../26.2` does not
/// match `.../26.2(1)`.
pub fn contains_dir(hay: &str, needle: &str) -> bool {
    let mut from = 0;
    while let Some(pos) = hay[from..].find(needle) {
        let end = from + pos + needle.len();
        match hay[end..].chars().next() {
            None | Some('/') | Some(';') | Some('"') | Some(' ') => return true,
            _ => from = from + pos + 1,
        }
    }
    false
}

pub struct JavaProc {
    pub pid: u32,
    pub cwd: String,
    pub cmd: Vec<String>,
}

impl JavaProc {
    /// Prism passes the folder in `-Djava.library.path` and runs the game in
    /// `<instance>/minecraft`; the Modrinth launch uses `--gameDir` and cwd.
    pub fn belongs_to(&self, folder_norm: &str) -> bool {
        contains_dir(&self.cwd, folder_norm) || self.cmd.iter().any(|a| contains_dir(a, folder_norm))
    }
}

/// All running Java processes with normalized cwd and arguments. Names are
/// read for every process, command lines only for the Java ones.
pub fn java_processes() -> Vec<JavaProc> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let pids: Vec<Pid> = sys
        .processes()
        .iter()
        .filter(|(_, p)| p.name().to_string_lossy().to_lowercase().starts_with("java"))
        .map(|(pid, _)| *pid)
        .collect();
    if pids.is_empty() {
        return Vec::new();
    }
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_cwd(UpdateKind::Always),
    );
    pids.iter()
        .filter_map(|pid| sys.process(*pid))
        .map(|p| JavaProc {
            pid: p.pid().as_u32(),
            cwd: p.cwd().map(|c| norm(&c.to_string_lossy())).unwrap_or_default(),
            cmd: p.cmd().iter().map(|a| norm(&a.to_string_lossy())).collect(),
        })
        .collect()
}

/// Whether the game of this instance folder is running.
#[tauri::command(async)]
pub fn minecraft_running(folder_path: String) -> bool {
    let needle = norm(&folder_path);
    if needle.len() < 4 {
        return false;
    }
    java_processes().iter().any(|p| p.belongs_to(&needle))
}

/// Watches for Minecraft started outside Nexus (e.g. straight from Prism)
/// and tells the frontend, which then records a session for it.
pub fn start_minecraft_watcher(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(15));
        let procs = java_processes();
        if procs.is_empty() {
            continue;
        }
        let Some(db) = app.try_state::<DbState>() else {
            continue;
        };
        let rows: Vec<(String, String)> = {
            let Ok(conn) = db.conn.lock() else { continue };
            let Ok(mut stmt) = conn.prepare(
                "SELECT id, folder_path FROM games \
                 WHERE (substr(id, 1, 6) = 'prism_' OR substr(id, 1, 9) = 'modrinth_') \
                 AND folder_path IS NOT NULL AND status != 'removed'",
            ) else {
                continue;
            };
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map(|it| it.flatten().collect())
                .unwrap_or_default();
            rows
        };
        for (id, folder) in rows {
            let n = norm(&folder);
            if procs.iter().any(|p| p.belongs_to(&n)) {
                let _ = app.emit("minecraft-detected", serde_json::json!({ "gameId": id }));
            }
        }
    });
}

/// Opens Prism's own window: for an instance its edit window (mods,
/// resource packs, shaders, worlds, settings, with Modrinth and CurseForge
/// downloads), otherwise the main window.
#[tauri::command(async)]
pub fn open_prism(game_id: Option<String>) -> Result<(), String> {
    let prism = find_prism().ok_or("Prism Launcher ist nicht installiert.")?;
    let mut cmd = Command::new(&prism.exe);
    if let Some(id) = game_id.filter(|id| id.starts_with(PRISM_PREFIX)) {
        let (_, inst) = find_prism_instance(&id).ok_or("Prism-Instanz nicht gefunden.")?;
        cmd.arg("--show").arg(inst.folder);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Prism konnte nicht gestartet werden: {e}"))
}

// ── Modpacks ──────────────────────────────────────────────────────

/// Hands a modpack to Prism's import dialog: a .mrpack/.zip file or URL, a
/// Modrinth project link, or a `curseforge://install?...` link.
pub fn prism_import(target: &str) -> Result<(), String> {
    let prism = find_prism().ok_or("Prism Launcher ist nicht installiert.")?;
    Command::new(&prism.exe)
        .arg("--import")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Prism konnte nicht gestartet werden: {e}"))
}

pub fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModpackHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub icon_url: Option<String>,
    pub downloads: i64,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
}

const LOADERS: &[&str] = &["fabric", "forge", "neoforge", "quilt"];

/// Modpack search on Modrinth (no key needed).
#[tauri::command]
pub async fn search_modrinth_modpacks(query: String) -> Result<Vec<ModpackHit>, String> {
    let facets = r#"[["project_type:modpack"]]"#;
    let index = if query.trim().is_empty() { "downloads" } else { "relevance" };
    let res: serde_json::Value = http()?
        .get(format!("{MODRINTH_API}/search"))
        .query(&[
            ("query", query.trim()),
            ("facets", facets),
            ("index", index),
            ("limit", "30"),
        ])
        .send()
        .await
        .map_err(|e| format!("Modrinth nicht erreichbar: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Modrinth-Fehler: {e}"))?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let strs = |v: &serde_json::Value| -> Vec<String> {
        v.as_array()
            .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    Ok(res["hits"]
        .as_array()
        .map(|hits| {
            hits.iter()
                .map(|h| {
                    let mut versions = strs(&h["versions"]);
                    versions.reverse(); // newest first
                    ModpackHit {
                        project_id: h["project_id"].as_str().unwrap_or_default().to_string(),
                        slug: h["slug"].as_str().unwrap_or_default().to_string(),
                        title: h["title"].as_str().unwrap_or_default().to_string(),
                        description: h["description"].as_str().unwrap_or_default().to_string(),
                        author: h["author"].as_str().unwrap_or_default().to_string(),
                        icon_url: h["icon_url"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
                        downloads: h["downloads"].as_i64().unwrap_or(0),
                        game_versions: versions.into_iter().take(4).collect(),
                        loaders: strs(&h["categories"])
                            .into_iter()
                            .filter(|c| LOADERS.contains(&c.as_str()))
                            .collect(),
                    }
                })
                .collect()
        })
        .unwrap_or_default())
}

/// URL of the newest .mrpack of a Modrinth project (id or slug).
pub async fn newest_mrpack_url(project: &str) -> Result<String, String> {
    let versions: serde_json::Value = http()?
        .get(format!("{MODRINTH_API}/project/{}/version", urlencoding::encode(project)))
        .send()
        .await
        .map_err(|e| format!("Modrinth nicht erreichbar: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Modpack nicht gefunden: {e}"))?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    // The API lists versions newest first; prefer releases over betas.
    let list = versions.as_array().ok_or("Keine Versionen gefunden.")?;
    let mrpack_of = |v: &serde_json::Value| -> Option<String> {
        let files = v["files"].as_array()?;
        files
            .iter()
            .find(|f| f["primary"].as_bool() == Some(true))
            .or_else(|| files.first())
            .and_then(|f| f["url"].as_str())
            .filter(|u| u.ends_with(".mrpack"))
            .map(str::to_string)
    };
    list.iter()
        .filter(|v| v["version_type"].as_str() == Some("release"))
        .find_map(mrpack_of)
        .or_else(|| list.iter().find_map(mrpack_of))
        .ok_or_else(|| "Dieses Modpack hat keine .mrpack-Datei.".to_string())
}

/// Imports whatever the user pasted or picked: a local .mrpack/.zip, a
/// download URL, a modrinth.com modpack page, or a curseforge:// link.
#[tauri::command]
pub async fn import_modpack(app: AppHandle, input: String) -> Result<(), String> {
    let input = input.trim().trim_matches('"').to_string();
    if input.is_empty() {
        return Err("Bitte einen Link oder eine Datei angeben.".into());
    }
    let lower = input.to_lowercase();

    // modrinth.com/modpack/<slug>[/...] -> newest .mrpack
    if let Some(rest) = lower
        .split("modrinth.com/modpack/")
        .nth(1)
        .filter(|_| lower.starts_with("https://") || lower.starts_with("modrinth.com"))
    {
        let slug: String = rest.split(['/', '?', '#']).next().unwrap_or("").to_string();
        if slug.is_empty() {
            return Err("Modrinth-Link ohne Modpack-Namen.".into());
        }
        return crate::commands::minecraft_install::install_modrinth_modpack(app, slug, None)
            .await
            .map(|_| ());
    }
    if lower.contains("curseforge.com/minecraft/") && lower.starts_with("http") {
        return Err(
            "CurseForge-Seiten kann Prism nicht direkt laden. Auf der Seite auf „Install“ klicken, das öffnet Prism automatisch."
                .into(),
        );
    }
    crate::commands::minecraft_install::ensure_prism_installed(&app).await?;
    if lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("curseforge://") {
        return prism_import(&input);
    }
    let path = Path::new(&input);
    let ok_ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "mrpack" | "zip"))
        .unwrap_or(false);
    if path.is_absolute() && path.is_file() && ok_ext {
        return prism_import(&input);
    }
    Err("Unbekanntes Format. Erlaubt sind .mrpack/.zip-Dateien, Download-Links, Modrinth-Links und curseforge://-Links.".into())
}

/// Opens a modpack site in the default browser. CurseForge's „Install“
/// buttons hand the pack to Prism through the curseforge:// handler.
#[tauri::command]
pub fn open_modpack_site(site: String) -> Result<(), String> {
    let url = match site.as_str() {
        "curseforge" => "https://www.curseforge.com/minecraft/search?class=modpacks",
        "modrinth" => "https://modrinth.com/modpacks",
        "ftb" => "https://www.feed-the-beast.com/modpacks",
        other => return Err(format!("unknown site: {other}")),
    };
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unquote_handles_qt_strings() {
        assert_eq!(unquote("\"26.3 Modpack\""), "26.3 Modpack");
        assert_eq!(unquote("a\\\\b"), "a\\b");
        assert_eq!(unquote("plain"), "plain");
    }

    #[test]
    fn safe_id_is_stable() {
        assert_eq!(safe_id("26.3-Modpack"), "26_3_modpack");
        assert_eq!(safe_id("FPS Modpack"), "fps_modpack");
    }

    #[test]
    fn contains_dir_respects_folder_boundaries() {
        let base = "c:/users/x/appdata/roaming/prismlauncher/instances/26.2";
        assert!(contains_dir(base, base));
        assert!(contains_dir(&format!("-djava.library.path={base}/natives"), base));
        assert!(!contains_dir(&format!("{base}(1)/minecraft"), base));
        assert!(contains_dir(&format!("{base}(1)/natives;{base}/natives"), base));
    }

    #[test]
    fn launch_args_add_account_and_world() {
        let opts = LaunchOptions { world: Some("Neue Welt".into()), server: Some("ignored".into()) };
        assert_eq!(
            prism_launch_args("26.3-Modpack", Some("Henner"), &opts),
            ["--launch", "26.3-Modpack", "--profile", "Henner", "--world", "Neue Welt"]
        );
        let srv = LaunchOptions { world: None, server: Some("play.example.net".into()) };
        assert_eq!(prism_launch_args("x", None, &srv), ["--launch", "x", "--server", "play.example.net"]);
    }

    /// A real process whose working directory is an instance folder is found,
    /// a sibling folder with a longer name is not.
    #[cfg(windows)]
    #[test]
    fn running_check_finds_a_real_java_process() {
        let dir = tempfile::tempdir().unwrap();
        let inst = dir.path().join("26.2");
        let game = inst.join("minecraft");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(dir.path().join("26.2(1)")).unwrap();
        let fake_java = dir.path().join("java.exe");
        let sys32 = std::env::var("SystemRoot").unwrap() + r"\System32\PING.EXE";
        fs::copy(sys32, &fake_java).unwrap();
        let mut child = Command::new(&fake_java)
            .args(["-n", "30", "127.0.0.1"])
            .current_dir(&game)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(800));
        let found = minecraft_running(inst.to_string_lossy().to_string());
        let sibling = minecraft_running(dir.path().join("26.2(1)").to_string_lossy().to_string());
        child.kill().ok();
        child.wait().ok();
        assert!(found, "java process in the instance folder not detected");
        assert!(!sibling, "sibling folder must not match");
        assert!(!minecraft_running(inst.to_string_lossy().to_string()), "process still reported after exit");
    }

    #[test]
    fn minecraft_ids() {
        assert!(is_minecraft_id("prism_26_3"));
        assert!(is_minecraft_id("modrinth_fo"));
        assert!(!is_minecraft_id("steam_123"));
    }

    #[test]
    fn pack_summary_reads_loader() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("mmc-pack.json"),
            r#"{"components":[{"uid":"net.minecraft","version":"26.3"},{"uid":"net.fabricmc.fabric-loader","version":"0.17.2"}]}"#,
        )
        .unwrap();
        assert_eq!(pack_summary(dir.path()).unwrap(), "Minecraft 26.3 · Fabric 0.17.2");
    }

    #[test]
    fn ini_skips_sections() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("instance.cfg");
        fs::write(&f, "[General]\nname=\"Mein Pack\"\ntotalTimePlayed=42\n").unwrap();
        let ini = read_ini(&f);
        assert_eq!(ini_get(&ini, "name"), Some("Mein Pack"));
        assert_eq!(ini_get(&ini, "totalTimePlayed"), Some("42"));
    }
}
