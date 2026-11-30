//! Everything that installs something for the Minecraft tab, without manual
//! steps:
//! - Prism Launcher itself (official GitHub release, silent per-user setup),
//! - Modrinth modpacks (.mrpack) straight into a new Prism instance, with
//!   hash checks and progress, and later updates of those packs,
//! - new plain instances (Vanilla, Fabric, Quilt, Forge, NeoForge).
//!
//! New instances are built in a hidden temp folder inside Prism's instance
//! directory and renamed into place at the end, so Prism never sees a half
//! written instance. Existing instances are only touched by "update pack",
//! which replaces exactly the files a previous Nexus install wrote.

use crate::commands::minecraft::{
    find_prism, http, safe_id, Prism, MODRINTH_API, PRISM_PREFIX,
};
use crate::commands::minecraft_tools::{is_running, locate, set_ini_keys};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

pub const NEXUS_MARKER: &str = ".nexus-mrpack.json";
const PRISM_META: &str = "https://meta.prismlauncher.org/v1";
const MOJANG_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

// ── Progress ──────────────────────────────────────────────────────

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress<'a> {
    task: &'a str,
    stage: &'a str,
    done: u64,
    total: u64,
}

fn progress(app: &AppHandle, task: &str, stage: &str, done: u64, total: u64) {
    let _ = app.emit("minecraft-progress", Progress { task, stage, done, total });
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Streams a URL into a file, reporting bytes.
async fn download_to(app: &AppHandle, task: &str, stage: &str, url: &str, dest: &Path) -> Result<Vec<u8>, String> {
    let client = http_long()?;
    let res = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Download fehlgeschlagen: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Download fehlgeschlagen: {e}"))?;
    let total = res.content_length().unwrap_or(0);
    let mut file = fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut done = 0u64;
    let mut res = res;
    while let Some(chunk) = res.chunk().await.map_err(|e| format!("Download abgebrochen: {e}"))? {
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        hasher.update(&chunk);
        done += chunk.len() as u64;
        progress(app, task, stage, done, total);
    }
    Ok(hasher.finalize().to_vec())
}

fn http_long() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(crate::commands::minecraft::USER_AGENT)
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(1800))
        .build()
        .map_err(|e| e.to_string())
}

async fn get_json(url: &str) -> Result<serde_json::Value, String> {
    http()?
        .get(url)
        .send()
        .await
        .map_err(|e| format!("{url} nicht erreichbar: {e}"))?
        .error_for_status()
        .map_err(|e| format!("{url}: {e}"))?
        .json()
        .await
        .map_err(|e| e.to_string())
}

// ── Prism setup ───────────────────────────────────────────────────

/// Picks the x64 MSVC setup of a Prism release (not arm64, not portable).
pub fn pick_prism_asset(release: &serde_json::Value) -> Option<(String, String, Option<String>)> {
    release["assets"].as_array()?.iter().find_map(|a| {
        let name = a["name"].as_str()?;
        let lower = name.to_lowercase();
        let fits = lower.starts_with("prismlauncher-windows")
            && lower.contains("msvc")
            && lower.contains("setup")
            && lower.ends_with(".exe")
            && !lower.contains("arm64");
        fits.then(|| {
            (
                name.to_string(),
                a["browser_download_url"].as_str().unwrap_or_default().to_string(),
                a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(str::to_string),
            )
        })
    })
}

static SETUP_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();

