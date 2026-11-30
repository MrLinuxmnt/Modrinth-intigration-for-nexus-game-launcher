//! Modrinth App profiles as games (based on MrLinuxmnt's Modrinth integration).
//! Read-only on Modrinth's data: `app.db` is opened read-only.

use rusqlite::{params, Connection, OpenFlags};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

fn open_modrinth_db(db_file: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        db_file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

struct MrProfile {
    folder: String,
    name: String,
    icon_path: Option<String>,
    total_play_secs: i64,
    last_played_unix: i64,
}

pub fn unix_to_iso8601(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;

    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year, m, d, hh, mm, ss
    )
}

fn find_modrinth_exe() -> Option<String> {
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        for rel in [
            r"Modrinth App\Modrinth App.exe",
            r"Programs\Modrinth App\Modrinth App.exe",
        ] {
            let p = Path::new(&local_app).join(rel);
            if p.exists() {
                return Some(p.to_string_lossy().to_string());
            }
        }
    }
    for fallback in [
        r"C:\Program Files\Modrinth App\Modrinth App.exe",
        r"D:\Programme\Modrinth App\Modrinth App.exe",
    ] {
        if Path::new(fallback).exists() {
            return Some(fallback.to_string());
        }
    }
    None
}

fn read_modrinth_profiles(mr_root: &Path) -> Vec<MrProfile> {
    let mut out = Vec::new();
    let db_file = mr_root.join("app.db");
    if !db_file.exists() {
        return out;
    }

    let Ok(conn) = open_modrinth_db(&db_file) else {
        return out;
    };
    let _ = conn.busy_timeout(std::time::Duration::from_millis(500));

    let sql = "SELECT path, name, icon_path, COALESCE(submitted_time_played, 0) + COALESCE(recent_time_played, 0), COALESCE(last_played, 0) FROM instances";
    if let Ok(mut stmt) = conn.prepare(sql) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok(MrProfile {
                folder: r.get(0)?,
                name: r.get(1)?,
                icon_path: r.get(2)?,
                total_play_secs: r.get::<_, i64>(3).unwrap_or(0).max(0),
                last_played_unix: r.get::<_, i64>(4).unwrap_or(0).max(0),
            })
        }) {
            for p in rows.flatten() {
                out.push(p);
            }
        }
    }
    out
}

