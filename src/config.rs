//! `live_leonida_weather.toml`: created with defaults when missing, read and validated.
//!
//! Nothing here can fail the plugin: a file that cannot be read or parsed gives the
//! defaults and a warning for the log.

use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use crate::i18n;
use crate::mapper::GameWeather;

pub const CONFIG_FILE_NAME: &str = "live_leonida_weather.toml";

pub const DEFAULT_CITY: &str = "Miami";
pub const DEFAULT_LATITUDE: f64 = 25.7617;
pub const DEFAULT_LONGITUDE: f64 = -80.1918;

pub const MIN_POLL_INTERVAL_MINUTES: i64 = 5;
pub const MAX_POLL_INTERVAL_MINUTES: i64 = 24 * 60;
pub const MAX_TRANSITION_SECONDS: f32 = 600.0;

/// The file's text for a configuration, with a comment on every key. It is what is written
/// when there is no file, and again each time a setting is changed in the game's menu.
/// Parsing it gives the configuration back (a unit test holds the two together).
pub fn render_toml(config: &Config) -> String {
    let coordinates = match (config.latitude, config.longitude) {
        (Some(latitude), Some(longitude)) => {
            format!("latitude = {latitude:?}\nlongitude = {longitude:?}\n")
        }
        _ => format!("# latitude = {DEFAULT_LATITUDE:?}\n# longitude = {DEFAULT_LONGITUDE:?}\n"),
    };
    let names = &config.weather_names;
    format!(
        r#"# Live Leonida Weather
# Real-world weather in GTA VI, from Open-Meteo (https://open-meteo.com).
# Save the file, then reload the plugins or restart the game.
# With the Kerosene menu, the same settings are under Addons > Live Leonida Weather:
# a change made there rewrites this file.

# false: the plugin loads but does nothing.
enabled = {enabled}

# The city to follow. Used as the name in notifications and, when there are no
# coordinates below, looked up with Open-Meteo's geocoding API.
city = {city}

# Coordinates in decimal degrees. When both are here they are used as they are.
# To follow another city by its name, change `city` and delete these two lines
# (or put a # in front of them).
{coordinates}
# How often the weather is fetched, in minutes. 5 at least.
poll_interval_minutes = {poll}

# How long the game takes to change from one weather to the next, in seconds.
# 0 changes it at once.
transition_seconds = {transition}

# Follow the real wind speed.
sync_wind = {wind}

# Set the game clock to the city's local time.
sync_time = {time}

# Leave the weather alone while a story mission runs, and put it back afterwards.
pause_during_missions = {missions}

# Show a short message when the weather changes.
show_notifications = {notifications}

# The language of the menu page and of the messages: "auto" (the language Kerosene is
# set to, when the mod has it), "en" or "fr". Read when the plugins load.
language = {language}

# The game's weather type for each kind of weather. Change one only if the game does
# not show it. Names are lower case, as the game's files have them.
[weather_names]
extra_sunny = {extra_sunny}
clear = {clear}
clouds = {clouds}
overcast = {overcast}
foggy = {foggy}
clearing = {clearing}
rain = {rain}
heavy_rain = {heavy_rain}
thunder = {thunder}
"#,
        enabled = config.enabled,
        city = toml_string(&config.city),
        poll = config.poll_interval_minutes,
        transition = toml_number(config.transition_seconds),
        wind = config.sync_wind,
        time = config.sync_time,
        missions = config.pause_during_missions,
        notifications = config.show_notifications,
        language = toml_string(&config.language),
        extra_sunny = toml_string(&names.extra_sunny),
        clear = toml_string(&names.clear),
        clouds = toml_string(&names.clouds),
        overcast = toml_string(&names.overcast),
        foggy = toml_string(&names.foggy),
        clearing = toml_string(&names.clearing),
        rain = toml_string(&names.rain),
        heavy_rain = toml_string(&names.heavy_rain),
        thunder = toml_string(&names.thunder),
    )
}