/// Installs Prism Launcher if it is missing: newest official release from
/// GitHub, SHA-256 checked against the release's digest, silent setup.
pub async fn ensure_prism_installed(app: &AppHandle) -> Result<Prism, String> {
    if let Some(p) = find_prism() {
        return Ok(p);
    }
    let _guard = SETUP_LOCK.get_or_init(|| tokio::sync::Mutex::new(())).lock().await;
    if let Some(p) = find_prism() {
        return Ok(p);
    }
    progress(app, "prism", "Prism Launcher wird gesucht", 0, 0);
    let release = get_json("https://api.github.com/repos/PrismLauncher/PrismLauncher/releases/latest").await?;
    let (name, url, digest) =
        pick_prism_asset(&release).ok_or("Kein Windows-Installer im aktuellen Prism-Release gefunden.")?;
    if !url.starts_with("https://github.com/PrismLauncher/PrismLauncher/releases/download/") {
        return Err("Unerwartete Download-Adresse für Prism.".into());
    }
    let dir = std::env::temp_dir().join(format!("nexus-prism-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let setup = dir.join(&name);
    let sha = download_to(app, "prism", "Prism Launcher wird heruntergeladen", &url, &setup).await?;
    if let Some(expected) = digest {
        if !hex(&sha).eq_ignore_ascii_case(&expected) {
            let _ = fs::remove_dir_all(&dir);
            return Err("Prism-Download beschädigt (Prüfsumme passt nicht).".into());
        }
    }

    // Fresh setup only: let Prism fetch the right Java on its own.
    if let Ok(appdata) = std::env::var("APPDATA") {
        let root = Path::new(&appdata).join("PrismLauncher");
        let cfg = root.join("prismlauncher.cfg");
        if !cfg.exists() && fs::create_dir_all(&root).is_ok() {
            let _ = fs::write(&cfg, "[General]\nAutomaticJavaDownload=true\nAutomaticJavaSwitch=true\n");
        }
    }

    progress(app, "prism", "Prism Launcher wird installiert", 0, 0);
    let status = tauri::async_runtime::spawn_blocking(move || {
        std::process::Command::new(&setup).args(["/S", "/CurrentUser"]).status()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("Prism-Installer ließ sich nicht starten: {e}"))?;
    let _ = fs::remove_dir_all(&dir);
    if !status.success() {
        return Err(format!("Prism-Installer meldet Fehler ({status})."));
    }
    // The installer registers its URL handlers a moment after it exits.
    for _ in 0..20 {
        if let Some(p) = find_prism() {
            progress(app, "prism", "Prism Launcher ist bereit", 1, 1);
            return Ok(p);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err("Prism wurde installiert, aber nicht gefunden.".into())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupState {
    pub prism_installed: bool,
    pub accounts: usize,
}

#[tauri::command]
pub async fn minecraft_setup(app: AppHandle) -> Result<SetupState, String> {
    ensure_prism_installed(&app).await?;
    Ok(SetupState {
        prism_installed: true,
        accounts: crate::commands::minecraft_tools::prism_accounts().len(),
    })
}

// ── Instance files ────────────────────────────────────────────────

/// Loader key (mrpack dependency name or UI value) → Prism component uid.
pub fn loader_uid(key: &str) -> Option<&'static str> {
    Some(match key {
        "fabric-loader" | "fabric" => "net.fabricmc.fabric-loader",
        "quilt-loader" | "quilt" => "org.quiltmc.quilt-loader",
        "forge" => "net.minecraftforge",
        "neoforge" => "net.neoforged",
        _ => return None,
    })
}

/// mmc-pack.json with Minecraft and an optional loader. Prism resolves the
/// rest (LWJGL, intermediary mappings) itself on first load.
pub fn mmc_pack(mc: &str, loader: Option<(&str, &str)>) -> String {
    let mut comps = vec![serde_json::json!({
        "cachedName": "Minecraft", "important": true, "uid": "net.minecraft", "version": mc
    })];
    if let Some((uid, ver)) = loader {
        comps.push(serde_json::json!({ "uid": uid, "version": ver }));
    }
    serde_json::to_string_pretty(&serde_json::json!({ "components": comps, "formatVersion": 1 })).unwrap_or_default()
}

/// Qt ini string value: quoted, with `\` and `"` escaped.
pub fn ini_quote(v: &str) -> String {
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Windows-safe, unique instance folder name below `instances`.
pub fn instance_folder_name(instances: &Path, wanted: &str) -> String {
    let mut base: String = wanted
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    base = base.trim().trim_matches('.').trim().to_string();
    if base.is_empty() {
        base = "Instanz".into();
    }
    if base.chars().count() > 60 {
        base = base.chars().take(60).collect::<String>().trim().to_string();
    }
    let mut name = base.clone();
    let mut n = 2;
    while instances.join(&name).exists() {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

/// A relative path from a pack that stays inside the instance.
pub fn safe_rel(path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    if path.is_empty() || p.is_absolute() || path.contains(':') {
        return None;
    }
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

// ── Modrinth packs ────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct MrIndex {
    #[serde(default)]
    name: String,
    files: Vec<MrFile>,
    dependencies: std::collections::HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct MrFile {
    path: String,
    hashes: std::collections::HashMap<String, String>,
    #[serde(default)]
    env: Option<std::collections::HashMap<String, String>>,
    downloads: Vec<String>,
    #[serde(rename = "fileSize", default)]
    file_size: u64,
}

/// What Nexus installed into an instance; lets "update pack" remove exactly
/// the old pack files and nothing the player added.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackMarker {
    pub project_id: String,
    pub version_id: String,
    pub version_name: String,
    pub files: Vec<String>,
}

struct PackVersion {
    id: String,
    name: String,
    url: String,
    sha512: Option<String>,
}

async fn pack_version(project: &str, version_id: Option<&str>) -> Result<PackVersion, String> {
    let list = get_json(&format!("{MODRINTH_API}/project/{}/version", urlencoding::encode(project))).await?;
    let list = list.as_array().ok_or("Keine Versionen gefunden.")?;
    let pick = |v: &serde_json::Value| -> Option<PackVersion> {
        let files = v["files"].as_array()?;
        let f = files
            .iter()
            .find(|f| f["primary"].as_bool() == Some(true))
            .or_else(|| files.first())
            .filter(|f| f["filename"].as_str().map(|n| n.ends_with(".mrpack")).unwrap_or(false))?;
        Some(PackVersion {
            id: v["id"].as_str()?.to_string(),
            name: v["version_number"].as_str().or(v["name"].as_str()).unwrap_or("").to_string(),
            url: f["url"].as_str()?.to_string(),
            sha512: f["hashes"]["sha512"].as_str().map(str::to_string),
        })
    };
    match version_id {
        Some(id) => list.iter().filter(|v| v["id"].as_str() == Some(id)).find_map(pick),
        None => list
            .iter()
            .filter(|v| v["version_type"].as_str() == Some("release"))
            .find_map(pick)
            .or_else(|| list.iter().find_map(pick)),
    }
    .ok_or_else(|| "Keine passende .mrpack-Version gefunden.".to_string())
}

fn read_index(mrpack: &Path) -> Result<MrIndex, String> {
    let mut zip = zip::ZipArchive::new(fs::File::open(mrpack).map_err(|e| e.to_string())?)
        .map_err(|e| format!("Modpack-Datei ist kein gültiges .mrpack: {e}"))?;
    let mut raw = String::new();
    zip.by_name("modrinth.index.json")
        .map_err(|_| "modrinth.index.json fehlt im Modpack.".to_string())?
        .read_to_string(&mut raw)
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| format!("modrinth.index.json ungültig: {e}"))
}

/// Copies `overrides/` then `client-overrides/` into `game_dir`.
fn extract_overrides(mrpack: &Path, game_dir: &Path) -> Result<Vec<String>, String> {
    let mut zip = zip::ZipArchive::new(fs::File::open(mrpack).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut written = Vec::new();
    for prefix in ["overrides/", "client-overrides/"] {
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let name = entry.name().replace('\\', "/");
            let Some(rel) = name.strip_prefix(prefix) else { continue };
            if entry.is_dir() || rel.is_empty() {
                continue;
            }
            let Some(rel_path) = safe_rel(rel) else { continue };
            let dest = game_dir.join(&rel_path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out = fs::File::create(&dest).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            written.push(rel_path.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(written)
}

/// Downloads all client files of a pack into `game_dir`, sha512-checked.
async fn download_pack_files(app: &AppHandle, task: &str, index: &MrIndex, game_dir: &Path) -> Result<Vec<String>, String> {
    // Owned per-file jobs: futures that borrow the index are not `Send` for
    // every lifetime, which async Tauri commands require.
    let wanted: Vec<(String, Option<String>, Vec<String>, u64)> = index
        .files
        .iter()
        .filter(|f| f.env.as_ref().and_then(|e| e.get("client")).map(|c| c != "unsupported").unwrap_or(true))
        .map(|f| (f.path.clone(), f.hashes.get("sha512").cloned(), f.downloads.clone(), f.file_size))
        .collect();
    let total = wanted.len() as u64;
    let client = http_long()?;
    let mut done = 0u64;
    progress(app, task, "Mods werden geladen", 0, total);

    let jobs = wanted.into_iter().map(|(path, expected, downloads, file_size)| {
        let client = client.clone();
        let game_dir = game_dir.to_path_buf();
        async move {
            let rel = safe_rel(&path).ok_or_else(|| format!("Unsicherer Pfad im Modpack: {path}"))?;
            let mut last_err = String::from("keine Download-Adresse");
            for url in downloads.iter().filter(|u| u.starts_with("https://")) {
                let bytes = match client.get(url).send().await.and_then(|r| r.error_for_status()) {
                    Ok(r) => match r.bytes().await {
                        Ok(b) => b,
                        Err(e) => {
                            last_err = e.to_string();
                            continue;
                        }
                    },
                    Err(e) => {
                        last_err = e.to_string();
                        continue;
                    }
                };
                if let Some(exp) = &expected {
                    if !hex(&Sha512::digest(&bytes)).eq_ignore_ascii_case(exp) {
                        last_err = "Prüfsumme passt nicht".into();
                        continue;
                    }
                }
                if file_size > 0 && bytes.len() as u64 != file_size && expected.is_none() {
                    last_err = "Dateigröße passt nicht".into();
                    continue;
                }
                let dest = game_dir.join(&rel);
                if let Some(p) = dest.parent() {
                    fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
                return Ok::<String, String>(rel.to_string_lossy().replace('\\', "/"));
            }
            Err(format!("{path}: {last_err}"))
        }
    });

    let mut stream = futures_util::stream::iter(jobs).buffer_unordered(8);
    let mut files = Vec::new();
    while let Some(res) = stream.next().await {
        files.push(res?);
        done += 1;
        progress(app, task, "Mods werden geladen", done, total);
    }
    Ok(files)
}

fn pack_components(index: &MrIndex) -> Result<(String, Option<(&'static str, String)>), String> {
    let mc = index.dependencies.get("minecraft").cloned().ok_or("Modpack nennt keine Minecraft-Version.")?;
    let loader = index
        .dependencies
        .iter()
        .find_map(|(k, v)| loader_uid(k).map(|uid| (uid, v.clone())));
    Ok((mc, loader))
}

async fn fetch_icon(url: &str, dest: &Path) -> bool {
    let Ok(client) = http() else { return false };
    let Ok(res) = client.get(url).send().await.and_then(|r| r.error_for_status()) else {
        return false;
    };
    match res.bytes().await {
        Ok(b) if !b.is_empty() && b.len() < 5_000_000 => fs::write(dest, &b).is_ok(),
        _ => false,
    }
}

/// Installs a Modrinth modpack as a new Prism instance, no dialog needed.
/// Returns the new game id.
#[tauri::command]
pub async fn install_modrinth_modpack(app: AppHandle, project_id: String, version_id: Option<String>) -> Result<String, String> {
    let prism = ensure_prism_installed(&app).await?;
    let task = format!("pack:{project_id}");
    progress(&app, &task, "Modpack wird gesucht", 0, 0);

    let project = get_json(&format!("{MODRINTH_API}/project/{}", urlencoding::encode(&project_id))).await?;
    let title = project["title"].as_str().unwrap_or(&project_id).to_string();
    let real_id = project["id"].as_str().unwrap_or(&project_id).to_string();
    let slug = project["slug"].as_str().unwrap_or(&real_id).to_string();
    let version = pack_version(&real_id, version_id.as_deref()).await?;

    fs::create_dir_all(&prism.instances).map_err(|e| e.to_string())?;
    let tmp = prism.instances.join(format!(".nexus-install-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let result = build_pack_instance(&app, &task, &prism, &tmp, &project, &title, &real_id, &slug, &version).await;
    match result {
        Ok(folder) => {
            progress(&app, &task, "Fertig", 1, 1);
            Ok(format!("{PRISM_PREFIX}{}", safe_id(&folder)))
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp);
            progress(&app, &task, "Fehler", 0, 0);
            Err(e)
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn build_pack_instance(
    app: &AppHandle,
    task: &str,
    prism: &Prism,
    tmp: &Path,
    project: &serde_json::Value,
    title: &str,
    project_id: &str,
    slug: &str,
    version: &PackVersion,
) -> Result<String, String> {
    let mrpack = tmp.join("pack.mrpack");
    download_to(app, task, "Modpack wird heruntergeladen", &version.url, &mrpack).await?;
    if let Some(exp) = &version.sha512 {
        let mut f = fs::File::open(&mrpack).map_err(|e| e.to_string())?;
        let mut h = Sha512::new();
        std::io::copy(&mut f, &mut h).map_err(|e| e.to_string())?;
        if !hex(&h.finalize()).eq_ignore_ascii_case(exp) {
            return Err("Modpack-Download beschädigt (Prüfsumme passt nicht).".into());
        }
    }
    let index = read_index(&mrpack)?;
    let (mc, loader) = pack_components(&index)?;
    let game_dir = tmp.join("minecraft");
    fs::create_dir_all(&game_dir).map_err(|e| e.to_string())?;

    let mut files = download_pack_files(app, task, &index, &game_dir).await?;
    progress(app, task, "Einstellungen werden übernommen", 0, 0);
    files.extend(extract_overrides(&mrpack, &game_dir)?);
    fs::remove_file(&mrpack).ok();

    let icon_key = format!("nexus_{}", safe_id(slug));
    let mut icon_ok = false;
    if let Some(url) = project["icon_url"].as_str().filter(|u| u.starts_with("https://")) {
        let _ = fs::create_dir_all(&prism.icons);
        icon_ok = fetch_icon(url, &prism.icons.join(format!("{icon_key}.png"))).await;
    }

    let display = if index.name.trim().is_empty() { title.to_string() } else { index.name.clone() };
    fs::write(
        tmp.join("mmc-pack.json"),
        mmc_pack(&mc, loader.as_ref().map(|(u, v)| (*u, v.as_str()))),
    )
    .map_err(|e| e.to_string())?;
    let marker = PackMarker {
        project_id: project_id.to_string(),
        version_id: version.id.clone(),
        version_name: version.name.clone(),
        files,
    };
    fs::write(tmp.join(NEXUS_MARKER), serde_json::to_string_pretty(&marker).unwrap_or_default())
        .map_err(|e| e.to_string())?;

    let folder = instance_folder_name(&prism.instances, &display);
    let final_dir = prism.instances.join(&folder);
    fs::rename(tmp, &final_dir).map_err(|e| format!("Instanz konnte nicht angelegt werden: {e}"))?;
    // instance.cfg last: only now does Prism treat the folder as an instance.
    let cfg = format!(
        "[General]\nConfigVersion=1.2\nInstanceType=OneSix\nname={}\niconKey={}\nManagedPack=true\nManagedPackType=modrinth\nManagedPackID={}\nManagedPackName={}\nManagedPackVersionID={}\nManagedPackVersionName={}\n",
        ini_quote(&display),
        if icon_ok { icon_key.as_str() } else { "default" },
        project_id,
        ini_quote(title),
        version.id,
        ini_quote(&version.name),
    );
    fs::write(final_dir.join("instance.cfg"), cfg).map_err(|e| e.to_string())?;
    Ok(folder)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackUpdate {
    pub version_id: String,
    pub version_name: String,
}

/// Newer release of the instance's Modrinth pack, if there is one.
#[tauri::command]
pub async fn check_modpack_update(game_id: String) -> Result<Option<PackUpdate>, String> {
    let loc = locate(&game_id)?;
    let Some(pack) = crate::commands::minecraft_tools::managed_pack(&loc.root) else {
        return Ok(None);
    };
    if pack.source != "modrinth" || pack.project_id.is_empty() {
        return Ok(None);
    }
    let newest = pack_version(&pack.project_id, None).await?;
    Ok((newest.id != pack.version_id).then_some(PackUpdate { version_id: newest.id, version_name: newest.name }))
}

/// Updates a pack Nexus installed: old pack files out, new ones in, worlds
/// and the player's own mods stay. Packs installed by Prism update in Prism.
#[tauri::command]
pub async fn update_modpack(app: AppHandle, game_id: String) -> Result<String, String> {
    let loc = locate(&game_id)?;
    if !loc.is_prism {
        return Err("Nur Prism-Instanzen lassen sich hier aktualisieren.".into());
    }
    let marker_path = loc.root.join(NEXUS_MARKER);
    let marker: PackMarker = serde_json::from_str(
        &fs::read_to_string(&marker_path).map_err(|_| "Dieses Modpack wurde in Prism installiert: bitte dort aktualisieren (Mods verwalten → Modpack aktualisieren).".to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if is_running(&loc) {
        return Err("Bitte erst Minecraft schließen.".into());
    }
    let task = format!("update:{game_id}");
    let version = pack_version(&marker.project_id, None).await?;
    if version.id == marker.version_id {
        return Ok(marker.version_name);
    }

    let work = loc.root.join(format!(".nexus-update-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let mrpack = work.join("pack.mrpack");
    let staged = work.join("files");
    let res = async {
        download_to(&app, &task, "Update wird heruntergeladen", &version.url, &mrpack).await?;
        let index = read_index(&mrpack)?;
        let (mc, loader) = pack_components(&index)?;
        // Download into a staging folder first: a failed update leaves the
        // instance as it was.
        let mut files = download_pack_files(&app, &task, &index, &staged).await?;
        let game_dir = &loc.game_dir;
        let new_set: HashSet<&str> = files.iter().map(String::as_str).collect();
        for old in &marker.files {
            if !new_set.contains(old.as_str()) {
                if let Some(rel) = safe_rel(old) {
                    let _ = fs::remove_file(game_dir.join(rel));
                }
            }
        }
        for rel in &files {
            let Some(r) = safe_rel(rel) else { continue };
            let dest = game_dir.join(&r);
            if let Some(p) = dest.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::rename(staged.join(&r), &dest)
                .or_else(|_| fs::copy(staged.join(&r), &dest).map(|_| ()))
                .map_err(|e| e.to_string())?;
        }
        files.extend(extract_overrides(&mrpack, game_dir)?);
        fs::write(
            loc.root.join("mmc-pack.json"),
            mmc_pack(&mc, loader.as_ref().map(|(u, v)| (*u, v.as_str()))),
        )
        .map_err(|e| e.to_string())?;
        set_ini_keys(
            &loc.root.join("instance.cfg"),
            &[
                ("ManagedPackVersionID", Some(version.id.clone())),
                ("ManagedPackVersionName", Some(ini_quote(&version.name))),
            ],
        )?;
        let new_marker = PackMarker {
            project_id: marker.project_id.clone(),
            version_id: version.id.clone(),
            version_name: version.name.clone(),
            files,
        };
        fs::write(&marker_path, serde_json::to_string_pretty(&new_marker).unwrap_or_default()).map_err(|e| e.to_string())
    }
    .await;
    let _ = fs::remove_dir_all(&work);
    res?;
    progress(&app, &task, "Fertig", 1, 1);
    Ok(version.name)
}

// ── New instances ─────────────────────────────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McVersion {
    pub id: String,
    pub kind: String,
}

#[tauri::command]
pub async fn minecraft_versions(snapshots: bool) -> Result<Vec<McVersion>, String> {
    let m = get_json(MOJANG_MANIFEST).await?;
    Ok(m["versions"]
        .as_array()
        .map(|v| {
            v.iter()
                .filter_map(|x| {
                    let kind = x["type"].as_str()?;
                    (kind == "release" || (snapshots && kind == "snapshot"))
                        .then(|| McVersion { id: x["id"].as_str().unwrap_or_default().to_string(), kind: kind.to_string() })
                })
                .collect()
        })
        .unwrap_or_default())
}

/// Newest fitting loader version from Prism's own metadata.
pub fn pick_loader_version(index: &serde_json::Value, mc: &str, needs_mc_match: bool) -> Option<String> {
    let versions = index["versions"].as_array()?;
    let fits = |v: &&serde_json::Value| {
        !needs_mc_match
            || v["requires"]
                .as_array()
                .map(|r| r.iter().any(|q| q["uid"] == "net.minecraft" && q["equals"].as_str() == Some(mc)))
                .unwrap_or(false)
    };
    let stable = |v: &&serde_json::Value| v["type"].as_str().map(|t| t == "release").unwrap_or(true);
    versions
        .iter()
        .filter(fits)
        .find(|v| v["recommended"].as_bool() == Some(true))
        .or_else(|| versions.iter().filter(fits).find(stable))
        .or_else(|| versions.iter().find(fits))
        .and_then(|v| v["version"].as_str().map(str::to_string))
}

/// New Prism instance with Minecraft `mc_version` and an optional loader.
#[tauri::command]
pub async fn create_minecraft_instance(app: AppHandle, name: String, mc_version: String, loader: Option<String>) -> Result<String, String> {
    let prism = ensure_prism_installed(&app).await?;
    if mc_version.is_empty() || mc_version.contains(['/', '\\', '"']) {
        return Err("Ungültige Minecraft-Version.".into());
    }
    let loader = match loader.as_deref().filter(|l| !l.is_empty() && *l != "vanilla") {
        None => None,
        Some(l) => {
            let uid = loader_uid(l).ok_or("Unbekannter Mod-Loader.")?;
            let index = get_json(&format!("{PRISM_META}/{uid}/index.json")).await?;
            // Fabric/Quilt loaders work on every Minecraft version; Forge and
            // NeoForge builds belong to one.
            let per_mc = matches!(uid, "net.minecraftforge" | "net.neoforged");
            let ver = pick_loader_version(&index, &mc_version, per_mc)
                .ok_or_else(|| format!("{l} gibt es für Minecraft {mc_version} nicht."))?;
            Some((uid, ver))
        }
    };
    let display = if name.trim().is_empty() {
        match &loader {
            Some((uid, _)) => format!("{mc_version} {}", uid.rsplit('.').next().unwrap_or("")),
            None => mc_version.clone(),
        }
    } else {
        name.trim().to_string()
    };
    fs::create_dir_all(&prism.instances).map_err(|e| e.to_string())?;
    let folder = instance_folder_name(&prism.instances, &display);
    let dir = prism.instances.join(&folder);
    fs::create_dir_all(dir.join("minecraft")).map_err(|e| e.to_string())?;
    fs::write(dir.join("mmc-pack.json"), mmc_pack(&mc_version, loader.as_ref().map(|(u, v)| (*u, v.as_str()))))
        .map_err(|e| e.to_string())?;
    fs::write(
        dir.join("instance.cfg"),
        format!("[General]\nConfigVersion=1.2\nInstanceType=OneSix\nname={}\niconKey=default\n", ini_quote(&display)),
    )
    .map_err(|e| e.to_string())?;
    Ok(format!("{PRISM_PREFIX}{}", safe_id(&folder)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_rel_blocks_escapes() {
        assert_eq!(safe_rel("mods/sodium.jar"), Some(PathBuf::from("mods").join("sodium.jar")));
        assert_eq!(safe_rel("../evil.jar"), None);
        assert_eq!(safe_rel("mods/../../evil.jar"), None);
        assert_eq!(safe_rel("C:/Windows/x.dll"), None);
        assert_eq!(safe_rel("/etc/passwd"), None);
        assert_eq!(safe_rel(""), None);
    }

    #[test]
    fn folder_names_are_safe_and_unique() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(instance_folder_name(dir.path(), "Better MC: Forge?"), "Better MC_ Forge_");
        fs::create_dir(dir.path().join("Pack")).unwrap();
        assert_eq!(instance_folder_name(dir.path(), "Pack"), "Pack (2)");
        assert_eq!(instance_folder_name(dir.path(), "..."), "Instanz");
    }

    #[test]
    fn ini_quote_escapes() {
        assert_eq!(ini_quote(r#"A "B", C\D"#), r#""A \"B\", C\\D""#);
        // Round-trips through the reader used for syncing.
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("instance.cfg");
        fs::write(&f, format!("[General]\nname={}\n", ini_quote(r#"A "B", C\D"#))).unwrap();
        let ini = crate::commands::minecraft::read_ini(&f);
        assert_eq!(crate::commands::minecraft::ini_get(&ini, "name"), Some(r#"A "B", C\D"#));
    }

    #[test]
    fn mmc_pack_has_loader() {
        let v: serde_json::Value = serde_json::from_str(&mmc_pack("1.21.1", Some(("net.fabricmc.fabric-loader", "0.16.9")))).unwrap();
        assert_eq!(v["components"][0]["uid"], "net.minecraft");
        assert_eq!(v["components"][1]["version"], "0.16.9");
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("mmc-pack.json"), mmc_pack("1.21.1", Some(("net.neoforged", "21.1.77")))).unwrap();
        assert_eq!(
            crate::commands::minecraft::pack_summary(dir.path()).unwrap(),
            "Minecraft 1.21.1 · NeoForge 21.1.77"
        );
    }

    #[test]
    fn picks_prism_x64_setup() {
        let rel = serde_json::json!({"assets": [
            {"name": "PrismLauncher-Windows-MSVC-arm64-Setup-9.4.exe", "browser_download_url": "a"},
            {"name": "PrismLauncher-Windows-MSVC-Portable-9.4.zip", "browser_download_url": "b"},
            {"name": "PrismLauncher-Windows-MSVC-Setup-9.4.exe", "browser_download_url": "c", "digest": "sha256:ab"}
        ]});
        assert_eq!(pick_prism_asset(&rel), Some(("PrismLauncher-Windows-MSVC-Setup-9.4.exe".into(), "c".into(), Some("ab".into()))));
    }

    #[test]
    fn loader_versions_follow_minecraft() {
        let idx = serde_json::json!({"versions": [
            {"version": "21.4.1-beta", "type": "snapshot", "requires": [{"uid": "net.minecraft", "equals": "1.21.4"}]},
            {"version": "21.1.80", "requires": [{"uid": "net.minecraft", "equals": "1.21.1"}]},
            {"version": "21.1.77", "recommended": true, "requires": [{"uid": "net.minecraft", "equals": "1.21.1"}]}
        ]});
        assert_eq!(pick_loader_version(&idx, "1.21.1", true).as_deref(), Some("21.1.77"));
        assert_eq!(pick_loader_version(&idx, "1.20.1", true), None);
        assert_eq!(pick_loader_version(&idx, "x", false).as_deref(), Some("21.1.77"));
    }

    #[test]
    fn mrpack_overrides_are_extracted_safely() {
        use zip::write::SimpleFileOptions;
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("p.mrpack");
        let mut z = zip::ZipWriter::new(fs::File::create(&pack).unwrap());
        let o = SimpleFileOptions::default();
        z.start_file("modrinth.index.json", o).unwrap();
        z.write_all(br#"{"formatVersion":1,"game":"minecraft","name":"Test","files":[],"dependencies":{"minecraft":"1.21.1","fabric-loader":"0.16.9"}}"#).unwrap();
        z.start_file("overrides/config/a.toml", o).unwrap();
        z.write_all(b"a=1").unwrap();
        z.start_file("client-overrides/config/a.toml", o).unwrap();
        z.write_all(b"a=2").unwrap();
        z.start_file("overrides/../../evil.txt", o).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();

        let index = read_index(&pack).unwrap();
        let (mc, loader) = pack_components(&index).unwrap();
        assert_eq!(mc, "1.21.1");
        assert_eq!(loader, Some(("net.fabricmc.fabric-loader", "0.16.9".to_string())));

        let game = dir.path().join("inst").join("minecraft");
        fs::create_dir_all(&game).unwrap();
        extract_overrides(&pack, &game).unwrap();
        assert_eq!(fs::read_to_string(game.join("config/a.toml")).unwrap(), "a=2");
        assert!(!dir.path().join("evil.txt").exists());
        assert!(!dir.path().join("inst").join("evil.txt").exists());
    }

    /// Real network: installs Prism from GitHub on a machine without it.
    /// Run explicitly in CI (`--ignored`), never on a developer PC.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn ci_installs_prism_from_github() {
        if find_prism().is_some() {
            return;
        }
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let release = rt
            .block_on(get_json("https://api.github.com/repos/PrismLauncher/PrismLauncher/releases/latest"))
            .unwrap();
        let (name, url, digest) = pick_prism_asset(&release).expect("setup asset");
        let dir = tempfile::tempdir().unwrap();
        let setup = dir.path().join(&name);
        let bytes = rt.block_on(async { http_long().unwrap().get(&url).send().await.unwrap().bytes().await.unwrap() });
        fs::write(&setup, &bytes).unwrap();
        if let Some(d) = digest {
            assert!(hex(&Sha256::digest(&bytes)).eq_ignore_ascii_case(&d), "digest mismatch");
        }
        let st = std::process::Command::new(&setup).args(["/S", "/CurrentUser"]).status().unwrap();
        assert!(st.success());
        let mut found = None;
        for _ in 0..20 {
            found = find_prism();
            if found.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let p = found.expect("Prism not found after silent install");
        assert!(p.exe.is_file());
    }
}
