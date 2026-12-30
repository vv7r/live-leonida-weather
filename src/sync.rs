//! The synchronisation logic: decides, on the game's tick, what to ask the game for.
//!
//! It runs on the script tick thread and must return at once, so it never fetches
//! anything: it reads the last report the worker published. It is throttled to one
//! step a second and only calls the game when something has to change.

use crate::bridge::GameBridge;
use crate::config::Config;
use crate::i18n::Language;
use crate::mapper::{self, GameWeather, WindTarget};
use crate::weather_api::WeatherSnapshot;

/// Seconds between two steps of the logic. The tick itself comes every frame.
pub const SYNC_INTERVAL_SECONDS: f64 = 1.0;

/// After the game refused a weather change, seconds before the next try.
pub const RETRY_DELAY_SECONDS: f64 = 30.0;

/// A frame that takes longer than this (a loading screen) counts as this long.
const MAX_TICK_SECONDS: f64 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncState {
    /// No weather report has arrived yet.
    WaitingForData,
    /// The game follows the real weather.
    Active,
    /// A story mission runs: the game's weather is left alone until it ends.
    SuspendedForMission,
}

/// The part of the configuration the logic needs.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncSettings {
    pub enabled: bool,
    pub transition_seconds: f32,
    pub sync_wind: bool,
    pub sync_time: bool,
    pub pause_during_missions: bool,
    pub show_notifications: bool,
    /// The language of the messages. `From<&Config>` gives English: the plugin sets the
    /// one it found.
    pub language: Language,
}

impl From<&Config> for SyncSettings {
    fn from(config: &Config) -> Self {
        Self {
            enabled: config.enabled,
            transition_seconds: config.transition_seconds,
            sync_wind: config.sync_wind,
            sync_time: config.sync_time,
            pause_during_missions: config.pause_during_missions,
            show_notifications: config.show_notifications,
            language: Language::English,
        }
    }
}

pub struct SyncEngine {
    settings: SyncSettings,
    state: SyncState,
    /// Seconds of ticks since the last step.
    since_step: f64,
    /// The weather the game was last told to show.
    applied_weather: Option<GameWeather>,
    applied_wind: Option<WindTarget>,
    /// Set when a mission ends: apply again even though the target is the same.
    reapply: bool,
    /// Seconds left before a refused weather change is tried again.
    retry_in: f64,
    /// The last weather failure logged, so that a lasting one writes one line.
    last_weather_error: Option<String>,
    /// Seconds left before a refused wind or clock call is tried again: a failing call
    /// is not worth making every second, but the game may take it later (its natives
    /// are not always there at the first step).
    wind_retry_in: f64,
    clock_retry_in: f64,
    /// The last wind and clock failures logged, so that a lasting one writes one line.
    last_wind_error: Option<String>,
    last_clock_error: Option<String>,
    /// The last WMO code the mapper did not know, so that it is logged once.
    unknown_code: Option<u32>,
    /// The mod was switched off while its weather was on: hand it back at the next step.
    release_pending: bool,
}

impl SyncEngine {
    pub fn new(settings: SyncSettings) -> Self {
        Self {
            settings,
            state: SyncState::WaitingForData,
            // The first tick is a step: no need to wait a second after loading.
            since_step: SYNC_INTERVAL_SECONDS,
            applied_weather: None,
            applied_wind: None,
            reapply: false,
            retry_in: 0.0,
            last_weather_error: None,
            wind_retry_in: 0.0,
            clock_retry_in: 0.0,
            last_wind_error: None,
            last_clock_error: None,
            unknown_code: None,
            release_pending: false,
        }
    }

    pub fn state(&self) -> SyncState {
        self.state
    }

    /// The weather the game was last told to show, if any.
    pub fn applied_weather(&self) -> Option<GameWeather> {
        self.applied_weather
    }