/// The file written when there is none.
pub fn default_toml() -> String {
    render_toml(&Config::default())
}

/// A TOML basic string, quoted and escaped.
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            control if control.is_control() => {
                out.push_str(&format!("\\u{:04X}", control as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// `45` for a whole number, `12.5` otherwise.
fn toml_number(value: f32) -> String {
    if value.fract() == 0.0 && value.abs() < 1.0e9 {
        format!("{}", value as i64)
    } else {
        format!("{value:?}")
    }
}

/// Writes the configuration to its file, replacing what was there.
///
/// The text goes to a file beside it first, which then takes the settings file's place:
/// a crash in the middle leaves the old file whole, not half a new one.
pub fn save(path: &Path, config: &Config) -> std::io::Result<()> {
    let temporary = path.with_extension("toml.tmp");
    fs::write(&temporary, render_toml(config))?;
    fs::rename(&temporary, path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// The longest city name kept (Kerosene's text prompt takes 128 characters).
pub const MAX_CITY_CHARS: usize = 128;
/// The longest place or country name kept from the city search, for messages.
pub const MAX_PLACE_CHARS: usize = 64;

/// Text from outside (the settings file, the menu's text prompt, the city search) made
/// fit to show and to log: no control characters, no outer spaces, `max_chars` at most.
pub fn clean_text(text: &str, max_chars: usize) -> String {
    let kept: String = text
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    kept.trim()
        .chars()
        .take(max_chars)
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn default_language() -> String {
    i18n::AUTO.to_string()
}
fn default_true() -> bool {
    true
}
fn default_city() -> String {
    DEFAULT_CITY.to_string()
}
fn default_poll_interval() -> i64 {
    15
}
fn default_transition() -> f32 {
    45.0
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Config {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_city")]
    pub city: String,
    /// `None` when the file has no `latitude`: the city is then looked up by name.
    #[serde(default)]
    pub latitude: Option<f64>,
    #[serde(default)]
    pub longitude: Option<f64>,
    /// Within `MIN_POLL_INTERVAL_MINUTES..=MAX_POLL_INTERVAL_MINUTES` after validation.
    #[serde(default = "default_poll_interval")]
    pub poll_interval_minutes: i64,
    /// Within `0.0..=MAX_TRANSITION_SECONDS` after validation.
    #[serde(default = "default_transition")]
    pub transition_seconds: f32,
    #[serde(default = "default_true")]
    pub sync_wind: bool,
    #[serde(default)]
    pub sync_time: bool,
    #[serde(default = "default_true")]
    pub pause_during_missions: bool,
    #[serde(default = "default_true")]
    pub show_notifications: bool,
    /// `"auto"`, or a language the mod has texts in (`"en"`, `"fr"`).
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub weather_names: WeatherNames,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            city: default_city(),
            latitude: Some(DEFAULT_LATITUDE),
            longitude: Some(DEFAULT_LONGITUDE),
            poll_interval_minutes: default_poll_interval(),
            transition_seconds: default_transition(),
            sync_wind: true,
            sync_time: false,
            pause_during_missions: true,
            show_notifications: true,
            language: default_language(),
            weather_names: WeatherNames::default(),
        }
    }
}

/// The game's weather type name for each [`GameWeather`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct WeatherNames {
    pub extra_sunny: String,
    pub clear: String,
    pub clouds: String,
    pub overcast: String,
    pub foggy: String,
    pub clearing: String,
    pub rain: String,
    pub heavy_rain: String,
    pub thunder: String,
}

impl Default for WeatherNames {
    fn default() -> Self {
        let name = |weather: GameWeather| weather.default_game_name().to_string();
        Self {
            extra_sunny: name(GameWeather::ExtraSunny),
            clear: name(GameWeather::Clear),
            clouds: name(GameWeather::Clouds),
            overcast: name(GameWeather::Overcast),
            foggy: name(GameWeather::Foggy),
            clearing: name(GameWeather::Clearing),
            rain: name(GameWeather::Rain),
            heavy_rain: name(GameWeather::HeavyRain),
            thunder: name(GameWeather::Thunder),
        }
    }
}

impl WeatherNames {
    pub fn get(&self, weather: GameWeather) -> &str {
        match weather {
            GameWeather::ExtraSunny => &self.extra_sunny,
            GameWeather::Clear => &self.clear,
            GameWeather::Clouds => &self.clouds,
            GameWeather::Overcast => &self.overcast,
            GameWeather::Foggy => &self.foggy,
            GameWeather::Clearing => &self.clearing,
            GameWeather::Rain => &self.rain,
            GameWeather::HeavyRain => &self.heavy_rain,
            GameWeather::Thunder => &self.thunder,
        }
    }

    /// Gives a kind of weather another game weather type. `Config::validate` checks it.
    pub fn set(&mut self, weather: GameWeather, name: String) {
        *self.get_mut(weather) = name;
    }

    fn get_mut(&mut self, weather: GameWeather) -> &mut String {
        match weather {
            GameWeather::ExtraSunny => &mut self.extra_sunny,
            GameWeather::Clear => &mut self.clear,
            GameWeather::Clouds => &mut self.clouds,
            GameWeather::Overcast => &mut self.overcast,
            GameWeather::Foggy => &mut self.foggy,
            GameWeather::Clearing => &mut self.clearing,
            GameWeather::Rain => &mut self.rain,
            GameWeather::HeavyRain => &mut self.heavy_rain,
            GameWeather::Thunder => &mut self.thunder,
        }
    }
}

/// Where the weather is fetched for.
#[derive(Debug, Clone, PartialEq)]
pub enum Location {
    /// Coordinates given in the file, used as they are.
    Coordinates { latitude: f64, longitude: f64 },
    /// A city name to look up with the geocoding API.
    City(String),
}

impl Config {
    /// Parses a file's text and validates it. The warnings say what was corrected.
    pub fn parse(text: &str) -> Result<(Config, Vec<String>), String> {
        let mut config: Config = toml::from_str(text).map_err(|error| error.to_string())?;
        let warnings = config.validate();
        Ok((config, warnings))
    }

    /// Brings every value into its range. Returns one line per correction.
    pub fn validate(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();

        self.city = clean_text(&self.city, MAX_CITY_CHARS);

        match (self.latitude, self.longitude) {
            (Some(latitude), Some(longitude)) => {
                let valid = latitude.is_finite()
                    && longitude.is_finite()
                    && (-90.0..=90.0).contains(&latitude)
                    && (-180.0..=180.0).contains(&longitude);
                if !valid {
                    warnings.push(format!(
                        "latitude {latitude} / longitude {longitude} are out of range: ignored"
                    ));
                    self.latitude = None;
                    self.longitude = None;
                }
            }
            (None, None) => {}
            _ => {
                warnings.push(
                    "only one of latitude and longitude is set: both are needed, ignored"
                        .to_string(),
                );
                self.latitude = None;
                self.longitude = None;
            }
        }

        if self.latitude.is_none() && self.city.is_empty() {
            warnings.push(format!(
                "no city and no coordinates: using {DEFAULT_CITY} ({DEFAULT_LATITUDE}, {DEFAULT_LONGITUDE})"
            ));
            self.city = default_city();
            self.latitude = Some(DEFAULT_LATITUDE);
            self.longitude = Some(DEFAULT_LONGITUDE);
        }

        if self.poll_interval_minutes < MIN_POLL_INTERVAL_MINUTES {
            warnings.push(format!(
                "poll_interval_minutes = {} is under the minimum: using {MIN_POLL_INTERVAL_MINUTES}",
                self.poll_interval_minutes
            ));
            self.poll_interval_minutes = MIN_POLL_INTERVAL_MINUTES;
        } else if self.poll_interval_minutes > MAX_POLL_INTERVAL_MINUTES {
            warnings.push(format!(
                "poll_interval_minutes = {} is over the maximum: using {MAX_POLL_INTERVAL_MINUTES}",
                self.poll_interval_minutes
            ));
            self.poll_interval_minutes = MAX_POLL_INTERVAL_MINUTES;
        }

        if !self.transition_seconds.is_finite() || self.transition_seconds < 0.0 {
            warnings.push(format!(
                "transition_seconds = {} is not a duration: using 0",
                self.transition_seconds
            ));
            self.transition_seconds = 0.0;
        } else if self.transition_seconds > MAX_TRANSITION_SECONDS {
            warnings.push(format!(
                "transition_seconds = {} is over the maximum: using {MAX_TRANSITION_SECONDS}",
                self.transition_seconds
            ));
            self.transition_seconds = MAX_TRANSITION_SECONDS;
        }

        let language = self.language.trim().to_ascii_lowercase();
        if i18n::is_valid_setting(&language) {
            self.language = language;
        } else {
            warnings.push(format!(
                "language = \"{}\" is not \"auto\", \"en\" or \"fr\": using \"auto\"",
                self.language
            ));
            self.language = default_language();
        }

        for weather in GameWeather::ALL {
            let name = self.weather_names.get_mut(weather);
            let cleaned = name.trim().to_ascii_lowercase();
            let valid = !cleaned.is_empty()
                && cleaned.len() <= 64
                && cleaned
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if valid {
                *name = cleaned;
            } else {
                warnings.push(format!(
                    "weather name \"{name}\" for {weather:?} is not a weather type name: using \"{}\"",
                    weather.default_game_name()
                ));
                *name = weather.default_game_name().to_string();
            }
        }

        warnings
    }

    /// Coordinates when the file forces them, the city name otherwise.
    pub fn location(&self) -> Location {
        match (self.latitude, self.longitude) {
            (Some(latitude), Some(longitude)) => Location::Coordinates {
                latitude,
                longitude,
            },
            _ => Location::City(self.city.clone()),
        }
    }

    /// The name shown for the place: the city, or the coordinates when there is none.
    pub fn location_label(&self) -> String {
        if !self.city.is_empty() {
            return self.city.clone();
        }
        match (self.latitude, self.longitude) {
            (Some(latitude), Some(longitude)) => format!("{latitude:.2}, {longitude:.2}"),
            _ => DEFAULT_CITY.to_string(),
        }
    }

    pub fn poll_interval(&self) -> Duration {
        let minutes = self
            .poll_interval_minutes
            .clamp(MIN_POLL_INTERVAL_MINUTES, MAX_POLL_INTERVAL_MINUTES);
        Duration::from_secs(minutes as u64 * 60)
    }
}

/// What [`load_or_create`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedConfig {
    pub config: Config,
    /// The file was missing and has just been written.
    pub created: bool,
    /// Lines for the log: corrected values, or why the defaults are in use.
    pub warnings: Vec<String>,
    /// The file is there but could not be read as settings: `config` is the defaults,
    /// and the file is the player's to repair, so it must not be written over as it is.
    pub unreadable: bool,
}

/// Reads the configuration, writing the default file first when there is none.
/// Never fails: any problem gives the defaults and a warning.
pub fn load_or_create(path: &Path) -> LoadedConfig {
    if !path.exists() {
        let mut warnings = Vec::new();
        let created = match fs::write(path, default_toml()) {
            Ok(()) => true,
            Err(error) => {
                warnings.push(format!("could not write {}: {error}", path.display()));
                false
            }
        };
        return LoadedConfig {
            config: Config::default(),
            created,
            warnings,
            unreadable: false,
        };
    }

    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            return LoadedConfig {
                config: Config::default(),
                created: false,
                warnings: vec![format!(
                    "could not read {}: {error}; using the defaults",
                    path.display()
                )],
                unreadable: true,
            };
        }
    };

    match Config::parse(&text) {
        Ok((config, warnings)) => LoadedConfig {
            config,
            created: false,
            warnings,
            unreadable: false,
        },
        Err(error) => LoadedConfig {
            config: Config::default(),
            created: false,
            warnings: vec![format!(
                "{} is not valid TOML ({}); using the defaults, the file is left as it is",
                path.display(),
                error.trim().replace('\n', " | ")
            )],
            unreadable: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn the_default_file_parses_to_the_default_config() {
        let (config, warnings) =
            Config::parse(&default_toml()).expect("the template is valid TOML");
        assert_eq!(config, Config::default());
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn defaults_are_the_documented_ones() {
        let config = Config::default();
        assert!(config.enabled);
        assert_eq!(config.city, "Miami");
        assert_eq!(config.latitude, Some(25.7617));
        assert_eq!(config.longitude, Some(-80.1918));
        assert_eq!(config.poll_interval_minutes, 15);
        assert_eq!(config.transition_seconds, 45.0);
        assert!(config.sync_wind);
        assert!(!config.sync_time);
        assert!(config.pause_during_missions);
        assert!(config.show_notifications);
        assert_eq!(config.poll_interval(), Duration::from_secs(900));
        assert_eq!(
            config.location(),
            Location::Coordinates {
                latitude: 25.7617,
                longitude: -80.1918
            }
        );
    }

    #[test]
    fn a_missing_file_is_created_with_the_defaults() {
        let dir = TempDir::new("config-create");
        let path = dir.path().join(CONFIG_FILE_NAME);

        let first = load_or_create(&path);
        assert!(first.created);
        assert!(first.warnings.is_empty(), "{:?}", first.warnings);
        assert_eq!(first.config, Config::default());
        assert_eq!(fs::read_to_string(&path).unwrap(), default_toml());

        // Reading the generated file back gives the same configuration.
        let second = load_or_create(&path);
        assert!(!second.created);
        assert!(second.warnings.is_empty(), "{:?}", second.warnings);
        assert_eq!(second.config, Config::default());
    }

    #[test]
    fn an_existing_file_is_read_and_never_overwritten() {
        let dir = TempDir::new("config-read");
        let path = dir.path().join(CONFIG_FILE_NAME);
        let text =
            "enabled = false\ncity = \"Tampa\"\npoll_interval_minutes = 30\nsync_time = true\n";
        fs::write(&path, text).unwrap();

        let loaded = load_or_create(&path);
        assert!(!loaded.created);
        assert!(!loaded.config.enabled);
        assert_eq!(loaded.config.city, "Tampa");
        assert_eq!(loaded.config.poll_interval_minutes, 30);
        assert!(loaded.config.sync_time);
        // Keys the file leaves out keep their defaults.
        assert!(loaded.config.sync_wind);
        assert_eq!(loaded.config.transition_seconds, 45.0);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn a_city_without_coordinates_is_looked_up_by_name() {
        let (config, warnings) = Config::parse("city = \"  Key West \"\n").unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(config.latitude, None);
        assert_eq!(config.location(), Location::City("Key West".to_string()));
        assert_eq!(config.location_label(), "Key West");
    }

    #[test]
    fn coordinates_in_the_file_win_over_the_city() {
        let (config, _) =
            Config::parse("city = \"Orlando\"\nlatitude = 28.54\nlongitude = -81.38\n").unwrap();
        assert_eq!(
            config.location(),
            Location::Coordinates {
                latitude: 28.54,
                longitude: -81.38
            }
        );
        assert_eq!(config.location_label(), "Orlando");
    }

    #[test]
    fn the_poll_interval_is_bounded() {
        let (low, warnings) = Config::parse("poll_interval_minutes = 1\n").unwrap();
        assert_eq!(low.poll_interval_minutes, 5);
        assert_eq!(warnings.len(), 1);

        let (negative, _) = Config::parse("poll_interval_minutes = -30\n").unwrap();
        assert_eq!(negative.poll_interval_minutes, 5);
        assert_eq!(negative.poll_interval(), Duration::from_secs(300));

        let (high, _) = Config::parse("poll_interval_minutes = 100000\n").unwrap();
        assert_eq!(high.poll_interval_minutes, MAX_POLL_INTERVAL_MINUTES);

        let (exact, warnings) = Config::parse("poll_interval_minutes = 5\n").unwrap();
        assert_eq!(exact.poll_interval_minutes, 5);
        assert!(warnings.is_empty());
    }

    #[test]
    fn the_transition_is_bounded() {
        let (negative, _) = Config::parse("transition_seconds = -3\n").unwrap();
        assert_eq!(negative.transition_seconds, 0.0);
        let (long, _) = Config::parse("transition_seconds = 9000\n").unwrap();
        assert_eq!(long.transition_seconds, MAX_TRANSITION_SECONDS);
        let (fraction, warnings) = Config::parse("transition_seconds = 12.5\n").unwrap();
        assert_eq!(fraction.transition_seconds, 12.5);
        assert!(warnings.is_empty());
    }

    #[test]
    fn bad_coordinates_are_dropped() {
        let (config, warnings) =
            Config::parse("city = \"Miami\"\nlatitude = 125.0\nlongitude = -80.0\n").unwrap();
        assert_eq!(config.latitude, None);
        assert_eq!(config.location(), Location::City("Miami".to_string()));
        assert_eq!(warnings.len(), 1);

        let (half, warnings) = Config::parse("latitude = 25.0\n").unwrap();
        assert_eq!(half.latitude, None);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn no_city_and_no_coordinates_means_miami() {
        let (config, warnings) = Config::parse("city = \"\"\n").unwrap();
        assert_eq!(config.city, "Miami");
        assert_eq!(
            config.location(),
            Location::Coordinates {
                latitude: DEFAULT_LATITUDE,
                longitude: DEFAULT_LONGITUDE
            }
        );
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn weather_names_can_be_changed_and_bad_ones_are_replaced() {
        let text =
            "[weather_names]\nrain = \" AM_Shower \"\nthunder = \"not a name!\"\nfoggy = \"\"\n";
        let (config, warnings) = Config::parse(text).unwrap();
        assert_eq!(config.weather_names.get(GameWeather::Rain), "am_shower");
        assert_eq!(
            config.weather_names.get(GameWeather::Thunder),
            "am_thunder_storm"
        );
        assert_eq!(config.weather_names.get(GameWeather::Foggy), "am_fog");
        assert_eq!(config.weather_names.get(GameWeather::Clear), "am_clear");
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn invalid_toml_gives_the_defaults_and_keeps_the_file() {
        let dir = TempDir::new("config-invalid");
        let path = dir.path().join(CONFIG_FILE_NAME);
        let text = "enabled = maybe\n[[[\n";
        fs::write(&path, text).unwrap();

        let loaded = load_or_create(&path);
        assert_eq!(loaded.config, Config::default());
        assert!(!loaded.created);
        assert_eq!(loaded.warnings.len(), 1);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn a_wrong_type_gives_the_defaults() {
        assert!(Config::parse("enabled = \"yes\"\n").is_err());
        assert!(Config::parse("poll_interval_minutes = \"often\"\n").is_err());
    }

    #[test]
    fn an_unwritable_path_still_gives_a_config() {
        let dir = TempDir::new("config-unwritable");
        let path = dir.path().join("no-such-folder").join(CONFIG_FILE_NAME);
        let loaded = load_or_create(&path);
        assert_eq!(loaded.config, Config::default());
        assert!(!loaded.created);
        assert_eq!(loaded.warnings.len(), 1);
    }

    #[test]
    fn a_changed_config_is_written_and_read_back_the_same() {
        let dir = TempDir::new("config-save");
        let path = dir.path().join(CONFIG_FILE_NAME);
        let mut config = Config {
            enabled: false,
            city: "Saint \"Pete\" \\ Beach".to_string(),
            latitude: None,
            longitude: None,
            poll_interval_minutes: 30,
            transition_seconds: 12.5,
            sync_wind: false,
            sync_time: true,
            pause_during_missions: false,
            show_notifications: false,
            language: "fr".to_string(),
            weather_names: WeatherNames {
                rain: "am_shower".to_string(),
                ..WeatherNames::default()
            },
        };
        assert!(config.validate().is_empty());

        save(&path, &config).unwrap();
        let loaded = load_or_create(&path);
        assert!(!loaded.created);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(loaded.config, config);
        assert_eq!(
            loaded.config.location(),
            Location::City(config.city.clone())
        );

        // With coordinates, and a whole number of seconds.
        config.latitude = Some(28.0);
        config.longitude = Some(-82.4572);
        config.transition_seconds = 0.0;
        save(&path, &config).unwrap();
        assert_eq!(load_or_create(&path).config, config);
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("latitude = 28.0\nlongitude = -82.4572\n"),
            "{text}"
        );
        assert!(text.contains("transition_seconds = 0\n"), "{text}");
    }

    #[test]
    fn the_default_file_keeps_its_documented_lines() {
        let text = default_toml();
        for line in [
            "enabled = true",
            "city = \"Miami\"",
            "latitude = 25.7617",
            "longitude = -80.1918",
            "poll_interval_minutes = 15",
            "transition_seconds = 45",
            "sync_wind = true",
            "sync_time = false",
            "pause_during_missions = true",
            "show_notifications = true",
            "language = \"auto\"",
        ] {
            assert!(text.lines().any(|found| found == line), "missing `{line}`");
        }
    }

    #[test]
    fn the_language_is_auto_or_one_the_mod_has() {
        assert_eq!(Config::default().language, "auto");
        let (config, warnings) = Config::parse("language = \" FR \"\n").unwrap();
        assert_eq!(config.language, "fr");
        assert!(warnings.is_empty());
        let (config, warnings) = Config::parse("language = \"fr-FR\"\n").unwrap();
        assert_eq!(config.language, "fr-fr");
        assert!(warnings.is_empty());

        let (config, warnings) = Config::parse("language = \"klingon\"\n").unwrap();
        assert_eq!(config.language, "auto");
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn text_from_outside_is_cleaned_and_cut() {
        assert_eq!(clean_text("  Key\tWest\r\n ", 128), "KeyWest");
        assert_eq!(clean_text("Tam\u{0007}pa\u{0000}", 128), "Tampa");
        assert_eq!(clean_text("São Paulo", 3), "São");
        assert_eq!(clean_text("ab   cd", 3), "ab");
        assert_eq!(clean_text("", 10), "");

        let long = "x".repeat(5000);
        let (config, _) = Config::parse(&format!("city = \"{long}\"\n")).unwrap();
        assert_eq!(config.city.chars().count(), MAX_CITY_CHARS);
        let (config, _) = Config::parse("city = \"Mi\\nami\"\n").unwrap();
        assert_eq!(config.city, "Miami");
    }

    #[test]
    fn saving_replaces_the_file_whole_and_leaves_nothing_behind() {
        let dir = TempDir::new("config-atomic");
        let path = dir.path().join(CONFIG_FILE_NAME);
        fs::write(&path, "enabled = false\n").unwrap();
        save(&path, &Config::default()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), default_toml());
        let left: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(left, vec![CONFIG_FILE_NAME.to_string()]);

        // A folder that is not there: an error, not a panic.
        assert!(save(
            &dir.path().join("gone").join(CONFIG_FILE_NAME),
            &Config::default()
        )
        .is_err());
    }

    #[test]
    fn a_file_that_cannot_be_read_as_settings_is_marked() {
        let dir = TempDir::new("config-marked");
        let path = dir.path().join(CONFIG_FILE_NAME);
        assert!(!load_or_create(&path).unreadable, "just created");
        assert!(!load_or_create(&path).unreadable, "the default file");
        fs::write(&path, "enabled = maybe\n").unwrap();
        assert!(load_or_create(&path).unreadable);
    }
}