/// Upserts every Modrinth App profile as a game.
/// Returns (synced, icons, ids, modrinth_installed).
pub fn sync_modrinth_into(
    conn: &Connection,
    now: &str,
) -> Result<(usize, usize, HashSet<String>, bool), String> {
    let mut ids = HashSet::new();
    let Ok(appdata) = std::env::var("APPDATA") else {
        return Ok((0, 0, ids, false));
    };
    let mr_root = Path::new(&appdata).join("ModrinthApp");
    if !mr_root.join("app.db").is_file() {
        return Ok((0, 0, ids, false));
    }
    let icons_dir = crate::commands::minecraft::icon_cache_dir();
    let mr_exe = find_modrinth_exe().unwrap_or_default();
    let profiles = read_modrinth_profiles(&mr_root);

    // Clean up legacy helper collection if present so Modrinth lives purely in its own tab
    let _ = conn.execute(
        "DELETE FROM collection_games WHERE collection_id = 'collection_modrinth'",
        [],
    );
    let _ = conn.execute("DELETE FROM collections WHERE id = 'collection_modrinth'", []);

    let mut icons_copied = 0usize;

    for prof in profiles {
        let profile_dir = mr_root.join("profiles").join(&prof.folder);
        if !profile_dir.is_dir() {
            continue;
        }

        let game_id = format!("modrinth_{}", crate::commands::minecraft::safe_id(&prof.folder));
        let source_id = format!("modrinth:{}", prof.folder);

        let mut custom_cover: Option<String> = None;
        if let (Some(raw_icon), Some(icons_dir)) = (prof.icon_path.as_ref(), icons_dir.as_ref()) {
            let clean = raw_icon.trim();
            if !clean.is_empty() {
                let abs = PathBuf::from(clean);
                let rel = mr_root.join(clean.trim_start_matches(['\\', '/']));
                let src = if abs.is_file() {
                    Some(abs)
                } else if rel.is_file() {
                    Some(rel)
                } else {
                    None
                };
                if let Some(src_file) = src {
                    let ext = src_file
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("png");
                    let dest = icons_dir.join(format!("{}.{}", game_id, ext));
                    if fs::copy(&src_file, &dest).is_ok() {
                        custom_cover = Some(dest.to_string_lossy().to_string());
                        icons_copied += 1;
                    }
                }
            }
        }

        let last_played_iso: Option<String> = if prof.last_played_unix > 0 {
            Some(unix_to_iso8601(prof.last_played_unix as u64))
        } else {
            None
        };
        let status = if prof.total_play_secs > 0 {
            "playing"
        } else {
            "backlog"
        };

        conn.execute(
            "INSERT INTO games (
                id, name, source, source_id, source_hint,
                folder_path, exe_path, exe_name,
                developer, publisher, description,
                custom_cover, status,
                total_play_time, last_played, is_hidden,
                added_at, updated_at
            ) VALUES (
                ?1, ?2, 'standalone', ?3, 'Modrinth',
                ?4, ?5, NULL,
                'Mojang', 'Modrinth App', 'Modrinth-App-Profil',
                ?6, ?7,
                ?8, ?9, 0,
                ?10, ?10
            )
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                source = 'standalone',
                folder_path = excluded.folder_path,
                exe_path = excluded.exe_path,
                exe_name = NULL,
                custom_cover = COALESCE(excluded.custom_cover, games.custom_cover),
                status = CASE WHEN games.status = 'removed' THEN excluded.status ELSE games.status END,
                total_play_time = MAX(games.total_play_time, excluded.total_play_time),
                last_played = COALESCE(excluded.last_played, games.last_played),
                updated_at = excluded.updated_at",
            params![
                game_id,
                prof.name,
                source_id,
                profile_dir.to_string_lossy().to_string(),
                mr_exe,
                custom_cover,
                status,
                prof.total_play_secs,
                last_played_iso,
                now
            ],
        )
        .map_err(|e| e.to_string())?;

        ids.insert(game_id);
    }

    Ok((ids.len(), icons_copied, ids, true))
}

fn rule_allows_windows(rules: Option<&serde_json::Value>) -> bool {
    let Some(arr) = rules.and_then(|v| v.as_array()) else {
        return true;
    };
    if arr.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in arr {
        // Skip feature-gated rules (e.g., is_demo_user, has_custom_resolution, is_quick_play_*)
        if rule.get("features").is_some() {
            continue;
        }
        let action = rule["action"].as_str().unwrap_or("allow");
        let os_match = match rule.get("os") {
            None => true,
            Some(os) => {
                let name_ok = os
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(|n| n.eq_ignore_ascii_case("windows"))
                    .unwrap_or(true);
                let arch_ok = os
                    .get("arch")
                    .and_then(|v| v.as_str())
                    .map(|a| a.eq_ignore_ascii_case("x86_64") || a.eq_ignore_ascii_case("amd64") || a.eq_ignore_ascii_case("x64"))
                    .unwrap_or(true);
                name_ok && arch_ok
            }
        };
        if os_match {
            allowed = action == "allow";
        }
    }
    allowed
}

fn maven_coord_to_rel_path(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    if parts.len() >= 4 {
        let classifier = parts[3];
        Some(format!(
            "{}/{}/{}/{}-{}-{}.jar",
            group, artifact, version, artifact, version, classifier
        ))
    } else {
        Some(format!(
            "{}/{}/{}/{}-{}.jar",
            group, artifact, version, artifact, version
        ))
    }
}

fn substitute_vars(input: &str, vars: &std::collections::HashMap<&str, String>) -> String {
    let mut s = input.to_string();
    for (k, v) in vars {
        s = s.replace(k, v);
    }
    s
}

