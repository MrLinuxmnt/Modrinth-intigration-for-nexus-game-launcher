<div align="center">

<img src="nexus/src-tauri/icons/128x128.png" width="104" alt="Nexus logo">

# Nexus

### All your games. One place.

A fast, local-first game launcher for Windows.<br>
Steam, Epic, GOG, Ubisoft Connect, Battle.net, Xbox and your own folders, in one library.

<br>

[![Version](https://img.shields.io/badge/version-1.0.4-7500DB?style=flat-square)](https://www.nexusgamelauncher.com/changelog.html)
[![Platform](https://img.shields.io/badge/Windows-10_%7C_11-0F0F14?style=flat-square)](https://www.nexusgamelauncher.com/#download)
[![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB?style=flat-square&logo=tauri&logoColor=white)](https://tauri.app)
[![License](https://img.shields.io/badge/license-MIT-22C55E?style=flat-square)](LICENSE)
[![Discord](https://img.shields.io/badge/Discord-join-5865F2?style=flat-square&logo=discord&logoColor=white)](https://discord.gg/dh2tDGJNYD)

<br>

<a href="https://www.nexusgamelauncher.com/#download"><img src="https://img.shields.io/badge/%E2%86%93%20%20Download%20for%20Windows-7500DB?style=for-the-badge" height="44" alt="Download for Windows"></a>

<sub>Free &nbsp;·&nbsp; 12 MB &nbsp;·&nbsp; No account &nbsp;·&nbsp; Updates itself</sub>

<br>

**[Website](https://www.nexusgamelauncher.com)** &nbsp;·&nbsp;
**[What's new](https://www.nexusgamelauncher.com/changelog.html)** &nbsp;·&nbsp;
**[Discord](https://discord.gg/dh2tDGJNYD)** &nbsp;·&nbsp;
**[Report a bug](https://github.com/darrenstrydom85/nexus_game-launcher/issues)**

<br>

<img src="nexus-website/assets/img/v1/home.webp" width="100%" alt="The Nexus home dashboard: a continue-playing hero, an Up next queue, this week's play time and a random game picker">

</div>

<br>

## Minecraft tab (fork)

This fork adds a **Minecraft** tab to [Nexus](https://github.com/darrenstrydom85/nexus_game-launcher), so Nexus can be the only launcher you open. Modrinth App profiles launch directly through Java; Prism Launcher is the engine underneath for everything else (accounts, Java, mod loaders).

**Nothing to install by hand.** If Prism Launcher is missing, Nexus downloads the newest official release from GitHub, checks its SHA-256 and installs it silently; Prism then fetches the right Java on its own. Only the Microsoft sign-in happens once in Prism.

What the tab does:

1. **All instances in one place**: Prism instances and Modrinth App profiles, with icon, play time, Minecraft version and loader. Play runs `prismlauncher --launch`; no Prism window opens.
2. **One-click modpacks**: search Modrinth inside Nexus and press *Installieren*. Nexus installs the `.mrpack` itself into a new Prism instance (sha512-checked downloads, progress bar, no dialog). Links, `.mrpack`/`.zip` files and CurseForge/FTB *Install* buttons go through Prism.
3. **Modpack updates**: checks Modrinth for a newer pack version and updates in place; only the old pack files are replaced, worlds and your own mods stay.
4. **New instances**: any Minecraft release or snapshot with Vanilla, Fabric, Quilt, NeoForge or Forge (loader version from Prism's metadata).
5. **Account switcher**: pick which Prism account plays (`--profile`).
6. **Jump into a world**: worlds listed per instance, newest first; play starts straight in that world (`--world`).
7. **Join a server**: servers from the instance's `servers.dat`, one click to join (`--server`).
8. **Crash detection**: when a session ends with a new crash report, Nexus says so and opens the report on click.
9. **World backups**: one click zips a world to `Documents\Nexus\Minecraft-Backups\<instance>`.
10. **Instance settings and folders**: RAM per instance, mod/resource pack/shader counts, quick access to mods, saves, screenshots, logs, config.

**Play time is recorded reliably**: Nexus follows the Java process that belongs to the instance folder (whole-folder match, so `26.2` never matches `26.2(1)`), waits up to 20 minutes for a first modpack launch, and also records sessions started outside Nexus (straight from Prism or the Modrinth App) through a background watcher.

Also: library scans no longer archive Minecraft entries, IGDB is never asked about them, icons survive a restart, the Modrinth database is opened read-only, and the Minecraft access token is never written to disk. `Nexus.exe --hidden` starts in the tray.

GitHub Actions (`.github/workflows/windows-build.yml`) runs the tests, including one that really installs Prism on the clean runner, and builds `Nexus.exe` (artifact `nexus-windows`).

### How to Install (Windows 10 / 11)

1. Go to the **[Releases](https://github.com/MrLinuxmnt/Modrinth-intigration-for-nexus-game-launcher/releases/latest)** page and download the Nexus ZIP.
2. Close Nexus, back up your existing `Nexus.exe`, and replace it with the `Nexus.exe` from the ZIP. Your library and stats in `%APPDATA%\nexus` are kept.
3. Open **Nexus** and click the green **Minecraft** tab. Prism instances and Modrinth profiles load automatically.

> **Note on Minecraft login tokens (Modrinth App profiles):** direct launching uses the session stored by the Modrinth App. If the token has expired, start the profile once in the Modrinth App to refresh it. Prism instances refresh their login on every launch.

### Building from Source

```bash
git clone https://github.com/MrLinuxmnt/Modrinth-intigration-for-nexus-game-launcher.git
cd Modrinth-intigration-for-nexus-game-launcher/nexus
npm install
npx tauri build --no-bundle
```

The compiled executable will be at `nexus/src-tauri/target/release/Nexus.exe`. GitHub Actions builds the same `Nexus.exe` on every push (`.github/workflows/windows-build.yml`, artifact `nexus-windows`).

---

<br>

## Finds your games, wherever they live

Nexus scans your PC on first launch and keeps watching. No logins, no API keys, nothing to configure.

<div align="center">

**Steam** &nbsp;·&nbsp; **Epic Games** &nbsp;·&nbsp; **GOG** &nbsp;·&nbsp; **Ubisoft Connect** &nbsp;·&nbsp; **Battle.net** &nbsp;·&nbsp; **Xbox / Game Pass** &nbsp;·&nbsp; **Minecraft (Prism, Modrinth)** &nbsp;·&nbsp; **Your own folders**

</div>

Press **Play** and the right launcher starts in the background, while Nexus times the session.

<br>

## A closer look

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="nexus-website/assets/img/v1/library.webp" alt="Library grid with filter chips">
      <h3>One library, every launcher</h3>
      Covers, genres and critic ratings from IGDB. Filter by source, status, genre, score or mastery, or hit <kbd>Ctrl</kbd> <kbd>K</kbd> from anywhere.
    </td>
    <td width="50%" valign="top">
      <img src="nexus-website/assets/img/v1/game.webp" alt="Game page with hero art, ratings and How Long to Beat">
      <h3>Game pages that go deep</h3>
      Ratings, screenshots, similar games, Twitch, and How Long to Beat with your own progress marked on the bar.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="nexus-website/assets/img/v1/stats.webp" alt="Stats page with play activity, streaks and mastery tiers">
      <h3>Every minute, tracked</h3>
      Sessions timed across every source, compared with the last period. Daily streaks, a play heatmap and mastery tiers from Bronze to Diamond.
    </td>
    <td width="50%" valign="top">
      <img src="nexus-website/assets/img/v1/achievements.webp" alt="Achievements page with rarity and an Almost there row">
      <h3>Level up as you play</h3>
      Earn XP from every session. Native achievements with rarity, and an <i>Almost there</i> row for the ones you're close to.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="nexus-website/assets/img/v1/twitch.webp" alt="Twitch page showing live channels for owned games">
      <h3>Twitch, built in</h3>
      See who's live for the games you own, what's trending in your library, and jump into channel pages and clips.
    </td>
    <td width="50%" valign="top">
      <img src="nexus-website/assets/img/v1/wrapped.webp" alt="Wrapped story card summarising a month of play">
      <h3>Wrapped, any time</h3>
      Your month or year as a story you step through: top games, genres, when you play, milestones. Share it when you're done.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="nexus-website/assets/img/v1/pack-open.webp" alt="Pack-opening game picker flipping a card">
      <h3>Can't decide? Open a pack.</h3>
      Rip open a pack and Nexus flips over a card with your next game. Don't like it? Reroll.
    </td>
    <td width="50%" valign="top">
      <img src="nexus-website/assets/img/v1/themes-synthwave.webp" alt="Theme Studio with the Synthwave preset">
      <h3>Make it look like yours</h3>
      Theme Studio: 14 presets from Obsidian to Synthwave, any accent colour, your own fonts, text size and corner radius.
    </td>
  </tr>
</table>

<br>

## Every feature

<details>
<summary><b>Library</b> &nbsp;·&nbsp; 7</summary>
<br>

- **Auto-import** from Steam, Epic, GOG, Ubisoft Connect, Battle.net and Xbox
- **Your own folders**: watch a folder and the standalone games inside show up
- **Rich metadata**: covers, descriptions, genres and critic ratings from IGDB
- **Instant launch**: the right launcher starts in the background
- **Game pages** with ratings, How Long to Beat, screenshots, similar games and Twitch
- **Quick view**: a drawer slides in beside the library with the essentials
- **Archive**: keep track of games after they're uninstalled

</details>

<details>
<summary><b>Tracking</b> &nbsp;·&nbsp; 6</summary>
<br>

- **Play time**: accurate sessions across every source
- **Stats**: side-by-side cards, comparisons with the last period and an activity chart
- **Streaks**: a daily play streak with a heatmap of your play
- **Mastery tiers**: Bronze to Diamond for every game you put hours into
- **Achievements and XP**: native achievements, rarity and a launcher-wide level
- **Wrapped**: your month or year as a story you step through and share

</details>

<details>
<summary><b>Organise</b> &nbsp;·&nbsp; 6</summary>
<br>

- **Collections**: hand-picked shelves you can drag to reorder
- **Smart collections**: rules that keep a collection up to date for you
- **Search and filters**: <kbd>Ctrl</kbd> <kbd>K</kbd> from anywhere; filter by source, status, genre, score or mastery
- **Up next**: a play queue you can reorder
- **Notes and tags**: notes per game and colour-coded tags across the library
- **Completed shelf**: every game you've finished, in one place

</details>

<details>
<summary><b>Connect</b> &nbsp;·&nbsp; 4</summary>
<br>

- **Twitch**: who's live for your games, trending in your library, channel pages and clips
- **How Long to Beat**: time to beat and what's left, based on your own play
- **SteamGridDB**: swap covers, logos and hero art
- **Google Drive backup**: encrypted backups to your own Drive, on your schedule

</details>

<details>
<summary><b>Experience</b> &nbsp;·&nbsp; 7</summary>
<br>

- **Open a pack**: rip open a pack and flip a card to pick your next game
- **Theme Studio**: 14 presets, any accent colour, fonts, text size and corner radius
- **Retro mode**: turn the library into a DOS-era terminal, one click away
- **Now playing widget**: a small card on your desktop with a timer and a Stop button while Nexus is minimized
- **Local-first**: no account; your library lives in one SQLite file on your PC
- **Works offline**: cached art and data when you're disconnected
- **System tray**: minimise to the tray and launch games from it

</details>

<br>

## Yours, on your PC

- **No account.** Install it and go.
- **Your library is one SQLite file** in `%APPDATA%\nexus\`. Back it up, move it, delete it.
- **Backups go to your own Google Drive**, encrypted, only if you turn them on.
- **One anonymous count a day**, with no ID, only after you've answered the notice. The [counter's code](nexus/src/lib/usageCount.ts) and its [public dashboard](https://stats.nexusgamelauncher.com/) are both open.

Read the full [privacy policy](https://www.nexusgamelauncher.com/privacy.html).

<br>

## Under the hood

Small, native and fast: a Rust core on Tauri 2 and the system WebView2, with no bundled Chromium.

| Layer | Stack |
|:--|:--|
| **Desktop shell** | Tauri 2 (Rust), WebView2 |
| **Frontend** | React 19, TypeScript, Vite 7 |
| **Styling** | Tailwind CSS 4, Radix UI, Geist Sans / Mono |
| **State** | Zustand |
| **Backend** | Rust: rusqlite, reqwest, tokio, winreg, notify |
| **Updates** | Tauri updater with signed releases |
| **Tests** | Vitest + Testing Library, `cargo test` |

<br>

## Build from source

<details>
<summary><b>Prerequisites</b></summary>
<br>

- **Node.js** 20+ and npm
- **Rust**, latest stable via [rustup](https://rustup.rs)
- **[Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)** for native dependencies
- **[WebView2](https://developer.microsoft.com/en-us/microsoft-edge/webview2/)**, preinstalled on Windows 11

</details>

The app lives in [`nexus/`](nexus). Run everything from there:

```powershell
cd nexus
npm install
npm run tauri dev
```

The window opens with hot reload; the frontend is served at `http://localhost:1420`.

```powershell
npm run tauri build
```

Installers (NSIS and MSI) land in `nexus/src-tauri/target/release/bundle/`.

<details>
<summary><b>All scripts</b></summary>
<br>

| Command | What it does |
|:--|:--|
| `npm run tauri dev` | Full app: frontend + Rust, with hot reload |
| `npm run tauri build` | Production build and installers |
| `npm run dev` | Vite dev server only, no Tauri |
| `npm run build` | `tsc` + `vite build` |
| `npm run preview` | Preview the Vite production build |
| `npm run test` | Run Vitest once |
| `npm run test:watch` | Vitest in watch mode |
| `cargo test` | Rust tests, run from `nexus/src-tauri` |

</details>

<details>
<summary><b>Optional integrations</b></summary>
<br>

All optional, all set up in **Settings**.

- **IGDB** (via Twitch): metadata and ratings. *Settings → Integrations*
- **SteamGridDB**: custom covers, logos and hero art. *Settings → Integrations*
- **Twitch**: live channels, trending and clips. *Settings → Integrations*
- **Google Drive**: encrypted cloud backup and restore. *Settings → Cloud backup*

</details>

<details>
<summary><b>Repository layout</b></summary>
<br>

```
.
├── nexus/                  The desktop app
│   ├── src/                React + TypeScript frontend
│   │   ├── components/     UI components
│   │   ├── modern/         The 1.0 layout
│   │   ├── retro/          Retro mode
│   │   ├── stores/         Zustand stores
│   │   ├── hooks/          React hooks
│   │   ├── lib/            API bindings and utilities
│   │   └── __tests__/      Component and integration tests
│   └── src-tauri/          Rust backend
│       └── src/
│           ├── commands/   Tauri invoke handlers
│           ├── db/         SQLite schema and migrations
│           ├── sources/    Steam, Epic, GOG, Xbox, Battle.net, Ubisoft, folders
│           ├── metadata/   IGDB, SteamGridDB, How Long to Beat
│           ├── twitch/     Twitch OAuth and API
│           └── gdrive/     Google Drive backup
├── nexus-website/          nexusgamelauncher.com, releases and update manifest
├── nexus-stats/            Cloudflare Worker behind the anonymous usage count
└── docs/                   Maintenance notes
```

</details>

<br>

## Contributing

Bug reports, ideas and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), then:

1. Run `npm run tauri dev` from `nexus/` and make your change.
2. Run `npm run test`, and `cargo test` in `nexus/src-tauri`.
3. Open a pull request against `main`.

Questions? Come say hi on [Discord](https://discord.gg/dh2tDGJNYD).

<br>

## License

[MIT](LICENSE) © 2026 Darren Strydom

<br>

<div align="center">
<img src="nexus/src-tauri/icons/32x32.png" width="24" alt="">
<br>
<sub>Made for people who play.</sub>
</div>