    /// Takes new settings while running (a change in the game's menu).
    pub fn set_settings(&mut self, settings: SyncSettings) {
        let old = std::mem::replace(&mut self.settings, settings);
        // Switched back on: the game's weather may be anything by now.
        if self.settings.enabled && !old.enabled {
            self.release_pending = false;
            self.force_reapply();
        }
        // Switched off with its weather on: the game gets its own weather back.
        if !self.settings.enabled && old.enabled && self.applied_weather.is_some() {
            self.release_pending = true;
            // The next tick is a step.
            self.since_step = SYNC_INTERVAL_SECONDS;
        }
        // An option switched on again gets a fresh try, even after a failure.
        if self.settings.sync_wind && !old.sync_wind {
            self.applied_wind = None;
            self.wind_retry_in = 0.0;
        }
        if self.settings.sync_time && !old.sync_time {
            self.clock_retry_in = 0.0;
        }
        if !self.settings.enabled {
            self.state = SyncState::WaitingForData;
        }
    }

    /// Sets the weather and the wind again at the next step, even when they did not
    /// change: for when the game, or the weather type names, changed under the mod.
    pub fn force_reapply(&mut self) {
        self.reapply = true;
        self.applied_wind = None;
        self.retry_in = 0.0;
        self.wind_retry_in = 0.0;
        self.last_weather_error = None;
        // The next tick is a step.
        self.since_step = SYNC_INTERVAL_SECONDS;
    }

    /// Counts a tick of `dt_seconds`. `Some(elapsed)` when a step is due, with the
    /// seconds since the last one; most ticks give `None` and cost nothing.
    pub fn advance(&mut self, dt_seconds: f64) -> Option<f64> {
        let dt = if dt_seconds.is_finite() {
            dt_seconds.clamp(0.0, MAX_TICK_SECONDS)
        } else {
            0.0
        };
        self.since_step += dt;
        if self.since_step < SYNC_INTERVAL_SECONDS {
            return None;
        }
        let elapsed = self.since_step;
        self.since_step = 0.0;
        Some(elapsed)
    }

    /// One tick: [`advance`](Self::advance), then [`step`](Self::step) when one is due.
    /// `snapshot` is only called on a step. `true` when a step ran.
    pub fn tick<B, F>(
        &mut self,
        dt_seconds: f64,
        snapshot: F,
        now_unix: i64,
        bridge: &mut B,
    ) -> bool
    where
        B: GameBridge + ?Sized,
        F: FnOnce() -> Option<WeatherSnapshot>,
    {
        let Some(elapsed) = self.advance(dt_seconds) else {
            return false;
        };
        let snapshot = snapshot();
        self.step(elapsed, snapshot.as_ref(), now_unix, bridge);
        true
    }

    /// One step of the logic, `elapsed_seconds` after the last one.
    pub fn step<B: GameBridge + ?Sized>(
        &mut self,
        elapsed_seconds: f64,
        snapshot: Option<&WeatherSnapshot>,
        now_unix: i64,
        bridge: &mut B,
    ) {
        if !self.settings.enabled {
            if self.release_pending {
                self.release_pending = false;
                self.applied_weather = None;
                self.applied_wind = None;
                match bridge.release_weather() {
                    Ok(()) => log_info!("sync: switched off, the weather is the game's again"),
                    Err(error) => {
                        log_warn!("sync: the weather could not be handed back: {error}");
                    }
                }
            }
            return;
        }
        self.retry_in = (self.retry_in - elapsed_seconds).max(0.0);
        self.wind_retry_in = (self.wind_retry_in - elapsed_seconds).max(0.0);
        self.clock_retry_in = (self.clock_retry_in - elapsed_seconds).max(0.0);

        if self.settings.pause_during_missions && bridge.is_mission_active() {
            if self.state != SyncState::SuspendedForMission {
                self.state = SyncState::SuspendedForMission;
                log_info!("sync: a mission started, the weather is left to the game");
            }
            return;
        }
        if self.state == SyncState::SuspendedForMission {
            log_info!("sync: the mission ended, the real weather goes back on");
            // The mission may have set its own weather and wind: apply both again.
            self.reapply = true;
            self.applied_wind = None;
            self.retry_in = 0.0;
        }

        let Some(snapshot) = snapshot else {
            self.state = SyncState::WaitingForData;
            return;
        };
        self.state = SyncState::Active;
        let target = mapper::map_snapshot(snapshot);
        if mapper::try_map_wmo_code(snapshot.weather_code).is_none()
            && self.unknown_code != Some(snapshot.weather_code)
        {
            self.unknown_code = Some(snapshot.weather_code);
            log_warn!(
                "sync: WMO code {} is not known, shown as {}",
                snapshot.weather_code,
                target.weather.label()
            );
        }

        self.sync_weather(target.weather, snapshot, bridge);
        if self.settings.sync_wind {
            self.sync_wind(target.wind, bridge);
        }
        if self.settings.sync_time {
            self.sync_clock(now_unix, snapshot.utc_offset_seconds, bridge);
        }
    }