fn collect_args(
    arr: &[serde_json::Value],
    vars: &std::collections::HashMap<&str, String>,
    out: &mut Vec<String>,
) {
    for item in arr {
        if let Some(s) = item.as_str() {
            out.push(substitute_vars(s, vars));
        } else if let Some(obj) = item.as_object() {
            if !rule_allows_windows(obj.get("rules")) {
                continue;
            }
            if let Some(val) = obj.get("value") {
                if let Some(s) = val.as_str() {
                    out.push(substitute_vars(s, vars));
                } else if let Some(list) = val.as_array() {
                    for el in list {
                        if let Some(s) = el.as_str() {
                            out.push(substitute_vars(s, vars));
                        }
                    }
                }
            }
        }
    }
}

fn escape_java_argfile_token(tok: &str) -> String {
    let escaped = tok.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", escaped)
}

/// Launches a Modrinth Minecraft instance directly via its configured Java runtime,
/// merged version JSON, libraries, natives, and active Modrinth Minecraft account.
pub fn launch_modrinth_instance(game_id: &str) -> Result<u32, String> {
    let appdata = std::env::var("APPDATA").map_err(|_| "APPDATA nicht gesetzt".to_string())?;
    let mr_root = Path::new(&appdata).join("ModrinthApp");
    let db_file = mr_root.join("app.db");
    if !db_file.exists() {
        return Err("Modrinth app.db nicht gefunden.".to_string());
    }

    let conn = open_modrinth_db(&db_file)
    .map_err(|e| format!("Modrinth app.db konnte nicht geöffnet werden: {}", e))?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(800));

    // 1. Find the matching instance in Modrinth's `instances` table
    let mut stmt = conn
        .prepare("SELECT id, path, name FROM instances")
        .map_err(|e| format!("DB-Fehler (instances): {}", e))?;

    let mut matched_inst: Option<(String, String, String)> = None;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    for (inst_id, folder, name) in rows.flatten() {
        if format!("modrinth_{}", crate::commands::minecraft::safe_id(&folder)) == game_id {
            matched_inst = Some((inst_id, folder, name));
            break;
        }
    }

    let (inst_id, folder, _inst_name) =
        matched_inst.ok_or_else(|| format!("Modrinth-Instanz '{}' nicht gefunden.", game_id))?;
    let profile_dir = mr_root.join("profiles").join(&folder);
    if !profile_dir.is_dir() {
        return Err(format!(
            "Profil-Ordner nicht gefunden: {}",
            profile_dir.display()
        ));
    }

    // 2. Determine game_version, loader, loader_version from `instance_content_sets`
    let (mc_ver, loader, loader_ver): (String, String, Option<String>) = conn
        .query_row(
            "SELECT game_version, loader, loader_version FROM instance_content_sets WHERE instance_id = ?1 ORDER BY modified DESC LIMIT 1",
            params![inst_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| "Konnte Minecraft-Version der Instanz nicht auslesen. Bitte starte das Profil einmal kurz in Modrinth.".to_string())?;

    // 3. Locate the merged version folder in `meta/versions/`
    let versions_root = mr_root.join("meta").join("versions");
    let mut candidate_dirs = Vec::new();
    if let Some(ref lv) = loader_ver {
        if !lv.is_empty() && loader != "vanilla" {
            candidate_dirs.push(format!("{}-{}", mc_ver, lv));
            candidate_dirs.push(format!("{}-{}-{}", mc_ver, mc_ver, lv));
        }
    }
    candidate_dirs.push(mc_ver.clone());

    let mut chosen_ver_name: Option<String> = None;
    for cand in &candidate_dirs {
        let json_p = versions_root.join(cand).join(format!("{}.json", cand));
        if json_p.is_file() {
            chosen_ver_name = Some(cand.clone());
            break;
        }
    }
    // Fallback: prefix match in meta/versions
    if chosen_ver_name.is_none() {
        if let Ok(entries) = fs::read_dir(&versions_root) {
            for e in entries.flatten() {
                let fname = e.file_name().to_string_lossy().to_string();
                if fname.starts_with(&mc_ver) && e.path().join(format!("{}.json", fname)).is_file() {
                    chosen_ver_name = Some(fname);
                    break;
                }
            }
        }
    }

    let ver_name = chosen_ver_name.ok_or_else(|| {
        format!(
            "Version-Daten für {} ({}) fehlen im Modrinth-Cache. Bitte einmal kurz in der Modrinth App starten.",
            mc_ver, loader
        )
    })?;

    let ver_dir = versions_root.join(&ver_name);
    let ver_json_path = ver_dir.join(format!("{}.json", ver_name));
    let ver_jar_path = ver_dir.join(format!("{}.jar", ver_name));
    let ver_raw = fs::read_to_string(&ver_json_path)
        .map_err(|e| format!("Konnte {} nicht lesen: {}", ver_json_path.display(), e))?;
    let ver_json: serde_json::Value = serde_json::from_str(&ver_raw)
        .map_err(|e| format!("Ungültige Version-JSON: {}", e))?;

    let main_class = ver_json["mainClass"]
        .as_str()
        .ok_or("mainClass fehlt in Version-JSON")?
        .to_string();
    let assets_index = ver_json["assets"]
        .as_str()
        .or_else(|| ver_json["assetIndex"]["id"].as_str())
        .unwrap_or("legacy")
        .to_string();
    let required_java = ver_json["javaVersion"]["majorVersion"]
        .as_i64()
        .unwrap_or(21);

    // 4. Read active Minecraft account from Modrinth's `minecraft_users` table
    let (uuid, username, access_token): (String, String, String) = conn
        .query_row(
            "SELECT uuid, username, access_token FROM minecraft_users ORDER BY active DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| "Kein aktiver Minecraft-Account in Modrinth gefunden. Bitte in der Modrinth App einloggen.".to_string())?;

    // 5. Find matching Java executable from `java_versions`
    let java_path: String = conn
        .query_row(
            "SELECT path FROM java_versions WHERE major_version = ?1 LIMIT 1",
            params![required_java],
            |r| r.get(0),
        )
        .or_else(|_| {
            conn.query_row(
                "SELECT path FROM java_versions WHERE major_version >= ?1 ORDER BY major_version ASC LIMIT 1",
                params![required_java],
                |r| r.get(0),
            )
        })
        .or_else(|_| {
            conn.query_row(
                "SELECT path FROM java_versions ORDER BY major_version DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
        })
        .map_err(|_| format!("Keine passende Java {}-Installation in Modrinth gefunden.", required_java))?;

    // Prefer javaw.exe so no console window flashes
    let javaw_candidate = java_path.replace("java.exe", "javaw.exe");
    let final_java = if Path::new(&javaw_candidate).is_file() {
        javaw_candidate
    } else {
        java_path
    };

    // 6. Memory limit from Modrinth settings (default 4096 MB if <= 2048)
    let mem_mb: i64 = conn
        .query_row("SELECT mc_memory_max FROM settings WHERE id = 0", [], |r| r.get(0))
        .unwrap_or(4096)
        .max(2048);

    // 7. Build classpath from libraries + version jar
    let libs_root = mr_root.join("meta").join("libraries");
    let mut cp_entries: Vec<String> = Vec::new();
    let mut seen_cp = std::collections::HashSet::new();

    if let Some(libs) = ver_json["libraries"].as_array() {
        for lib in libs {
            if !rule_allows_windows(lib.get("rules")) {
                continue;
            }
            if lib.get("include_in_classpath").and_then(|v| v.as_bool()) == Some(false) {
                continue;
            }
            let rel = lib["downloads"]["artifact"]["path"]
                .as_str()
                .map(|s| s.to_string())
                .or_else(|| lib["name"].as_str().and_then(maven_coord_to_rel_path));
            if let Some(rel_path) = rel {
                let full = libs_root.join(rel_path.replace('/', "\\"));
                if full.is_file() {
                    let s = full.to_string_lossy().to_string();
                    if seen_cp.insert(s.clone()) {
                        cp_entries.push(s);
                    }
                }
            }
        }
    }
    if ver_jar_path.is_file() {
        let s = ver_jar_path.to_string_lossy().to_string();
        if seen_cp.insert(s.clone()) {
            cp_entries.push(s);
        }
    }
    let classpath = cp_entries.join(";");

    let natives_dir = mr_root.join("meta").join("natives").join(&ver_name);
    let assets_dir = mr_root.join("meta").join("assets");

    let mut vars: std::collections::HashMap<&str, String> = std::collections::HashMap::new();
    vars.insert("${auth_player_name}", username);
    vars.insert("${auth_uuid}", uuid.replace('-', ""));
    vars.insert("${auth_access_token}", access_token);
    vars.insert("${user_type}", "msa".to_string());
    vars.insert("${version_name}", ver_name.clone());
    vars.insert("${version_type}", "release".to_string());
    vars.insert("${game_directory}", profile_dir.to_string_lossy().to_string());
    vars.insert("${assets_root}", assets_dir.to_string_lossy().to_string());
    vars.insert("${assets_index_name}", assets_index);
    vars.insert("${natives_directory}", natives_dir.to_string_lossy().to_string());
    vars.insert("${library_directory}", libs_root.to_string_lossy().to_string());
    vars.insert("${classpath_separator}", ";".to_string());
    vars.insert("${classpath}", classpath.clone());
    vars.insert("${launcher_name}", "Modrinth".to_string());
    vars.insert("${launcher_version}", "0.23.5".to_string());
    vars.insert("${clientid}", String::new());
    vars.insert("${auth_xuid}", "0".to_string());
    vars.insert("${user_properties}", "{}".to_string());

    let mut jvm_args: Vec<String> = vec![format!("-Xmx{}M", mem_mb)];
    if let Some(arr) = ver_json["arguments"]["jvm"].as_array() {
        collect_args(arr, &vars, &mut jvm_args);
        // Ensure `-cp <classpath>` is present (some JSONs end with `-cp` without `${classpath}`)
        if jvm_args.last().map(|s| s == "-cp").unwrap_or(false) {
            jvm_args.push(classpath.clone());
        } else if !jvm_args.iter().any(|a| a == "-cp" || a == "-classpath") {
            jvm_args.push("-cp".to_string());
            jvm_args.push(classpath.clone());
        }
    } else {
        jvm_args.push(format!("-Djava.library.path={}", natives_dir.display()));
        jvm_args.push("-cp".to_string());
        jvm_args.push(classpath.clone());
    }

    let mut game_args: Vec<String> = Vec::new();
    if let Some(arr) = ver_json["arguments"]["game"].as_array() {
        collect_args(arr, &vars, &mut game_args);
    } else if let Some(legacy) = ver_json["minecraftArguments"].as_str() {
        for tok in legacy.split_whitespace() {
            game_args.push(substitute_vars(tok, &vars));
        }
    }

    // Java 9+ reads the long JVM part (classpath!) from an @argfile so huge
    // modpacks never exceed Windows' 32 KB command-line limit. Main class and
    // game arguments stay on the command line: the argfile is left on disk,
    // so the Minecraft access token must never be written into it.
    let mut cmd = std::process::Command::new(&final_java);
    cmd.current_dir(&profile_dir);

    if required_java >= 9 {
        let argfile_path = profile_dir.join(".nexus_launch.args");
        let content: String = jvm_args
            .iter()
            .map(|a| escape_java_argfile_token(a))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&argfile_path, content)
            .map_err(|e| format!("Konnte Java-Argfile nicht schreiben: {}", e))?;
        cmd.arg(format!("@{}", argfile_path.display()));
    } else {
        cmd.args(&jvm_args);
    }
    cmd.arg(&main_class);
    cmd.args(&game_args);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x00000008;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Java-Start fehlgeschlagen ({}): {}", final_java, e))?;

    Ok(child.id())
}
