//! WMO weather codes (as Open-Meteo reports them) to in-game weather, plus wind.
//!
//! This module is pure: no I/O, no game calls.

use crate::weather_api::WeatherSnapshot;

/// The weather categories the mod can ask the game for.
///
/// These are the mod's own categories, not game identifiers. The game's weather type
/// name for each one comes from the configuration (`[weather_names]`), with
/// [`GameWeather::default_game_name`] as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameWeather {
    ExtraSunny,
    Clear,
    Clouds,
    Overcast,
    Foggy,
    /// Drizzle: light rain on its way in or out.
    Clearing,
    /// Rain of moderate intensity.
    Rain,
    /// Rain of strong intensity (heavy rain and showers).
    HeavyRain,
    Thunder,
}

impl GameWeather {
    pub const ALL: [GameWeather; 9] = [
        GameWeather::ExtraSunny,
        GameWeather::Clear,
        GameWeather::Clouds,
        GameWeather::Overcast,
        GameWeather::Foggy,
        GameWeather::Clearing,
        GameWeather::Rain,
        GameWeather::HeavyRain,
        GameWeather::Thunder,
    ];

    /// Text for notifications and the log.
    pub fn label(self) -> &'static str {
        match self {
            GameWeather::ExtraSunny => "Sunny",
            GameWeather::Clear => "Clear",
            GameWeather::Clouds => "Partly cloudy",
            GameWeather::Overcast => "Overcast",
            GameWeather::Foggy => "Fog",
            GameWeather::Clearing => "Drizzle",
            GameWeather::Rain => "Rain",
            GameWeather::HeavyRain => "Heavy rain",
            GameWeather::Thunder => "Thunderstorm",
        }
    }

    /// The game's weather type name used when the configuration does not give one.
    ///
    /// None of these is invented. `am_clear`, `am_heavyrain` and `am_thunder_storm` are
    /// in ViceHook's cookbook (docs/cookbook.md, recipes 28 and 56), `am_sunny` is used
    /// by the Surfnida mod, and the others are in the weather list of Kerosene 0.15's
    /// World page. Which of them the running game build has loaded is for an in-game
    /// test to say: MOD.md lists them as not yet verified.
    pub fn default_game_name(self) -> &'static str {
        match self {
            GameWeather::ExtraSunny => "am_sunny",
            GameWeather::Clear => "am_clear",
            GameWeather::Clouds => "am_scattered_clouds",
            GameWeather::Overcast => "am_overcast",
            GameWeather::Foggy => "am_fog",
            GameWeather::Clearing => "am_drizzle",
            GameWeather::Rain => "am_rain",
            GameWeather::HeavyRain => "am_heavyrain",
            GameWeather::Thunder => "am_thunder_storm",
        }
    }
}

/// Maps a WMO weather interpretation code to an in-game weather.
///
/// `None` for a code the WMO table used by Open-Meteo does not have.
pub fn try_map_wmo_code(code: u32) -> Option<GameWeather> {
    Some(match code {
        0 => GameWeather::ExtraSunny,
        1 => GameWeather::Clear,
        2 => GameWeather::Clouds,
        3 => GameWeather::Overcast,
        45 | 48 => GameWeather::Foggy,
        // Drizzle, light to dense, and freezing drizzle.
        51..=57 => GameWeather::Clearing,
        // Slight and moderate rain; light freezing rain.
        61..=63 | 66 => GameWeather::Rain,
        // Heavy rain, heavy freezing rain, rain showers.
        65 | 67 | 80..=82 => GameWeather::HeavyRain,
        // Snow fall, snow grains and snow showers. The game draws no falling snow, so
        // the closest sky is a covered one.
        71..=77 | 85 | 86 => GameWeather::Overcast,
        95..=99 => GameWeather::Thunder,
        _ => return None,
    })
}

/// As [`try_map_wmo_code`], with `Clear` for an unknown code.
pub fn map_wmo_code(code: u32) -> GameWeather {
    try_map_wmo_code(code).unwrap_or(GameWeather::Clear)
}

/// Upper bound for the wind speed handed to the game, in m/s.
///
/// The range the game accepts is not documented for GTA VI. 12 m/s is the top of the
/// range GTA V's wind native took, kept here as a conservative cap so that a gale in
/// the real world never sends an extreme value.
pub const MAX_GAME_WIND_MS: f32 = 12.0;

/// Wind to apply in game.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindTarget {
    /// Metres per second, `0.0..=MAX_GAME_WIND_MS`.
    pub speed_ms: f32,
    /// Where the wind comes from, in degrees, `0.0..360.0` (0 = north, 90 = east).
    pub direction_deg: f32,
}

impl WindTarget {
    /// Whether `other` is far enough from `self` to be worth a native call.
    pub fn differs_from(&self, other: &WindTarget) -> bool {
        let turn = (self.direction_deg - other.direction_deg).abs();
        let turn = turn.min(360.0 - turn);
        (self.speed_ms - other.speed_ms).abs() >= 0.5 || turn >= 10.0
    }
}

/// Clamps and normalises a measured wind. Values that are not finite become calm air.
pub fn map_wind(speed_ms: f64, direction_deg: f64) -> WindTarget {
    let speed = if speed_ms.is_finite() {
        speed_ms.max(0.0) as f32
    } else {
        0.0
    };
    let direction = if direction_deg.is_finite() {
        direction_deg.rem_euclid(360.0) as f32
    } else {
        0.0
    };
    WindTarget {
        speed_ms: speed.min(MAX_GAME_WIND_MS),
        direction_deg: direction,
    }
}

/// What the game should look like for a weather report.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherTarget {
    pub weather: GameWeather,
    pub wind: WindTarget,
}

