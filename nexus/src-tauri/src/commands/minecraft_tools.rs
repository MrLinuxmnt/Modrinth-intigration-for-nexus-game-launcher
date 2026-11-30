//! Per-instance tools for the Minecraft tab: worlds, servers, accounts,
//! world backups, RAM, folders and crash reports.
//!
//! Reads Prism's and Modrinth's files. The only writes into an instance are
//! the RAM keys in `instance.cfg` (the same keys Prism's own settings page
//! writes); backups go to Documents\Nexus\Minecraft-Backups.

use crate::commands::minecraft::{
    find_prism, find_prism_instance, ini_get, java_processes, norm, pack_summary, read_ini, MODRINTH_PREFIX,
    PRISM_PREFIX,
};
use serde::Serialize;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

// ── Locating an instance ──────────────────────────────────────────

pub struct Located {
    /// Prism: the instance folder; Modrinth: the profile folder.
    pub root: PathBuf,
    /// Where saves/, mods/, screenshots/ ... live.
    pub game_dir: PathBuf,
    pub is_prism: bool,
    pub folder: String,
}

fn modrinth_root() -> Option<PathBuf> {
    Some(Path::new(&std::env::var("APPDATA").ok()?).join("ModrinthApp"))
}

/// Prism uses `minecraft` for new instances and `.minecraft` for old ones.
pub fn prism_game_dir(instance: &Path) -> PathBuf {
    let dot = instance.join(".minecraft");
    if dot.is_dir() && !instance.join("minecraft").is_dir() {
        dot
    } else {
        instance.join("minecraft")
    }
}

pub fn locate(game_id: &str) -> Result<Located, String> {
    if game_id.starts_with(PRISM_PREFIX) {
        let (_, inst) = find_prism_instance(game_id).ok_or("Prism-Instanz nicht gefunden.")?;
        return Ok(Located {
            game_dir: prism_game_dir(&inst.dir),
            root: inst.dir,
            is_prism: true,
            folder: inst.folder,
        });
    }
    if let Some(rest) = game_id.strip_prefix(MODRINTH_PREFIX) {
        let profiles = modrinth_root().ok_or("APPDATA fehlt")?.join("profiles");
        for e in fs::read_dir(&profiles).map_err(|e| e.to_string())?.flatten() {
            let folder = e.file_name().to_string_lossy().to_string();
            if crate::commands::minecraft::safe_id(&folder) == rest && e.path().is_dir() {
                return Ok(Located { root: e.path(), game_dir: e.path(), is_prism: false, folder });
            }
        }
        return Err("Modrinth-Profil nicht gefunden.".into());
    }
    Err("Keine Minecraft-Instanz.".into())
}

pub fn is_running(loc: &Located) -> bool {
    let n = norm(&loc.root.to_string_lossy());
    java_processes().iter().any(|p| p.belongs_to(&n))
}

fn mtime_secs(p: &Path) -> i64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ── servers.dat (uncompressed NBT) ────────────────────────────────