    fn sync_weather<B: GameBridge + ?Sized>(
        &mut self,
        weather: GameWeather,
        snapshot: &WeatherSnapshot,
        bridge: &mut B,
    ) {
        let changed = self.applied_weather != Some(weather);
        if !(changed || self.reapply) || self.retry_in > 0.0 {
            return;
        }
        match bridge.set_weather_transition(weather, self.settings.transition_seconds) {
            Ok(()) => {
                log_info!(
                    "sync: weather set to {} (WMO code {}, {} s transition){}",
                    weather.label(),
                    snapshot.weather_code,
                    self.settings.transition_seconds,
                    if changed { "" } else { ", applied again" }
                );
                self.applied_weather = Some(weather);
                self.reapply = false;
                self.last_weather_error = None;
                if changed && self.settings.show_notifications {
                    bridge.show_notification(&self.settings.language.notification(
                        &snapshot.location_name,
                        weather,
                        snapshot.temperature_c,
                    ));
                }
            }
            Err(error) => {
                let message = error.to_string();
                if self.last_weather_error.as_deref() != Some(message.as_str()) {
                    log_warn!(
                        "sync: the weather could not be set: {message}; trying again every {RETRY_DELAY_SECONDS} s"
                    );
                    self.last_weather_error = Some(message);
                }
                self.retry_in = RETRY_DELAY_SECONDS;
            }
        }
    }

    fn sync_wind<B: GameBridge + ?Sized>(&mut self, wind: WindTarget, bridge: &mut B) {
        if self.wind_retry_in > 0.0 {
            return;
        }
        let due = match &self.applied_wind {
            Some(applied) => applied.differs_from(&wind),
            None => true,
        };
        if !due {
            return;
        }
        match bridge.set_wind(wind) {
            Ok(()) => {
                self.applied_wind = Some(wind);
                self.last_wind_error = None;
            }
            Err(error) => {
                let message = error.to_string();
                if self.last_wind_error.as_deref() != Some(message.as_str()) {
                    log_warn!(
                        "sync: the wind could not be set: {message}; trying again every {RETRY_DELAY_SECONDS} s"
                    );
                    self.last_wind_error = Some(message);
                }
                self.wind_retry_in = RETRY_DELAY_SECONDS;
            }
        }
    }

    /// The game clock runs faster than a real one, so it is set again at every step.
    fn sync_clock<B: GameBridge + ?Sized>(
        &mut self,
        now_unix: i64,
        utc_offset_seconds: i32,
        bridge: &mut B,
    ) {
        if self.clock_retry_in > 0.0 {
            return;
        }
        let (hour, minute, second) = local_time_of_day(now_unix, utc_offset_seconds);
        match bridge.set_clock(hour, minute, second) {
            Ok(()) => self.last_clock_error = None,
            Err(error) => {
                let message = error.to_string();
                if self.last_clock_error.as_deref() != Some(message.as_str()) {
                    log_warn!(
                        "sync: the clock could not be set: {message}; trying again every {RETRY_DELAY_SECONDS} s"
                    );
                    self.last_clock_error = Some(message);
                }
                self.clock_retry_in = RETRY_DELAY_SECONDS;
            }
        }
    }
}