pub fn map_snapshot(snapshot: &WeatherSnapshot) -> WeatherTarget {
    WeatherTarget {
        weather: map_wmo_code(snapshot.weather_code),
        wind: map_wind(snapshot.wind_speed_ms, snapshot.wind_direction_deg),
    }
}

/// Jenkins one-at-a-time hash of the lower-cased name: the 32-bit hash RAGE uses for
/// weather type names (ViceHook's `vh.joaat`).
pub fn joaat(name: &str) -> u32 {
    let mut hash: u32 = 0;
    for byte in name.bytes() {
        hash = hash.wrapping_add(u32::from(byte.to_ascii_lowercase()));
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_sky_codes() {
        assert_eq!(map_wmo_code(0), GameWeather::ExtraSunny);
        assert_eq!(map_wmo_code(1), GameWeather::Clear);
    }

    #[test]
    fn cloud_codes() {
        assert_eq!(map_wmo_code(2), GameWeather::Clouds);
        assert_eq!(map_wmo_code(3), GameWeather::Overcast);
    }

    #[test]
    fn fog_codes() {
        assert_eq!(map_wmo_code(45), GameWeather::Foggy);
        assert_eq!(map_wmo_code(48), GameWeather::Foggy);
    }

    #[test]
    fn drizzle_and_moderate_rain_codes() {
        for code in 51..=57 {
            assert_eq!(map_wmo_code(code), GameWeather::Clearing, "code {code}");
        }
        for code in 61..=63 {
            assert_eq!(map_wmo_code(code), GameWeather::Rain, "code {code}");
        }
        assert_eq!(map_wmo_code(66), GameWeather::Rain);
    }

    #[test]
    fn heavy_rain_codes() {
        assert_eq!(map_wmo_code(65), GameWeather::HeavyRain);
        assert_eq!(map_wmo_code(67), GameWeather::HeavyRain);
        for code in 80..=82 {
            assert_eq!(map_wmo_code(code), GameWeather::HeavyRain, "code {code}");
        }
    }

    #[test]
    fn thunder_codes() {
        for code in 95..=99 {
            assert_eq!(map_wmo_code(code), GameWeather::Thunder, "code {code}");
        }
    }

    #[test]
    fn snow_codes_give_a_covered_sky() {
        for code in [71, 73, 75, 77, 85, 86] {
            assert_eq!(map_wmo_code(code), GameWeather::Overcast, "code {code}");
        }
    }

    #[test]
    fn unknown_codes_fall_back_to_clear() {
        for code in [
            4,
            10,
            44,
            46,
            50,
            58,
            60,
            64,
            70,
            79,
            83,
            94,
            100,
            255,
            u32::MAX,
        ] {
            assert_eq!(try_map_wmo_code(code), None, "code {code}");
            assert_eq!(map_wmo_code(code), GameWeather::Clear, "code {code}");
        }
    }

    #[test]
    fn every_code_from_0_to_99_maps_without_panicking() {
        for code in 0..=99 {
            let _ = map_wmo_code(code);
        }
    }

    #[test]
    fn every_weather_has_a_label_and_a_plain_game_name() {
        for weather in GameWeather::ALL {
            assert!(!weather.label().is_empty());
            let name = weather.default_game_name();
            assert!(name.starts_with("am_"), "{name}");
            assert!(
                name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                "{name}"
            );
        }
    }

    #[test]
    fn wind_is_clamped_and_normalised() {
        assert_eq!(
            map_wind(3.5, 90.0),
            WindTarget {
                speed_ms: 3.5,
                direction_deg: 90.0
            }
        );
        assert_eq!(
            map_wind(40.0, 370.0),
            WindTarget {
                speed_ms: MAX_GAME_WIND_MS,
                direction_deg: 10.0
            }
        );
        assert_eq!(
            map_wind(-2.0, -90.0),
            WindTarget {
                speed_ms: 0.0,
                direction_deg: 270.0
            }
        );
        assert_eq!(
            map_wind(f64::NAN, f64::INFINITY),
            WindTarget {
                speed_ms: 0.0,
                direction_deg: 0.0
            }
        );
    }

    #[test]
    fn small_wind_changes_are_not_a_difference() {
        let base = WindTarget {
            speed_ms: 5.0,
            direction_deg: 355.0,
        };
        assert!(!base.differs_from(&WindTarget {
            speed_ms: 5.3,
            direction_deg: 2.0
        }));
        assert!(base.differs_from(&WindTarget {
            speed_ms: 5.6,
            direction_deg: 355.0
        }));
        assert!(base.differs_from(&WindTarget {
            speed_ms: 5.0,
            direction_deg: 20.0
        }));
    }

    #[test]
    fn joaat_matches_known_values() {
        // docs/CONSOLE.md: "0xAA19692E (the joaat of `received`)".
        assert_eq!(joaat("received"), 0xAA19_692E);
        // Case does not matter.
        assert_eq!(joaat("RECEIVED"), 0xAA19_692E);
        assert_eq!(joaat("am_clear"), 0xCF3A_0F21);
        assert_eq!(joaat(""), 0);
    }

    #[test]
    fn a_snapshot_maps_to_weather_and_wind() {
        let snapshot = WeatherSnapshot {
            weather_code: 95,
            temperature_c: 28.0,
            cloud_cover_pct: 100.0,
            wind_speed_ms: 7.0,
            wind_direction_deg: 180.0,
            is_day: true,
            utc_offset_seconds: -18_000,
            observed_at: "2026-07-01T15:00".to_string(),
            location_name: "Miami".to_string(),
            location_country: String::new(),
        };
        let target = map_snapshot(&snapshot);
        assert_eq!(target.weather, GameWeather::Thunder);
        assert_eq!(
            target.wind,
            WindTarget {
                speed_ms: 7.0,
                direction_deg: 180.0
            }
        );
    }
}
