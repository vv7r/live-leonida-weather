# Live Leonida Weather

| | |
|---|---|
| **What it does** | Makes the game's weather follow the real weather of a city (Miami by default), from Open-Meteo |
| **Where it is in the game** | F4 > Addons > Live Leonida Weather (with Kerosene 0.10.0 or newer). The same settings are in `live_leonida_weather.toml`, beside the `.asi` |
| **Options** | Enabled. City. Update Every (15 min). Change Time (45 s). Wind. Clock. Pause During Missions. Notifications. Update Now. Apply Again. Weather Types (a page: the game's weather type for each kind of weather). Coordinates and language: in the file only. The page is in French when Kerosene is (English otherwise) |
| **Keys** | None |
| **What it changes in the game** | The weather type, when the real weather changes. The wind speed (`sync_wind`). The clock, once a second (`sync_time`, off by default). Nothing during a story mission (`pause_during_missions`) |
| **What it sends** | The coordinates (or the city's name) to Open-Meteo, over HTTPS. Nothing else |
| **Files it installs** | `LiveLeonidaWeather.asi`, in the mods folder. At its first load it writes `live_leonida_weather.toml` and `live_leonida_weather.log` beside it |
| **How to remove it** | Switch Enabled off first, so that the game gets its own weather back (the weather the mod set stays otherwise: the game's cycle waits). Then delete those three files |
| **Switching it off** | The Enabled row, Kerosene's Turn Everything Off, or `enabled = false`: it then changes nothing and asks Open-Meteo for nothing. Switching the addon off in Kerosene's Addon Settings quiets it for the session |
| **Version** | 0.1.0 |
| **Kind** | A VISE plugin in Rust (`vise_plugin_init`) that is also a Kerosene addon (`kerosene_addon_*`, id `moddev.liveleonidaweather`). Not the C++ template: the simulator (vhsim) doesn't load it |

## Functions it uses, and what was checked

Tried in the game through ViceHook's console on 2026-12-30 (VODKA, ViceHook 0.33.0, build 1.0.2.1).

| Function | Standing | What was seen, or is still taken for granted |
|---|---|---|
| `MISC::SET_WEATHER_TYPE` | tested in the game | Called as the cookbook does (`hash, true, false, true, time, false, false`). The float is the change's length in real seconds; the weather then stays; a later call replaces a change in progress. A time of 0 does nothing, so the mod never sends less than 0.2 s |
| The nine weather type names | tested in the game | Each one becomes the game's forced weather. Rain level: 0.3 drizzle, 0.75 rain and thunderstorm, 1.0 heavy rain |
| `MISC::CLEAR_WEATHER_TYPE_PERSIST` | tested in the game | Hands the weather back to the game's cycle in about a minute. Used when the mod is switched off |
| `CLOCK::SET_CLOCK_TIME` | tested in the game | Sets the time. Only used with `sync_time = true`, once a second |
| `MISC::SET_WIND_SPEED` | the value is read back | That the value is metres a second, and what it looks like. Capped at 12 |
| Events `mission_started`, `mission_ended` | the host accepts the subscription | That one arrives when a mission starts: none was played |
| Kerosene addon API 1.1 (`menu_create`, `add_*`, `item_set_*`, `subscribe`) | loads in Kerosene 0.15.0 | Its rows are not checked one by one yet |
| `language=` in `Kerosene\settings.ini` | works with Kerosene 0.15.0 | Not in Kerosene's addon guide: a later version may keep it elsewhere, and the page is then in English |

Not used on purpose: `SET_WIND_DIRECTION` (ViceHook 0.34.0 renamed it
`VI_SET_WETNESS_OVERRIDE`: it sets how wet the ground is), `SET_RAIN`,
`SET_CURR_WEATHER_STATE`, and `CLEAR_OVERRIDE_WEATHER` (tried: it does nothing here).

## To check in the game

Seen on 2026-12-30 (ViceHook 0.33.0, Kerosene 0.15.0): points 1, 2 (thunderstorm then sunny, with the change time at 0), 3 and 7, the first half of point 9 (the log line), and by the player point 12 and the city row.

1. `ViceHook.log` names the plugin with its version, and `live_leonida_weather.log` says `ready`, then `weather set to ...`.
2. The sky changes to the weather the log names, over about 45 seconds. Try `transition_seconds = 0` too.
3. Each weather type name shows what it says: set `latitude`/`longitude` to places with other weather, or swap names in `[weather_names]`.
4. The wind: does `sync_wind` change anything that can be seen, and is 12 too much or too little.
5. A story mission: the log says `a mission started`, the mission keeps its own weather, and `the mission ended` puts the real one back.
6. The message at the top of the screen shows and fades after 6 seconds.
7. Insert (reload) while it runs: `unloaded` in the log, and it loads again.
8. No network (cable out): one `request failed` line, the game runs on.

Seen by the player on 2026-12-30, with the game's state read through the console:

- Sleeping until morning with Clock off: the game clock is the morning's (7:03), and the mod's weather is still the forced one after waking and after the autosave that follows.
- Sleeping with Clock on: the clock is back on the city's time within a second of waking, so sleeping no longer passes the time. The player found the rest of what sleeping gives still given.
- Enabled switched off then on in the menu: the weather was handed back (`CLEAR_WEATHER_TYPE_PERSIST`), then set again.
9. `ViceHook.log` says `addon moddev.liveleonidaweather 0.1.0 (LiveLeonidaWeather.asi): loaded, 2 page(s)`, and F4 > Addons has the page.
10. Each row: the two live rows read well; a switch, a number and the city change what the log says and, a second later, the file; Update Now and Apply Again; a name on the Weather Types page.
11. Settings > Turn Everything Off switches Enabled off. Addon Settings: the addon off, then on again.
12. With Kerosene in French, every row and help line of the two pages is in French, and so is the message when the weather changes.

## Quality control

| Step | Who | Result | Date |
|---|---|---|---|
| Builds and passes its tests | programmer | `cargo check`, `cargo clippy` and the release build: no warning. `cargo test`: 138 passed, 0 failed. `test\run_host_sim.cmd` (the release `.asi` in a C host and Kerosene built on the real `vise.h` and `kerosene_addon.h`): PASS. vhsim does not load VISE plugins, so it was not run | 2026-12-30 |
| Code review | an independent reviewer that did not write the code | No crash, undefined behaviour or interface mismatch found; both C interfaces compared with their headers argument by argument. Its findings fixed: an unload that could wait for ever, wind and clock given up after one failure, a broken settings file written over by the menu, the addon switched off in Kerosene active again after a restart, an old report applied on switching back on, text from outside without a length limit. Left open, as it needs the game: reloading the plugins with the mod's page open | 2026-12-30 |
| In-game test | tester | partly, by the programmer through the console: the weather calls and the mod following two cities. Not done: the menu row by row, a mission, the wind's look | 2026-12-30 |

The mod is reviewed and partly tested in the game. Not yet done there: each row of the menu,
a story mission, and a reload with the mod's page open.

## Changes

- 0.1.0: first version. Then, still 0.1.0 and before any release: the page in the Kerosene menu, settings that change without a reload and are written back to the file; the page and the messages in French when Kerosene is; cities searched in the mod's language, with the country shown. Fixed: a change time of 0 changed nothing (the game ignores it), so rain never stopped; switching the mod off now gives the weather back to the game.
