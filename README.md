# Live Leonida Weather

![Live Leonida Weather: real-world weather in GTA VI](docs/cover.png)

*Français : [README.fr.md](README.fr.md)*

Real-world weather in GTA VI. The mod asks [Open-Meteo](https://open-meteo.com/) what the
weather is like in a real city, Miami by default, and makes the game show the same: sun,
clouds, fog, rain or a thunderstorm, with a smooth change from one to the next.

It is a plugin for **VISE (VI Script Extender)**, written in Rust, with a page of settings
in the **Kerosene** menu when Kerosene is installed. It is for the offline story mode only.

> **Status: 0.1.0, a first version.** It was made and played on one setup: GTA VI's Xbox
> Series build 1.0.2.1 under Vodka Continued, with ViceHook 0.33.0 as the VISE host and
> Kerosene 0.15.0. There the weather follows the city, rain comes and goes, and the menu
> page works. It has not run under VISE itself or under another port yet:
> [What is not verified yet](#what-is-not-verified-yet) says what is still open. If you try
> it elsewhere, tell us how it goes.

**In the game, the same place twice**

| Sunny in the real city | A thunderstorm in the real city |
|---|---|
| ![The game under a clear sky](docs/sunny.jpg) | ![The same place under a thunderstorm](docs/thunderstorm.jpg) |

## What it does

- Fetches the current weather every 15 minutes, on a thread of its own. The game never
  waits for the network.
- Changes the game's weather only when the real one changed, over 45 seconds. The weather
  then stays until the next change: the game's own weather cycle waits.
- Follows the real wind speed.
- Leaves the weather alone during a story mission and puts it back when the mission ends.
- Shows a short message when the weather changes.
- Optionally sets the game clock to the city's local time.
- With Kerosene, every setting is in the menu and takes effect at once, without a reload.
- Offline, or when Open-Meteo doesn't answer, nothing happens: the last weather stays and
  one line goes to the log.

## Install

1. You need a VISE host that loads `.asi` plugins. The mod was made with ViceHook 0.33.0,
   which runs VISE plugins (0.13.0 or newer does). It speaks VISE's own plugin ABI, so VISE
   itself should load it too, but that has not been tried.
2. For the settings page in the game: [Kerosene](https://github.com/ACDevkit/Kerosene)
   0.10.0 or newer. Without it the mod works the same and is set in its file.
3. Download `LiveLeonidaWeather-0.1.0.zip` from the
   [latest release](https://github.com/vv7r/live-leonida-weather/releases/latest), unpack it and copy `LiveLeonidaWeather.asi`
   into the mods folder, beside the host's own files (and beside `Kerosene.asi`, for the
   page).
4. Start the game. At its first load the mod writes two files beside the `.asi`:
   `live_leonida_weather.toml` (the settings) and `live_leonida_weather.log`.

To be sure the file is the author's, see [Checking what you download](#checking-what-you-download).

**To update**, replace the `.asi`. Your settings file stays.

**To remove it**, switch **Enabled** off in the menu first (or set `enabled = false` and
reload), so that the game gets its own weather back, then delete the three files.

## Settings

There are two ways to change them, and both end in the same file.

### In the Kerosene menu

With [Kerosene](https://github.com/ACDevkit/Kerosene) 0.10.0 or newer in the same folder,
open its menu (F4) and go to **Addons > Live Leonida Weather**:

| Row | |
|---|---|
| Weather, Status | The last report for the city, and what the mod is doing now |
| Enabled | The mod's main switch |
| City | Type a city's name: it is looked up and followed from then on |
| Update Every, Change Time | How often the weather is fetched, how long a change of weather takes |
| Wind, Clock | Follow the real wind speed; set the clock to the city's time. Both are marked EXP: not yet checked in the game |
| Pause During Missions, Notifications | As their names say |
| Update Now, Apply Again | Fetch the weather now; set the game's weather again |
| Weather Types | A page with the game's weather type for each kind of weather |

A change takes effect at once and is written to `live_leonida_weather.toml` a second
later. The file is then written anew from the settings, so comments of your own in it are
lost. Kerosene's **Turn Everything Off** switches the mod off, and switching the addon off
in Kerosene's *Addon Settings* keeps the mod quiet until it is switched on again.

Coordinates can only be given in the file: a city typed in the menu is always looked up
by its name.

The page and the mod's messages are in English or in French. They follow the language
Kerosene's menu is set to; `language` in the file (`"en"`, `"fr"`) forces one. Kerosene
itself only translates an addon's text that is word for word one of its own, so the mod
brings its translations with it. With another language, the page is in English. A change
of language shows after the plugins are reloaded.

### In the file

Edit `live_leonida_weather.toml`, then reload the plugins or restart the game.

| Key | Default | What it does |
|---|---|---|
| `enabled` | `true` | `false`: the plugin loads but does nothing and asks for nothing, until it is switched on in the menu or the file |
| `city` | `"Miami"` | The city's name, shown in messages. Looked up by name when the two coordinates are removed |
| `latitude`, `longitude` | `25.7617`, `-80.1918` | Used as they are when both are in the file |
| `poll_interval_minutes` | `15` | How often the weather is fetched. 5 at least |
| `transition_seconds` | `45` | How long a change of weather takes. 0 changes it at once |
| `sync_wind` | `true` | Follow the real wind speed |
| `sync_time` | `false` | Set the game clock to the city's local time, once a second. Sleeping in the game then no longer passes the time: the clock is put back as soon as you wake |
| `pause_during_missions` | `true` | Leave the weather to the game during a story mission |
| `show_notifications` | `true` | A short message when the weather changes |
| `language` | `"auto"` | The language of the menu page and of the messages: `"auto"` (Kerosene's, when the mod has it), `"en"` or `"fr"` |

**To follow another city**, change `city` and delete the `latitude` and `longitude` lines:

```toml
city = "Key West"
```

The mod then asks Open-Meteo's geocoding API for the city's coordinates. A city it doesn't
know falls back to Miami, with a line in the log.

A file with a mistake in it is not overwritten: the mod uses the defaults and the log says
what is wrong. A value out of range is corrected and the log says so.

#### Weather types

Open-Meteo reports a WMO weather code. The mod turns it into one of nine kinds of weather,
and each kind into a weather type of the game:

| WMO code | Kind | Game weather type |
|---|---|---|
| 0 | Sunny | `am_sunny` |
| 1 | Clear | `am_clear` |
| 2 | Partly cloudy | `am_scattered_clouds` |
| 3 | Overcast | `am_overcast` |
| 45, 48 | Fog | `am_fog` |
| 51 to 57 | Drizzle | `am_drizzle` |
| 61 to 63, 66 | Rain | `am_rain` |
| 65, 67, 80 to 82 | Heavy rain | `am_heavyrain` |
| 95 to 99 | Thunderstorm | `am_thunder_storm` |
| 71 to 77, 85, 86 (snow) | Overcast | `am_overcast` |
| anything else | Clear | `am_clear` |

If the game doesn't show one of them, give that kind another weather type in the
`[weather_names]` section of the settings file:

```toml
[weather_names]
rain = "am_shower"
```

## Checking what you download

A plugin runs inside your game, so it is worth a minute to check where it comes from.

- **The code.** Every commit and every release tag of this repository is signed with the
  author's key. GitHub marks them **Verified**, and the main branch refuses a commit that
  is not signed: nobody can slip one in under the author's name.
- **The zip.** `SHA256SUMS.txt`, beside the zip on the release page, has its SHA-256.
  Compare it with what your PC computes:

  ```
  certutil -hashfile LiveLeonidaWeather-0.1.0.zip SHA256
  ```

- **The signature.** `SHA256SUMS.txt.sig` is that file signed with the same key, whose
  public half is [`allowed_signers`](allowed_signers) in this repository. With the three
  files in one folder, in a Command Prompt (`cmd`, not PowerShell):

  ```
  ssh-keygen -Y verify -f allowed_signers -I 68351371+vv7r@users.noreply.github.com -n file -s SHA256SUMS.txt.sig < SHA256SUMS.txt
  ```

  It answers `Good "file" signature`. `ssh-keygen` comes with Windows 10 and newer.

Only download the mod from this repository's release page.

## What it sends over the network

Only what is needed to ask for the weather, over HTTPS, to Open-Meteo:

- `https://api.open-meteo.com/v1/forecast` with the latitude and longitude from the
  settings file;
- `https://geocoding-api.open-meteo.com/v1/search` with the city's name, only when the
  file has no coordinates.

Nothing about you, your PC or your game is sent. As with any web request, Open-Meteo sees
the IP address it comes from. No API key is needed. While the mod is switched off no
request is made, and the weather is never asked for more than once in ten seconds (a city's
lookup and its weather count as one).

## Build

You need Rust 1.77 or newer with the `x86_64-pc-windows-msvc` target, and the MSVC build
tools it links with.

```
build.cmd
```

runs the tests, builds the release DLL and copies it to `dist\LiveLeonidaWeather.asi`. It
also keeps the paths of your PC out of the file (the compiler would write your user folder
into it). `package.ps1` then makes the release zip and its `SHA256SUMS.txt`.
By hand:

```
cargo test
cargo build --release
copy target\release\live_leonida_weather.dll dist\LiveLeonidaWeather.asi
```

The C runtime is linked statically (`.cargo/config.toml`), so the `.asi` needs no Visual
C++ redistributable.

On Linux, `cargo build --release` gives `liblive_leonida_weather.so`. Nothing in the code
is tied to Windows but finding the plugin's own folder: there the settings and the log go
beside the game's executable. It has not been run under a Linux VISE host.

## Tests

`cargo test` needs no game and no network. It covers the Open-Meteo JSON, every group of
WMO codes, the settings file (written, read back, corrected, broken, saved again), the
background thread (paused, resumed, sent to another city), the mission pause with a mock
game bridge, the layout of every ABI struct against the C headers, a whole load, tick and
unload against a host table made for the test, and the menu page used row by row against a
Kerosene made for the test.

`test\run_host_sim.cmd` goes one step further: it compiles a small VISE host and Kerosene in
C against the real `vise.h` and `kerosene_addon.h`, loads the built `.asi` into it, prints
every native the plugin calls, and uses the menu page as a player would. It needs `gcc`
and a network, as the plugin then asks Open-Meteo for real. The two headers are in
`third_party/`.

## How it is made

| File | What is in it |
|---|---|
| `src/lib.rs` | `vise_plugin_init`, `vise_plugin_shutdown`, the tick, the log file |
| `src/vise_abi.rs` | The VISE C ABI (`vise.h`, ABI 1.8) in Rust, and a checked copy of the host table |
| `src/bridge.rs` | The `GameBridge` trait: every call into the game. `ViseBridge` is the real one, `MockGameBridge` the one for tests |
| `src/kerosene.rs` | The page in the Kerosene menu: Kerosene's addon interface (`kerosene_addon.h`) in Rust, and the rows |
| `src/i18n.rs` | The texts of the page and of the messages, in English and French, and how the language is found |
| `src/config.rs` | The settings file |
| `src/weather_api.rs` | The Open-Meteo client and its background thread |
| `src/mapper.rs` | WMO codes to weather, wind, the weather name hash |
| `src/sync.rs` | When to change what: throttle, changes, mission pause |

Three rules hold everywhere:

- **No network on the game's threads.** The tick only reads the last report from a shared
  `Arc<Mutex<Option<WeatherSnapshot>>>`.
- **Nothing takes the game down.** No `unwrap` outside tests, every function the host calls
  catches panics, and every failure ends as a line in the log.
- **Nothing about the game is guessed.** The two interfaces are transcribed from the VISE
  and Kerosene headers.
  Natives are asked for by name through the host (`resolve_native_name`), never by a
  hard-coded id, and a name the host doesn't know switches that one feature off.

## What is not verified yet

The weather calls were tried in the game on 2026-12-30 (ViceHook 0.33.0, Kerosene 0.15.0,
game build 1.0.2.1): the timed change, the nine weather type names, and handing the
weather back all work as the mod uses them, and the mod was seen following a city with a
thunderstorm, then a sunny one. One thing found there: the game ignores a change of 0
seconds, so "at once" is 0.2 s. What is still not checked:

- **The menu page** loads in Kerosene 0.15.0 and was used there by a player. Its rows have
  not been checked one by one.
- **The language** is read from the `language` line of `Kerosene\settings.ini`, which
  Kerosene's addon guide does not promise. If a later Kerosene keeps it elsewhere, the page
  is in English until `language` is set in the mod's file.
- **Wind speed.** The game takes the value and gives it back, but what it changes on
  screen, and that its unit is metres a second, were not checked. It is capped at 12.
  `sync_wind = false` leaves it out.
- **Wind direction is not applied.** No native for it is known. The one first listed as
  `SET_WIND_DIRECTION` turned out to set how wet the ground is, so the mod doesn't call it.
- **Missions.** The pause listens to the host's `mission_started` and `mission_ended`
  events, which ViceHook raises on game build 1.0.2.1. On a host without them the weather
  is never paused, and a mission already running when the mod loads isn't seen. While the
  mod listens, ViceHook looks for missions every few seconds, which can show as a short
  hitch: `pause_during_missions = false` stops that.
- **Unloading.** Switched off (the Enabled row, Turn Everything Off, the addon switched off
  in Kerosene), the mod gives the weather back to the game's own cycle, which takes about a
  minute. Removed or reloaded while it is on, it cannot: the weather it set then stays, as
  the game's cycle waits behind a weather a script set. Switch it off before removing it.
- **Notifications** are drawn with the host's overlay (ABI 1.4). On a host without it they
  go to the host's log.

## Credits

- Weather data by [Open-Meteo](https://open-meteo.com/), under
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Their free API is for
  non-commercial use.
- The plugin ABI is VISE's `vise.h`, MIT, Copyright (c) 2026 letilav0.
- The menu page speaks Kerosene's addon interface, `kerosene_addon.h`, MIT, Copyright (c)
  2026 ACDevkit and the Kerosene contributors.
- Native names and their use come from the [ViceHook](https://github.com/0x000NULL/vicehook)
  SDK and documentation; the weather type names also from
  [Kerosene](https://github.com/ACDevkit/Kerosene)'s weather page.

`THIRD_PARTY.md` has the notices in full, with the Rust crates built into the `.asi`.

## Licence

MIT. See `LICENSE`.

This mod is not made by, or connected with, Rockstar Games or Take-Two Interactive.