/// The time of day at a place `utc_offset_seconds` from UTC.
pub fn local_time_of_day(now_unix: i64, utc_offset_seconds: i32) -> (u8, u8, u8) {
    let seconds = now_unix
        .saturating_add(i64::from(utc_offset_seconds))
        .rem_euclid(86_400);
    (
        (seconds / 3600) as u8,
        (seconds % 3600 / 60) as u8,
        (seconds % 60) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::mock::MockGameBridge;
    use crate::bridge::BridgeError;

    fn settings() -> SyncSettings {
        SyncSettings::from(&Config::default())
    }

    fn snapshot(weather_code: u32) -> WeatherSnapshot {
        WeatherSnapshot {
            weather_code,
            temperature_c: 27.4,
            cloud_cover_pct: 40.0,
            wind_speed_ms: 5.0,
            wind_direction_deg: 90.0,
            is_day: true,
            utc_offset_seconds: -18_000,
            observed_at: "2026-07-01T15:00".to_string(),
            location_name: "Miami".to_string(),
            location_country: String::new(),
        }
    }

    /// One step, a second after the last.
    fn step(
        engine: &mut SyncEngine,
        report: Option<&WeatherSnapshot>,
        bridge: &mut MockGameBridge,
    ) {
        engine.step(SYNC_INTERVAL_SECONDS, report, 0, bridge);
    }

    #[test]
    fn nothing_happens_before_the_first_report() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        step(&mut engine, None, &mut bridge);
        assert!(bridge.calls.is_empty());
        assert_eq!(engine.state(), SyncState::WaitingForData);
    }

    #[test]
    fn the_first_report_is_applied_once() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        let report = snapshot(61);

        step(&mut engine, Some(&report), &mut bridge);
        assert_eq!(bridge.weather_calls(), vec![(GameWeather::Rain, 45.0)]);
        assert_eq!(engine.state(), SyncState::Active);
        assert_eq!(engine.applied_weather(), Some(GameWeather::Rain));

        // The same report, step after step: the game is not called again.
        for _ in 0..100 {
            step(&mut engine, Some(&report), &mut bridge);
        }
        assert_eq!(bridge.weather_calls().len(), 1);
        assert_eq!(bridge.wind_calls().len(), 1);
    }

    #[test]
    fn a_new_weather_is_applied_and_an_equal_one_is_not() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();

        step(&mut engine, Some(&snapshot(0)), &mut bridge);
        // 61 and 63 are both Rain: one call for the pair.
        step(&mut engine, Some(&snapshot(61)), &mut bridge);
        step(&mut engine, Some(&snapshot(63)), &mut bridge);
        step(&mut engine, Some(&snapshot(95)), &mut bridge);

        assert_eq!(
            bridge.weather_calls(),
            vec![
                (GameWeather::ExtraSunny, 45.0),
                (GameWeather::Rain, 45.0),
                (GameWeather::Thunder, 45.0)
            ]
        );
    }

    #[test]
    fn the_tick_is_throttled() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        let report = snapshot(3);
        let mut reads = 0;
        let mut steps = 0;

        // Ten seconds at 60 frames a second.
        for _ in 0..600 {
            let ran = engine.tick(
                1.0 / 60.0,
                || {
                    reads += 1;
                    Some(report.clone())
                },
                0,
                &mut bridge,
            );
            steps += usize::from(ran);
        }
        // The first tick is a step, then about one a second.
        assert!((10..=11).contains(&steps), "{steps} steps");
        assert_eq!(reads, steps, "the report is only read on a step");
        assert_eq!(bridge.weather_calls(), vec![(GameWeather::Overcast, 45.0)]);
    }

    #[test]
    fn odd_tick_lengths_do_not_break_the_throttle() {
        let mut engine = SyncEngine::new(settings());
        assert!(engine.advance(0.0).is_some(), "the first tick is a step");
        assert_eq!(engine.advance(f64::NAN), None);
        assert_eq!(engine.advance(-3.0), None);
        assert_eq!(engine.advance(f64::INFINITY), None);
        assert_eq!(engine.advance(0.4), None);
        assert_eq!(engine.advance(0.7), Some(0.4 + 0.7));
        // A long loading screen counts as five seconds, not as an hour.
        assert_eq!(engine.advance(3600.0), Some(MAX_TICK_SECONDS));
    }

    #[test]
    fn a_mission_suspends_the_weather_and_its_end_puts_it_back() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();

        step(&mut engine, Some(&snapshot(0)), &mut bridge);
        assert_eq!(
            bridge.weather_calls(),
            vec![(GameWeather::ExtraSunny, 45.0)]
        );
        assert_eq!(bridge.wind_calls().len(), 1);

        // The mission starts. The real weather turns to a storm meanwhile.
        bridge.mission_active = true;
        for _ in 0..30 {
            step(&mut engine, Some(&snapshot(95)), &mut bridge);
        }
        assert_eq!(engine.state(), SyncState::SuspendedForMission);
        assert_eq!(
            bridge.weather_calls().len(),
            1,
            "nothing is applied during the mission"
        );
        assert_eq!(bridge.wind_calls().len(), 1);
        assert!(bridge.clock_calls().is_empty());

        // The mission ends: the weather of now goes on, without being asked.
        bridge.mission_active = false;
        step(&mut engine, Some(&snapshot(95)), &mut bridge);
        assert_eq!(engine.state(), SyncState::Active);
        assert_eq!(
            bridge.weather_calls(),
            vec![
                (GameWeather::ExtraSunny, 45.0),
                (GameWeather::Thunder, 45.0)
            ]
        );
        assert_eq!(
            bridge.wind_calls().len(),
            2,
            "the wind is applied again too"
        );

        // And once only.
        step(&mut engine, Some(&snapshot(95)), &mut bridge);
        assert_eq!(bridge.weather_calls().len(), 2);
    }

    #[test]
    fn the_same_weather_is_applied_again_after_a_mission() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        let report = snapshot(3);

        step(&mut engine, Some(&report), &mut bridge);
        bridge.mission_active = true;
        step(&mut engine, Some(&report), &mut bridge);
        bridge.mission_active = false;
        step(&mut engine, Some(&report), &mut bridge);

        // The mission may have changed the sky: Overcast is set again.
        assert_eq!(
            bridge.weather_calls(),
            vec![(GameWeather::Overcast, 45.0), (GameWeather::Overcast, 45.0)]
        );
        // But the player is told once: the weather did not change.
        assert_eq!(bridge.notifications().len(), 1);
    }

    #[test]
    fn a_mission_running_at_load_holds_the_first_apply() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        bridge.mission_active = true;

        step(&mut engine, Some(&snapshot(61)), &mut bridge);
        assert!(bridge.calls.is_empty());
        assert_eq!(engine.state(), SyncState::SuspendedForMission);

        bridge.mission_active = false;
        step(&mut engine, Some(&snapshot(61)), &mut bridge);
        assert_eq!(bridge.weather_calls(), vec![(GameWeather::Rain, 45.0)]);
    }

    #[test]
    fn a_mission_that_ends_before_any_report_waits_for_one() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        bridge.mission_active = true;
        step(&mut engine, None, &mut bridge);
        bridge.mission_active = false;
        step(&mut engine, None, &mut bridge);
        assert_eq!(engine.state(), SyncState::WaitingForData);
        assert!(bridge.calls.is_empty());

        step(&mut engine, Some(&snapshot(2)), &mut bridge);
        assert_eq!(bridge.weather_calls(), vec![(GameWeather::Clouds, 45.0)]);
    }

    #[test]
    fn missions_are_ignored_when_the_option_is_off() {
        let mut engine = SyncEngine::new(SyncSettings {
            pause_during_missions: false,
            ..settings()
        });
        let mut bridge = MockGameBridge::new();
        bridge.mission_active = true;
        step(&mut engine, Some(&snapshot(95)), &mut bridge);
        assert_eq!(bridge.weather_calls(), vec![(GameWeather::Thunder, 45.0)]);
        assert_eq!(engine.state(), SyncState::Active);
    }

    #[test]
    fn a_disabled_mod_never_calls_the_game() {
        let mut engine = SyncEngine::new(SyncSettings {
            enabled: false,
            sync_time: true,
            ..settings()
        });
        let mut bridge = MockGameBridge::new();
        for _ in 0..10 {
            step(&mut engine, Some(&snapshot(95)), &mut bridge);
        }
        assert!(bridge.calls.is_empty());
    }

    #[test]
    fn a_refused_weather_change_is_tried_again_later() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        bridge.weather_error = Some(BridgeError::NativeNotFound {
            name: "MISC::SET_WEATHER_TYPE",
            status: 6,
        });
        let report = snapshot(61);

        step(&mut engine, Some(&report), &mut bridge);
        assert_eq!(engine.applied_weather(), None);
        assert!(bridge.notifications().is_empty());

        // The game takes it now, but the retry delay has not run out.
        bridge.weather_error = None;
        for _ in 0..(RETRY_DELAY_SECONDS as usize - 1) {
            step(&mut engine, Some(&report), &mut bridge);
        }
        assert!(bridge.weather_calls().is_empty());

        step(&mut engine, Some(&report), &mut bridge);
        assert_eq!(bridge.weather_calls(), vec![(GameWeather::Rain, 45.0)]);
        assert_eq!(bridge.notifications().len(), 1);
    }

    #[test]
    fn the_transition_time_comes_from_the_settings() {
        let mut engine = SyncEngine::new(SyncSettings {
            transition_seconds: 0.0,
            ..settings()
        });
        let mut bridge = MockGameBridge::new();
        step(&mut engine, Some(&snapshot(45)), &mut bridge);
        assert_eq!(bridge.weather_calls(), vec![(GameWeather::Foggy, 0.0)]);
    }

    #[test]
    fn the_wind_follows_real_changes_only() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        let mut report = snapshot(1);

        step(&mut engine, Some(&report), &mut bridge);
        report.wind_speed_ms = 5.2;
        step(&mut engine, Some(&report), &mut bridge);
        assert_eq!(
            bridge.wind_calls(),
            vec![WindTarget {
                speed_ms: 5.0,
                direction_deg: 90.0
            }]
        );

        report.wind_speed_ms = 9.0;
        step(&mut engine, Some(&report), &mut bridge);
        assert_eq!(bridge.wind_calls().len(), 2);
        assert_eq!(bridge.wind_calls()[1].speed_ms, 9.0);
    }

    #[test]
    fn the_wind_is_left_alone_when_the_option_is_off() {
        let mut engine = SyncEngine::new(SyncSettings {
            sync_wind: false,
            ..settings()
        });
        let mut bridge = MockGameBridge::new();
        step(&mut engine, Some(&snapshot(1)), &mut bridge);
        assert!(bridge.wind_calls().is_empty());
        assert_eq!(bridge.weather_calls().len(), 1);
    }

    #[test]
    fn a_wind_the_game_refuses_is_tried_again_later_and_the_weather_still_works() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        // As at the first step after loading, when the host does not know its natives yet.
        bridge.wind_error = Some(BridgeError::NativeNotFound {
            name: "MISC::SET_WIND_SPEED",
            status: 6,
        });

        step(&mut engine, Some(&snapshot(1)), &mut bridge);
        bridge.wind_error = None;
        step(&mut engine, Some(&snapshot(95)), &mut bridge);
        assert!(bridge.wind_calls().is_empty(), "not every second");
        assert_eq!(
            bridge.weather_calls().len(),
            2,
            "the weather is not held back"
        );

        // It is not given up for the session: the next try comes after the delay.
        for _ in 0..RETRY_DELAY_SECONDS as usize {
            step(&mut engine, Some(&snapshot(95)), &mut bridge);
        }
        assert_eq!(bridge.wind_calls().len(), 1);
    }

    #[test]
    fn a_clock_the_game_refuses_is_tried_again_later() {
        let mut engine = SyncEngine::new(SyncSettings {
            sync_time: true,
            ..settings()
        });
        let mut bridge = MockGameBridge::new();
        bridge.clock_error = Some(BridgeError::NativeNotFound {
            name: "CLOCK::SET_CLOCK_TIME",
            status: 6,
        });
        step(&mut engine, Some(&snapshot(1)), &mut bridge);
        bridge.clock_error = None;
        for _ in 0..(RETRY_DELAY_SECONDS as usize - 1) {
            step(&mut engine, Some(&snapshot(1)), &mut bridge);
        }
        assert!(bridge.clock_calls().is_empty());
        step(&mut engine, Some(&snapshot(1)), &mut bridge);
        step(&mut engine, Some(&snapshot(1)), &mut bridge);
        assert_eq!(
            bridge.clock_calls().len(),
            2,
            "set again every second once it works"
        );
    }

    #[test]
    fn the_clock_follows_the_city_when_asked_to() {
        let mut engine = SyncEngine::new(SyncSettings {
            sync_time: true,
            ..settings()
        });
        let mut bridge = MockGameBridge::new();
        // 2026-07-01 19:30:15 UTC is 14:30:15 in Miami (UTC-5 in this report).
        let now = 1_782_934_215;
        engine.step(1.0, Some(&snapshot(1)), now, &mut bridge);
        engine.step(1.0, Some(&snapshot(1)), now + 1, &mut bridge);
        assert_eq!(bridge.clock_calls(), vec![(14, 30, 15), (14, 30, 16)]);
    }

    #[test]
    fn the_clock_is_left_alone_by_default() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        step(&mut engine, Some(&snapshot(1)), &mut bridge);
        assert!(bridge.clock_calls().is_empty());
    }

    #[test]
    fn local_time_wraps_around_midnight() {
        assert_eq!(local_time_of_day(0, 0), (0, 0, 0));
        assert_eq!(local_time_of_day(86_399, 0), (23, 59, 59));
        assert_eq!(local_time_of_day(3_600, -18_000), (20, 0, 0));
        assert_eq!(local_time_of_day(82_800, 7_200), (1, 0, 0));
        assert_eq!(local_time_of_day(-1, 0), (23, 59, 59));
        assert!(local_time_of_day(i64::MAX, i32::MAX).0 < 24);
    }

    #[test]
    fn notifications_say_the_place_the_weather_and_the_temperature() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        step(&mut engine, Some(&snapshot(61)), &mut bridge);
        assert_eq!(
            bridge.notifications(),
            vec!["Miami: Rain, 27\u{00B0}C".to_string()]
        );

        let mut quiet = SyncEngine::new(SyncSettings {
            show_notifications: false,
            ..settings()
        });
        let mut bridge = MockGameBridge::new();
        step(&mut quiet, Some(&snapshot(61)), &mut bridge);
        assert!(bridge.notifications().is_empty());
        assert_eq!(bridge.weather_calls().len(), 1);
    }

    #[test]
    fn settings_changed_in_the_menu_take_effect_at_the_next_step() {
        let mut engine = SyncEngine::new(SyncSettings {
            enabled: false,
            ..settings()
        });
        let mut bridge = MockGameBridge::new();
        let report = snapshot(61);
        step(&mut engine, Some(&report), &mut bridge);
        assert!(bridge.calls.is_empty());

        // Switched on: the weather goes on at the next step.
        engine.set_settings(settings());
        step(&mut engine, Some(&report), &mut bridge);
        assert_eq!(bridge.weather_calls(), vec![(GameWeather::Rain, 45.0)]);
        assert_eq!(bridge.wind_calls().len(), 1);

        // Wind off, then a new transition time: used by the next change.
        engine.set_settings(SyncSettings {
            sync_wind: false,
            transition_seconds: 5.0,
            ..settings()
        });
        let mut windy = snapshot(95);
        windy.wind_speed_ms = 11.0;
        step(&mut engine, Some(&windy), &mut bridge);
        assert_eq!(bridge.weather_calls()[1], (GameWeather::Thunder, 5.0));
        assert_eq!(bridge.wind_calls().len(), 1, "wind is off");

        // Wind on again: applied at once.
        engine.set_settings(settings());
        step(&mut engine, Some(&windy), &mut bridge);
        assert_eq!(bridge.wind_calls().len(), 2);
        assert_eq!(
            bridge.weather_calls().len(),
            2,
            "the weather did not change"
        );
    }

    #[test]
    fn switching_off_and_on_again_applies_the_weather_again() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        let report = snapshot(3);
        step(&mut engine, Some(&report), &mut bridge);

        engine.set_settings(SyncSettings {
            enabled: false,
            ..settings()
        });
        step(&mut engine, Some(&report), &mut bridge);
        assert_eq!(bridge.weather_calls().len(), 1);
        assert_eq!(engine.state(), SyncState::WaitingForData);

        engine.set_settings(settings());
        step(&mut engine, Some(&report), &mut bridge);
        assert_eq!(bridge.weather_calls().len(), 2);
        // Off, the game had its own weather back: on again, the weather does change, and
        // the player is told.
        assert_eq!(bridge.releases(), 1);
        assert_eq!(bridge.notifications().len(), 2);
    }

    #[test]
    fn a_forced_reapply_sets_the_same_weather_again_at_the_next_tick() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        let report = snapshot(3);
        assert!(engine.tick(0.016, || Some(report.clone()), 0, &mut bridge));
        assert!(!engine.tick(0.016, || Some(report.clone()), 0, &mut bridge));

        engine.force_reapply();
        assert!(
            engine.tick(0.016, || Some(report.clone()), 0, &mut bridge),
            "no wait"
        );
        assert_eq!(bridge.weather_calls().len(), 2);
        assert_eq!(bridge.wind_calls().len(), 2);
    }

    #[test]
    fn a_wind_that_failed_is_tried_again_when_switched_back_on() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        bridge.wind_error = Some(BridgeError::NativeNotFound {
            name: "MISC::SET_WIND_SPEED",
            status: 6,
        });
        step(&mut engine, Some(&snapshot(1)), &mut bridge);
        bridge.wind_error = None;

        engine.set_settings(SyncSettings {
            sync_wind: false,
            ..settings()
        });
        engine.set_settings(settings());
        step(&mut engine, Some(&snapshot(1)), &mut bridge);
        assert_eq!(bridge.wind_calls().len(), 1);
    }

    #[test]
    fn notifications_are_in_the_language_of_the_settings() {
        let mut engine = SyncEngine::new(SyncSettings {
            language: Language::French,
            ..settings()
        });
        let mut bridge = MockGameBridge::new();
        step(&mut engine, Some(&snapshot(61)), &mut bridge);
        assert_eq!(
            bridge.notifications(),
            vec!["Miami : Pluie, 27 \u{00B0}C".to_string()]
        );
    }

    #[test]
    fn switching_off_hands_the_weather_back_to_the_game_once() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        let report = snapshot(95);
        step(&mut engine, Some(&report), &mut bridge);
        assert_eq!(bridge.releases(), 0);

        engine.set_settings(SyncSettings {
            enabled: false,
            ..settings()
        });
        // At the very next tick, not a second later.
        assert!(engine.tick(0.016, || Some(report.clone()), 0, &mut bridge));
        assert_eq!(bridge.releases(), 1);
        assert_eq!(engine.applied_weather(), None);
        for _ in 0..5 {
            step(&mut engine, Some(&report), &mut bridge);
        }
        assert_eq!(bridge.releases(), 1, "handed back once");
        assert_eq!(bridge.weather_calls().len(), 1);

        // Back on: the weather is set again.
        engine.set_settings(settings());
        step(&mut engine, Some(&report), &mut bridge);
        assert_eq!(bridge.weather_calls().len(), 2);
        assert_eq!(bridge.releases(), 1);
    }

    #[test]
    fn nothing_is_handed_back_when_nothing_was_set() {
        // Off from the start.
        let mut engine = SyncEngine::new(SyncSettings {
            enabled: false,
            ..settings()
        });
        let mut bridge = MockGameBridge::new();
        step(&mut engine, Some(&snapshot(95)), &mut bridge);
        assert!(bridge.calls.is_empty());

        // On, but switched off before the first report.
        let mut engine = SyncEngine::new(settings());
        step(&mut engine, None, &mut bridge);
        engine.set_settings(SyncSettings {
            enabled: false,
            ..settings()
        });
        step(&mut engine, None, &mut bridge);
        assert!(bridge.calls.is_empty());

        // Off and on again before a step: nothing to hand back either.
        let mut engine = SyncEngine::new(settings());
        step(&mut engine, Some(&snapshot(95)), &mut bridge);
        engine.set_settings(SyncSettings {
            enabled: false,
            ..settings()
        });
        engine.set_settings(settings());
        step(&mut engine, Some(&snapshot(95)), &mut bridge);
        assert_eq!(bridge.releases(), 0);
    }

    #[test]
    fn a_hand_back_the_game_refuses_is_not_tried_for_ever() {
        let mut engine = SyncEngine::new(settings());
        let mut bridge = MockGameBridge::new();
        bridge.release_error = Some(BridgeError::NativeNotFound {
            name: "MISC::CLEAR_WEATHER_TYPE_PERSIST",
            status: 6,
        });
        step(&mut engine, Some(&snapshot(95)), &mut bridge);
        engine.set_settings(SyncSettings {
            enabled: false,
            ..settings()
        });
        for _ in 0..5 {
            step(&mut engine, Some(&snapshot(95)), &mut bridge);
        }
        assert_eq!(bridge.releases(), 0);
        assert_eq!(engine.applied_weather(), None);
    }
}