struct Nbt<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Nbt<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.i..self.i.checked_add(n)?)?;
        self.i += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|s| s[0])
    }
    fn i32(&mut self) -> Option<i32> {
        self.take(4).map(|s| i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn string(&mut self) -> Option<String> {
        let len = self.take(2).map(|s| u16::from_be_bytes([s[0], s[1]]) as usize)?;
        self.take(len).map(|s| String::from_utf8_lossy(s).to_string())
    }
    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.i32()?).ok()
    }
    /// Skips a payload of `tag`; strings are returned so compounds can be read.
    fn payload(&mut self, tag: u8, depth: u8) -> Option<Option<String>> {
        if depth > 32 {
            return None;
        }
        match tag {
            1 => self.take(1).map(|_| None),
            2 => self.take(2).map(|_| None),
            3 | 5 => self.take(4).map(|_| None),
            4 | 6 => self.take(8).map(|_| None),
            7 => {
                let n = self.count()?;
                self.take(n).map(|_| None)
            }
            8 => self.string().map(Some),
            9 => {
                let inner = self.u8()?;
                let n = self.count()?;
                for _ in 0..n {
                    self.payload(inner, depth + 1)?;
                }
                Some(None)
            }
            10 => {
                self.compound(depth + 1)?;
                Some(None)
            }
            11 => {
                let n = self.count()?;
                self.take(n.checked_mul(4)?).map(|_| None)
            }
            12 => {
                let n = self.count()?;
                self.take(n.checked_mul(8)?).map(|_| None)
            }
            _ => None,
        }
    }
    /// Reads a compound, returning its direct string fields.
    fn compound(&mut self, depth: u8) -> Option<Vec<(String, String)>> {
        let mut out = Vec::new();
        loop {
            let tag = self.u8()?;
            if tag == 0 {
                return Some(out);
            }
            let name = self.string()?;
            if let Some(v) = self.payload(tag, depth)? {
                out.push((name, v));
            }
        }
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ServerEntry {
    pub name: String,
    pub ip: String,
}

/// Server list of `servers.dat`: root compound → list "servers" of compounds.
pub fn parse_servers_dat(bytes: &[u8]) -> Vec<ServerEntry> {
    let mut r = Nbt { b: bytes, i: 0 };
    let mut out = Vec::new();
    let _ = parse_servers_into(&mut r, &mut out);
    out
}

fn parse_servers_into(r: &mut Nbt<'_>, out: &mut Vec<ServerEntry>) -> Option<()> {
    {
        if r.u8()? != 10 {
            return None;
        }
        r.string()?;
        loop {
            let tag = r.u8()?;
            if tag == 0 {
                return Some(());
            }
            let name = r.string()?;
            if tag == 9 && name == "servers" {
                let inner = r.u8()?;
                let n = r.count()?;
                for _ in 0..n {
                    if inner != 10 {
                        r.payload(inner, 1)?;
                        continue;
                    }
                    let fields = r.compound(1)?;
                    let get = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
                    if let Some(ip) = get("ip").filter(|ip| !ip.is_empty()) {
                        out.push(ServerEntry { name: get("name").unwrap_or_else(|| ip.clone()), ip });
                    }
                }
            } else {
                r.payload(tag, 1)?;
            }
        }
    }
}

// ── Details ───────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldEntry {
    pub folder: String,
    pub last_played: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashEntry {
    pub file: String,
    pub time: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedPack {
    pub source: String,
    pub project_id: String,
    pub version_id: String,
    pub version_name: String,
    /// Installed by Nexus: Nexus can update it itself.
    pub by_nexus: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceDetails {
    pub is_prism: bool,
    pub summary: Option<String>,
    pub running: bool,
    pub mods: usize,
    pub mods_disabled: usize,
    pub resource_packs: usize,
    pub shader_packs: usize,
    pub screenshots: usize,
    pub worlds: Vec<WorldEntry>,
    pub servers: Vec<ServerEntry>,
    pub crashes: Vec<CrashEntry>,
    /// Instance RAM override in MB (Prism only); None = Prism's global setting.
    pub memory_mb: Option<u32>,
    pub global_memory_mb: Option<u32>,
    pub pack: Option<ManagedPack>,
}

fn count_files(dir: &Path, pred: impl Fn(&str) -> bool) -> usize {
    fs::read_dir(dir)
        .map(|it| {
            it.flatten()
                .filter(|e| pred(&e.file_name().to_string_lossy().to_lowercase()))
                .count()
        })
        .unwrap_or(0)
}

pub fn managed_pack(root: &Path) -> Option<ManagedPack> {
    if let Ok(raw) = fs::read_to_string(root.join(crate::commands::minecraft_install::NEXUS_MARKER)) {
        if let Ok(m) = serde_json::from_str::<crate::commands::minecraft_install::PackMarker>(&raw) {
            return Some(ManagedPack {
                source: "modrinth".into(),
                project_id: m.project_id,
                version_id: m.version_id,
                version_name: m.version_name,
                by_nexus: true,
            });
        }
    }
    let cfg = read_ini(&root.join("instance.cfg"));
    if ini_get(&cfg, "ManagedPack") != Some("true") {
        return None;
    }
    Some(ManagedPack {
        source: ini_get(&cfg, "ManagedPackType").unwrap_or("").to_string(),
        project_id: ini_get(&cfg, "ManagedPackID").unwrap_or("").to_string(),
        version_id: ini_get(&cfg, "ManagedPackVersionID").unwrap_or("").to_string(),
        version_name: ini_get(&cfg, "ManagedPackVersionName").unwrap_or("").to_string(),
        by_nexus: false,
    })
}

#[tauri::command(async)]
pub fn minecraft_details(game_id: String) -> Result<InstanceDetails, String> {
    let loc = locate(&game_id)?;
    let g = &loc.game_dir;

    let mut worlds: Vec<WorldEntry> = fs::read_dir(g.join("saves"))
        .map(|it| {
            it.flatten()
                .filter(|e| e.path().join("level.dat").is_file())
                .map(|e| WorldEntry {
                    folder: e.file_name().to_string_lossy().to_string(),
                    last_played: mtime_secs(&e.path().join("level.dat")),
                })
                .collect()
        })
        .unwrap_or_default();
    worlds.sort_by(|a, b| b.last_played.cmp(&a.last_played));

    let mut crashes: Vec<CrashEntry> = fs::read_dir(g.join("crash-reports"))
        .map(|it| {
            it.flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
                .map(|e| CrashEntry {
                    file: e.file_name().to_string_lossy().to_string(),
                    time: mtime_secs(&e.path()),
                })
                .collect()
        })
        .unwrap_or_default();
    crashes.sort_by(|a, b| b.time.cmp(&a.time));
    crashes.truncate(5);

    let (memory_mb, global_memory_mb) = if loc.is_prism {
        let cfg = read_ini(&loc.root.join("instance.cfg"));
        let own = (ini_get(&cfg, "OverrideMemory") == Some("true"))
            .then(|| ini_get(&cfg, "MaxMemAlloc").and_then(|v| v.parse().ok()))
            .flatten();
        let global = find_prism()
            .map(|p| read_ini(&p.root.join("prismlauncher.cfg")))
            .and_then(|c| ini_get(&c, "MaxMemAlloc").and_then(|v| v.parse().ok()));
        (own, global)
    } else {
        (None, None)
    };

    Ok(InstanceDetails {
        is_prism: loc.is_prism,
        summary: if loc.is_prism { pack_summary(&loc.root) } else { None },
        running: is_running(&loc),
        mods: count_files(&g.join("mods"), |n| n.ends_with(".jar")),
        mods_disabled: count_files(&g.join("mods"), |n| n.ends_with(".disabled")),
        resource_packs: count_files(&g.join("resourcepacks"), |n| !n.starts_with('.')),
        shader_packs: count_files(&g.join("shaderpacks"), |n| n.ends_with(".zip") || !n.contains('.')),
        screenshots: count_files(&g.join("screenshots"), |n| n.ends_with(".png")),
        worlds,
        servers: fs::read(g.join("servers.dat")).map(|b| parse_servers_dat(&b)).unwrap_or_default(),
        crashes,
        memory_mb,
        global_memory_mb,
        pack: managed_pack(&loc.root),
    })
}

// ── Accounts ──────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountEntry {
    pub name: String,
    pub active: bool,
}

/// Profile names of Prism's accounts. Tokens in accounts.json are never read
/// into anything that leaves this function.
#[tauri::command(async)]
pub fn prism_accounts() -> Vec<AccountEntry> {
    let Some(p) = find_prism() else { return Vec::new() };
    let Ok(raw) = fs::read_to_string(p.root.join("accounts.json")) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    json["accounts"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|acc| {
                    let name = acc["profile"]["name"].as_str().filter(|n| !n.is_empty())?;
                    Some(AccountEntry { name: name.to_string(), active: acc["active"].as_bool() == Some(true) })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn settings_file() -> Option<PathBuf> {
    let dir = Path::new(&std::env::var("APPDATA").ok()?).join("nexus");
    fs::create_dir_all(&dir).ok()?;
    Some(dir.join("minecraft.json"))
}

/// Account chosen in the Minecraft tab; None = Prism's default account.
pub fn selected_account() -> Option<String> {
    let raw = fs::read_to_string(settings_file()?).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    v["account"].as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

#[tauri::command(async)]
pub fn get_minecraft_account() -> Option<String> {
    selected_account()
}

#[tauri::command(async)]
pub fn set_minecraft_account(name: Option<String>) -> Result<(), String> {
    let f = settings_file().ok_or("APPDATA fehlt")?;
    let mut v: serde_json::Value = fs::read_to_string(&f)
        .ok()
        .and_then(|r| serde_json::from_str(&r).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    v["account"] = name.map(serde_json::Value::String).unwrap_or(serde_json::Value::Null);
    fs::write(&f, serde_json::to_string_pretty(&v).unwrap_or_default()).map_err(|e| e.to_string())
}

// ── instance.cfg editing ──────────────────────────────────────────

/// Sets or removes keys in a Prism ini file, keeping every other line as is.
pub fn set_ini_keys(path: &Path, keys: &[(&str, Option<String>)]) -> Result<(), String> {
    let raw = fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = raw.lines().map(str::to_string).collect();
    for (key, value) in keys {
        let prefix = format!("{key}=");
        let pos = lines.iter().position(|l| l.trim_start().starts_with(&prefix));
        match (pos, value) {
            (Some(i), Some(v)) => lines[i] = format!("{key}={v}"),
            (Some(i), None) => {
                lines.remove(i);
            }
            (None, Some(v)) => {
                let at = lines
                    .iter()
                    .position(|l| l.trim() == "[General]")
                    .map(|i| i + 1)
                    .unwrap_or(lines.len());
                if lines.is_empty() {
                    lines.push("[General]".into());
                    lines.push(format!("{key}={v}"));
                } else {
                    lines.insert(at, format!("{key}={v}"));
                }
            }
            (None, None) => {}
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    fs::write(path, out).map_err(|e| e.to_string())
}

/// RAM for one Prism instance; None goes back to Prism's global setting.
#[tauri::command(async)]
pub fn set_instance_memory(game_id: String, max_mb: Option<u32>) -> Result<(), String> {
    let loc = locate(&game_id)?;
    if !loc.is_prism {
        return Err("RAM lässt sich nur für Prism-Instanzen einstellen.".into());
    }
    let cfg = loc.root.join("instance.cfg");
    match max_mb {
        Some(mb) => {
            let mb = mb.clamp(1024, 65536);
            set_ini_keys(
                &cfg,
                &[
                    ("OverrideMemory", Some("true".into())),
                    ("MaxMemAlloc", Some(mb.to_string())),
                    ("MinMemAlloc", Some((mb / 4).max(512).to_string())),
                ],
            )
        }
        None => set_ini_keys(&cfg, &[("OverrideMemory", Some("false".into()))]),
    }
}

// ── Folders, crash reports ────────────────────────────────────────

pub fn backups_root() -> Result<PathBuf, String> {
    let docs = std::env::var("USERPROFILE").map_err(|_| "USERPROFILE fehlt")?;
    Ok(Path::new(&docs).join("Documents").join("Nexus").join("Minecraft-Backups"))
}

fn newest_crash(game_dir: &Path, since: i64) -> Option<PathBuf> {
    fs::read_dir(game_dir.join("crash-reports"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("txt"))
        .map(|p| (mtime_secs(&p), p))
        .filter(|(t, _)| *t >= since)
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

/// Opens a folder of the instance (or its newest crash report) in Explorer.
#[tauri::command(async)]
pub fn minecraft_open(game_id: String, target: String) -> Result<(), String> {
    let loc = locate(&game_id)?;
    let g = &loc.game_dir;
    let path = match target.as_str() {
        "instance" => loc.root.clone(),
        "game" => g.clone(),
        "mods" | "saves" | "screenshots" | "logs" | "resourcepacks" | "shaderpacks" | "config" | "crash-reports" => {
            let p = g.join(&target);
            fs::create_dir_all(&p).map_err(|e| e.to_string())?;
            p
        }
        "crash" => newest_crash(g, 0).ok_or("Kein Crash-Report vorhanden.")?,
        "latest-log" => {
            let p = g.join("logs").join("latest.log");
            if !p.is_file() {
                return Err("Noch kein Log vorhanden.".into());
            }
            p
        }
        "backups" => {
            let p = backups_root()?.join(&loc.folder);
            fs::create_dir_all(&p).map_err(|e| e.to_string())?;
            p
        }
        other => return Err(format!("unknown target: {other}")),
    };
    tauri_plugin_opener::open_path(path.to_string_lossy().to_string(), None::<&str>).map_err(|e| e.to_string())
}

/// Crash report written since the session started, if any (file name).
#[tauri::command(async)]
pub fn minecraft_crash_since(folder_path: String, since_iso: String) -> Option<String> {
    let since = parse_iso_secs(&since_iso)?.saturating_sub(5);
    let root = PathBuf::from(&folder_path);
    let game_dir = if root.join("instance.cfg").is_file() { prism_game_dir(&root) } else { root };
    newest_crash(&game_dir, since).map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string())
}

/// "2026-11-30T19:52:10.123Z" → unix seconds (UTC only, as the frontend sends).
pub fn parse_iso_secs(s: &str) -> Option<i64> {
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>());
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let time = time.trim_end_matches('Z');
    let mut t = time.split(':');
    let (hh, mm) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    let ss = t.next().and_then(|x| x.split('.').next()).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    // days from civil (Howard Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hh * 3600 + mm * 60 + ss)
}

// ── World backups ─────────────────────────────────────────────────

fn zip_dir(src: &Path, dest: &Path) -> Result<u64, String> {
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};
    let file = fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .large_file(true);
    let base = src.parent().unwrap_or(src);
    let mut stack = vec![src.to_path_buf()];
    let mut files = 0u64;
    let mut buf = Vec::new();
    while let Some(dir) = stack.pop() {
        for e in fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            let rel = p.strip_prefix(base).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if p.file_name().and_then(|n| n.to_str()) == Some("session.lock") {
                continue;
            }
            buf.clear();
            fs::File::open(&p).and_then(|mut f| f.read_to_end(&mut buf)).map_err(|e| format!("{rel}: {e}"))?;
            zip.start_file(rel, opts).map_err(|e| e.to_string())?;
            zip.write_all(&buf).map_err(|e| e.to_string())?;
            files += 1;
        }
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(files)
}

/// Zips one world to Documents\Nexus\Minecraft-Backups\<instance>\.
#[tauri::command(async)]
pub fn backup_world(game_id: String, world: String) -> Result<String, String> {
    let loc = locate(&game_id)?;
    if world.contains(['/', '\\']) || world == ".." || world.is_empty() {
        return Err("Ungültiger Weltname.".into());
    }
    let src = loc.game_dir.join("saves").join(&world);
    if !src.join("level.dat").is_file() {
        return Err("Welt nicht gefunden.".into());
    }
    if is_running(&loc) {
        return Err("Bitte erst Minecraft schließen, sonst ist die Sicherung unvollständig.".into());
    }
    let dir = backups_root()?.join(&loc.folder);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = crate::commands::minecraft::now_iso().replace([':', '-'], "").replace('T', "-");
    let dest = dir.join(format!("{world}_{}.zip", stamp.trim_end_matches('Z')));
    zip_dir(&src, &dest)?;
    Ok(dest.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nbt_string(out: &mut Vec<u8>, s: &str) {
        out.extend((s.len() as u16).to_be_bytes());
        out.extend(s.as_bytes());
    }

    #[test]
    fn parses_servers_dat() {
        let mut b = vec![10];
        nbt_string(&mut b, "");
        b.push(9);
        nbt_string(&mut b, "servers");
        b.push(10);
        b.extend(2i32.to_be_bytes());
        for (name, ip) in [("Henner Paper", "45.116.104.219:3628"), ("Lokal", "localhost")] {
            b.push(1);
            nbt_string(&mut b, "hidden");
            b.push(0);
            b.push(8);
            nbt_string(&mut b, "name");
            nbt_string(&mut b, name);
            b.push(8);
            nbt_string(&mut b, "ip");
            nbt_string(&mut b, ip);
            b.push(0);
        }
        b.push(0);
        let s = parse_servers_dat(&b);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0], ServerEntry { name: "Henner Paper".into(), ip: "45.116.104.219:3628".into() });
        assert_eq!(s[1].ip, "localhost");
        // Truncated input never panics.
        for cut in 0..b.len() {
            let _ = parse_servers_dat(&b[..cut]);
        }
    }

    #[test]
    fn ini_keys_are_replaced_and_added() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("instance.cfg");
        fs::write(&f, "[General]\nname=\"Pack, mit Komma\"\nMaxMemAlloc=4096\n").unwrap();
        set_ini_keys(&f, &[("MaxMemAlloc", Some("8192".into())), ("OverrideMemory", Some("true".into()))]).unwrap();
        let raw = fs::read_to_string(&f).unwrap();
        assert!(raw.contains("name=\"Pack, mit Komma\""));
        assert!(raw.contains("MaxMemAlloc=8192"));
        assert!(raw.contains("[General]\nOverrideMemory=true"));
    }

    #[test]
    fn iso_parse_roundtrip() {
        assert_eq!(parse_iso_secs("1970-01-01T00:00:00Z"), Some(0));
        let now = 1_796_064_025u64;
        let iso = crate::commands::modrinth::unix_to_iso8601(now);
        assert_eq!(parse_iso_secs(&iso), Some(now as i64));
        assert_eq!(parse_iso_secs("2026-11-30T19:52:10.123Z"), parse_iso_secs("2026-11-30T19:52:10Z"));
    }

    #[test]
    fn backup_zips_a_world_without_session_lock() {
        let dir = tempfile::tempdir().unwrap();
        let world = dir.path().join("Neue Welt");
        fs::create_dir_all(world.join("region")).unwrap();
        fs::write(world.join("level.dat"), b"x").unwrap();
        fs::write(world.join("session.lock"), b"x").unwrap();
        fs::write(world.join("region").join("r.0.0.mca"), vec![7u8; 5000]).unwrap();
        let dest = dir.path().join("b.zip");
        assert_eq!(zip_dir(&world, &dest).unwrap(), 2);
        let mut z = zip::ZipArchive::new(fs::File::open(&dest).unwrap()).unwrap();
        let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).collect();
        assert!(names.contains(&"Neue Welt/level.dat".to_string()));
        assert!(names.contains(&"Neue Welt/region/r.0.0.mca".to_string()));
    }
}
