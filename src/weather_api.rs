//! Open-Meteo client: forecast and geocoding, fetched on a background thread.
//!
//! The game's threads never touch the network. The worker thread owns the HTTP client,
//! writes each new report into a shared `Arc<Mutex<Option<WeatherSnapshot>>>`, and stops
//! when asked to. Every failure (offline, timeout, bad JSON) is logged and the last good
//! report stays in place.

use std::fmt;
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::config::{
    clean_text, Location, DEFAULT_CITY, DEFAULT_LATITUDE, DEFAULT_LONGITUDE, MAX_PLACE_CHARS,
};
use crate::lock;

pub const FORECAST_ENDPOINT: &str = "https://api.open-meteo.com/v1/forecast";
pub const GEOCODING_ENDPOINT: &str = "https://geocoding-api.open-meteo.com/v1/search";

/// After a failed fetch the worker tries again after this long (or after the poll
/// interval, when that is shorter).
const RETRY_INTERVAL: Duration = Duration::from_secs(120);

/// One weather report, already in the units the rest of the plugin uses.
#[derive(Debug, Clone, PartialEq)]
pub struct WeatherSnapshot {
    /// WMO weather interpretation code.
    pub weather_code: u32,
    pub temperature_c: f64,
    pub cloud_cover_pct: f64,
    pub wind_speed_ms: f64,
    /// Where the wind comes from, in degrees.
    pub wind_direction_deg: f64,
    pub is_day: bool,
    /// The place's offset from UTC, for its local time.
    pub utc_offset_seconds: i32,
    /// Local time of the observation, as Open-Meteo gives it (`2026-07-01T15:00`).
    pub observed_at: String,
    /// The place's name for messages. Filled in by the worker.
    pub location_name: String,
    /// The country of a place found by its name, to tell two places of one name apart.
    /// Empty when the coordinates came from the settings.
    pub location_country: String,
}

/// The state the worker writes and the game tick reads.
pub type SharedWeather = Arc<Mutex<Option<WeatherSnapshot>>>;

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// The request did not give a body: offline, DNS, timeout, HTTP status.
    Http(String),
    /// The body is not the JSON we expect.
    Json(String),
    /// Open-Meteo answered with `{"error": true, "reason": ...}`.
    Api(String),
    /// A field we asked for is not in the answer.
    MissingField(&'static str),
    /// The geocoding API knows no such city.
    CityNotFound(String),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Http(reason) => write!(f, "request failed: {reason}"),
            ApiError::Json(reason) => write!(f, "unexpected answer: {reason}"),
            ApiError::Api(reason) => write!(f, "Open-Meteo refused the request: {reason}"),
            ApiError::MissingField(field) => write!(f, "the answer has no `{field}`"),
            ApiError::CityNotFound(city) => write!(f, "no city named \"{city}\" was found"),
        }
    }
}

// ---- URLs -----------------------------------------------------------------

pub fn forecast_url(latitude: f64, longitude: f64) -> String {
    format!(
        "{FORECAST_ENDPOINT}?latitude={latitude}&longitude={longitude}\
         &current=weather_code,temperature_2m,cloud_cover,wind_speed_10m,wind_direction_10m,is_day\
         &timezone=auto"
    )
}

/// `language` is a two-letter code (`en`, `fr`): the search then also knows the names
/// places have in that language ("Londres", "Singapour"), and answers in it.
pub fn geocoding_url(city: &str, language: &str) -> String {
    format!(
        "{GEOCODING_ENDPOINT}?name={}&count=1&language={}&format=json",
        percent_encode(city),
        percent_encode(language)
    )
}

/// Percent-encodes a query value: everything but RFC 3986 unreserved characters.
fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

// ---- JSON -----------------------------------------------------------------

#[derive(Deserialize)]
struct ForecastResponse {
    #[serde(default)]
    error: bool,
    reason: Option<String>,
    utc_offset_seconds: Option<i32>,
    current_units: Option<CurrentUnits>,
    current: Option<Current>,
}

#[derive(Deserialize)]
struct CurrentUnits {
    wind_speed_10m: Option<String>,
}

#[derive(Deserialize)]
struct Current {
    time: Option<String>,
    weather_code: Option<f64>,
    temperature_2m: Option<f64>,
    cloud_cover: Option<f64>,
    wind_speed_10m: Option<f64>,
    wind_direction_10m: Option<f64>,
    is_day: Option<f64>,
}

/// Parses the body of a forecast request. `location_name` is left empty.
pub fn parse_forecast(json: &str) -> Result<WeatherSnapshot, ApiError> {
    let response: ForecastResponse =
        serde_json::from_str(json).map_err(|error| ApiError::Json(error.to_string()))?;
    if response.error {
        return Err(ApiError::Api(
            response
                .reason
                .unwrap_or_else(|| "no reason given".to_string()),
        ));
    }
    let current = response.current.ok_or(ApiError::MissingField("current"))?;

    let code = current
        .weather_code
        .ok_or(ApiError::MissingField("current.weather_code"))?;
    if !code.is_finite() || !(0.0..=999.0).contains(&code) {
        return Err(ApiError::Json(format!(
            "weather_code {code} is not a WMO code"
        )));
    }

    let wind_speed = current
        .wind_speed_10m
        .ok_or(ApiError::MissingField("current.wind_speed_10m"))?;
    let wind_unit = response
        .current_units
        .and_then(|units| units.wind_speed_10m);

    Ok(WeatherSnapshot {
        weather_code: code.round() as u32,
        temperature_c: current
            .temperature_2m
            .ok_or(ApiError::MissingField("current.temperature_2m"))?,
        cloud_cover_pct: current
            .cloud_cover
            .ok_or(ApiError::MissingField("current.cloud_cover"))?,
        wind_speed_ms: wind_speed_to_ms(wind_speed, wind_unit.as_deref()),
        wind_direction_deg: current
            .wind_direction_10m
            .ok_or(ApiError::MissingField("current.wind_direction_10m"))?,
        is_day: current
            .is_day
            .ok_or(ApiError::MissingField("current.is_day"))?
            != 0.0,
        utc_offset_seconds: response.utc_offset_seconds.unwrap_or(0),
        observed_at: current.time.unwrap_or_default(),
        location_name: String::new(),
        location_country: String::new(),
    })
}

/// Open-Meteo reports wind in km/h unless asked otherwise, and names the unit in
/// `current_units`. Unknown or missing units are read as km/h.
fn wind_speed_to_ms(value: f64, unit: Option<&str>) -> f64 {
    match unit.map(str::trim) {
        Some("m/s") => value,
        Some("mp/h") | Some("mph") => value * 0.447_04,
        Some("kn") => value * 0.514_444,
        _ => value / 3.6,
    }
}

/// A place found by name.
#[derive(Debug, Clone, PartialEq)]
pub struct GeoLocation {
    pub name: String,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Deserialize)]
struct GeocodingResponse {
    #[serde(default)]
    error: bool,
    reason: Option<String>,
    #[serde(default)]
    results: Vec<GeocodingResult>,
}

#[derive(Deserialize)]
struct GeocodingResult {
    name: Option<String>,
    country: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
}

/// Parses the body of a geocoding request for `city` and gives its first match.
pub fn parse_geocoding(json: &str, city: &str) -> Result<GeoLocation, ApiError> {
    let response: GeocodingResponse =
        serde_json::from_str(json).map_err(|error| ApiError::Json(error.to_string()))?;
    if response.error {
        return Err(ApiError::Api(
            response
                .reason
                .unwrap_or_else(|| "no reason given".to_string()),
        ));
    }
    // A name nothing matches gives an answer without `results`.
    let first = response
        .results
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::CityNotFound(city.to_string()))?;
    let latitude = first
        .latitude
        .ok_or(ApiError::MissingField("results[0].latitude"))?;
    let longitude = first
        .longitude
        .ok_or(ApiError::MissingField("results[0].longitude"))?;
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return Err(ApiError::Json(format!(
            "coordinates {latitude}, {longitude} are out of range"
        )));
    }
    Ok(GeoLocation {
        // Shown on screen and written to the logs: kept short and free of control
        // characters, whatever the answer holds.
        name: clean_text(
            &first.name.unwrap_or_else(|| city.to_string()),
            MAX_PLACE_CHARS,
        ),
        country: clean_text(&first.country.unwrap_or_default(), MAX_PLACE_CHARS),
        latitude,
        longitude,
    })
}

// ---- HTTP -----------------------------------------------------------------

/// One blocking GET. A trait so that tests can answer without a network.
pub trait HttpFetch: Send {
    fn get(&self, url: &str) -> Result<String, ApiError>;
}

/// The real client: `ureq`, with short timeouts so that a dead network never holds the
/// worker (and so a plugin unload) for long.
pub struct UreqFetcher {
    agent: ureq::Agent,
}

impl UreqFetcher {
    pub fn new() -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .user_agent(concat!("live-leonida-weather/", env!("CARGO_PKG_VERSION")))
            .build();
        Self { agent }
    }
}

impl HttpFetch for UreqFetcher {
    fn get(&self, url: &str) -> Result<String, ApiError> {
        match self.agent.get(url).call() {
            Ok(response) => response
                .into_string()
                .map_err(|error| ApiError::Http(error.to_string())),
            // Open-Meteo answers a bad request with HTTP 400 and a JSON body that says why.
            Err(ureq::Error::Status(code, response)) => match response.into_string() {
                Ok(body) if body.contains("\"reason\"") => Ok(body),
                _ => Err(ApiError::Http(format!("HTTP {code}"))),
            },
            Err(error) => Err(ApiError::Http(error.to_string())),
        }
    }
}

// ---- Worker ---------------------------------------------------------------

/// What the worker needs from the configuration. Every field can change while it runs.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkerSettings {
    pub location: Location,
    /// The place's name for messages.
    pub label: String,
    pub poll_interval: Duration,
    /// While set, the worker makes no request at all.
    pub paused: bool,
    /// The language cities are searched and named in: `en` or `fr`.
    pub language: &'static str,
}

/// The least time between two requests, however often a refresh or a new place is asked
/// for: the free Open-Meteo API is not to be hammered.
#[cfg(not(test))]
pub const MIN_REQUEST_SPACING: Duration = Duration::from_secs(10);
/// Tests switch the mod off and on and cannot wait ten seconds each time.
#[cfg(test)]
pub const MIN_REQUEST_SPACING: Duration = Duration::from_millis(20);

struct ControlState {
    stopped: bool,
    settings: WorkerSettings,
    /// Goes up when the place changes: a report fetched for the old place is dropped.
    place_revision: u64,
    /// A fetch was asked for now, without waiting for the poll interval.
    refresh: bool,
    /// Why the last fetch failed, for the menu. `None` after a good one.
    last_error: Option<ApiError>,
}

/// What the plugin and the worker thread share: the settings, and the way to wake the
/// thread when they change or the plugin unloads.
struct WorkerControl {
    state: Mutex<ControlState>,
    wake: Condvar,
    min_spacing: Duration,
}

impl WorkerControl {
    fn update(&self, change: impl FnOnce(&mut ControlState)) {
        change(&mut lock(&self.state));
        self.wake.notify_all();
    }

    /// Sleeps until the next fetch is due: the poll interval after a good fetch, the retry
    /// interval after a failed one, sooner when a refresh or a new place is asked for, and
    /// not at all while paused. `since` is when the last request started (`None`: there
    /// was none, so the first is due at once).
    ///
    /// The settings to fetch with and their place revision, or `None` when stopped.
    fn wait_until_due(
        &self,
        since: Option<Instant>,
        failed: bool,
        seen_revision: Option<u64>,
    ) -> Option<(WorkerSettings, u64)> {
        let mut state = lock(&self.state);
        loop {
            if state.stopped {
                return None;
            }
            let asked_for = state.refresh || seen_revision != Some(state.place_revision);
            let interval = if asked_for {
                self.min_spacing
            } else if failed {
                state.settings.poll_interval.min(RETRY_INTERVAL)
            } else {
                state.settings.poll_interval
            };
            // How long is left before the fetch; `None` while paused: until woken.
            let left = if state.settings.paused {
                None
            } else {
                match since {
                    Some(since) => Some(interval.saturating_sub(since.elapsed())),
                    None => Some(Duration::ZERO),
                }
            };
            state = match left {
                Some(left) if left.is_zero() => {
                    state.refresh = false;
                    return Some((state.settings.clone(), state.place_revision));
                }
                Some(left) => match self.wake.wait_timeout(state, left) {
                    Ok((guard, _)) => guard,
                    Err(poisoned) => poisoned.into_inner().0,
                },
                None => self
                    .wake
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner()),
            };
        }
    }
}

/// The background thread that fetches the weather.
pub struct WeatherWorker {
    control: Arc<WorkerControl>,
    /// The report the thread publishes: cleared here when the place changes.
    shared: SharedWeather,
    handle: Option<JoinHandle<()>>,
}

impl WeatherWorker {
    /// Starts the thread. Unless paused it fetches at once, then every `poll_interval`.
    pub fn spawn(
        settings: WorkerSettings,
        shared: SharedWeather,
        fetcher: Box<dyn HttpFetch>,
    ) -> io::Result<Self> {
        Self::spawn_with_spacing(settings, shared, fetcher, MIN_REQUEST_SPACING)
    }

    fn spawn_with_spacing(
        settings: WorkerSettings,
        shared: SharedWeather,
        fetcher: Box<dyn HttpFetch>,
        min_spacing: Duration,
    ) -> io::Result<Self> {
        let control = Arc::new(WorkerControl {
            state: Mutex::new(ControlState {
                stopped: false,
                settings,
                place_revision: 0,
                refresh: false,
                last_error: None,
            }),
            wake: Condvar::new(),
            min_spacing,
        });
        let thread_control = Arc::clone(&control);
        let thread_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("live-leonida-weather".to_string())
            .spawn(move || {
                // A panic must end this thread only, never the game.
                let run = std::panic::AssertUnwindSafe(|| {
                    run_worker(&thread_shared, fetcher.as_ref(), &thread_control)
                });
                if std::panic::catch_unwind(run).is_err() {
                    log_error!("weather worker: stopped by an internal error");
                }
            })?;
        Ok(Self {
            control,
            shared,
            handle: Some(handle),
        })
    }

    /// Fetches for another place from now on, searched and named in `language`. When
    /// something changed, the report in hand (the old place's) is dropped and `true` is
    /// returned.
    pub fn set_location(&self, location: Location, label: String, language: &'static str) -> bool {
        let mut changed = false;
        self.control.update(|state| {
            let settings = &mut state.settings;
            changed = settings.location != location
                || settings.label != label
                || settings.language != language;
            if changed {
                settings.location = location;
                settings.label = label;
                settings.language = language;
                state.place_revision += 1;
                state.last_error = None;
                // Under the control lock, as the thread publishes under it too: a report
                // for the old place cannot arrive after this.
                *lock(&self.shared) = None;
            }
        });
        changed
    }

    pub fn set_poll_interval(&self, poll_interval: Duration) {
        self.control
            .update(|state| state.settings.poll_interval = poll_interval);
    }

    /// Stops or resumes the requests. Resuming fetches at once.
    /// Pausing also drops the report in hand: by the time the worker resumes it is old,
    /// and the weather to show is the one of the fetch that follows.
    pub fn set_paused(&self, paused: bool) {
        self.control.update(|state| {
            if state.settings.paused && !paused {
                state.refresh = true;
            }
            if paused && !state.settings.paused {
                // Under the control lock, as in `set_location`.
                *lock(&self.shared) = None;
            }
            state.settings.paused = paused;
        });
    }

    /// Fetches now instead of at the end of the poll interval (but never sooner than
    /// `MIN_REQUEST_SPACING` after the last request).
    pub fn refresh(&self) {
        self.control.update(|state| state.refresh = true);
    }

    /// Why the last fetch failed, or `None` when it worked (or none was made yet).
    pub fn last_error(&self) -> Option<ApiError> {
        lock(&self.control.state).last_error.clone()
    }

    /// Asks the thread to stop and waits for it, `deadline` at most.
    ///
    /// `true` when the thread has ended. `false` when it is still inside a request: the
    /// thread is then left to finish by itself, and the caller must keep this module
    /// loaded.
    pub fn stop(mut self, deadline: Duration) -> bool {
        self.control.update(|state| state.stopped = true);
        let Some(handle) = self.handle.take() else {
            return true;
        };
        let started = Instant::now();
        while !handle.is_finished() {
            if started.elapsed() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
        // The thread catches its own panics, so there is nothing to read from the result.
        let _ = handle.join();
        true
    }
}

impl Drop for WeatherWorker {
    fn drop(&mut self) {
        // Dropped without `stop` (an error path): still tell the thread to end.
        self.control.update(|state| state.stopped = true);
    }
}

/// Coordinates the worker fetches for, with the name to show.
#[derive(Debug, Clone, PartialEq)]
struct ResolvedPlace {
    latitude: f64,
    longitude: f64,
    name: String,
    country: String,
}

/// The place when the settings give coordinates; `None` for a city still to look up.
fn place_from_settings(settings: &WorkerSettings) -> Option<ResolvedPlace> {
    match &settings.location {
        Location::Coordinates {
            latitude,
            longitude,
        } => Some(ResolvedPlace {
            latitude: *latitude,
            longitude: *longitude,
            name: settings.label.clone(),
            country: String::new(),
        }),
        Location::City(_) => None,
    }
}

fn run_worker(shared: &SharedWeather, fetcher: &dyn HttpFetch, control: &WorkerControl) {
    let mut place: Option<ResolvedPlace> = None;
    let mut seen_revision: Option<u64> = None;
    let mut last_request: Option<Instant> = None;
    let mut failed = false;
    // The last failure logged, so that hours offline write one line, not hundreds.
    let mut logged_error: Option<String> = None;

    while let Some((settings, revision)) =
        control.wait_until_due(last_request, failed, seen_revision)
    {
        if seen_revision != Some(revision) {
            seen_revision = Some(revision);
            place = place_from_settings(&settings);
            logged_error = None;
        }
        last_request = Some(Instant::now());
        let result = fetch_once(&settings, &mut place, fetcher);

        // The settings may have changed during the request: a report for a place that
        // is no longer wanted, or one that arrives after a pause, is dropped.
        let mut state = lock(&control.state);
        if state.stopped {
            break;
        }
        if state.place_revision != revision || state.settings.paused {
            failed = false;
            continue;
        }
        match result {
            Ok(snapshot) => {
                failed = false;
                state.last_error = None;
                let line = format!(
                    "weather: {} at {}: WMO code {}, {:.1} C, cloud cover {:.0}%, wind {:.1} m/s from {:.0} deg",
                    snapshot.location_name,
                    snapshot.observed_at,
                    snapshot.weather_code,
                    snapshot.temperature_c,
                    snapshot.cloud_cover_pct,
                    snapshot.wind_speed_ms,
                    snapshot.wind_direction_deg
                );
                // Published before the control lock is let go: see `set_location`.
                *lock(shared) = Some(snapshot);
                drop(state);
                if logged_error.take().is_some() {
                    log_info!("weather: Open-Meteo answers again");
                }
                log_info!("{line}");
            }
            Err(error) => {
                failed = true;
                let message = error.to_string();
                state.last_error = Some(error);
                let retry = state.settings.poll_interval.min(RETRY_INTERVAL);
                drop(state);
                if logged_error.as_deref() != Some(message.as_str()) {
                    log_warn!(
                        "weather: {message}; keeping the last weather, next try in {} s",
                        retry.as_secs()
                    );
                    logged_error = Some(message);
                }
            }
        }
    }
}

/// One round: look the city up when that is still to do, then fetch the forecast.
fn fetch_once(
    settings: &WorkerSettings,
    place: &mut Option<ResolvedPlace>,
    fetcher: &dyn HttpFetch,
) -> Result<WeatherSnapshot, ApiError> {
    let resolved = match place {
        Some(resolved) => resolved.clone(),
        None => {
            let resolved = resolve_place(settings, fetcher)?;
            *place = Some(resolved.clone());
            resolved
        }
    };
    let body = fetcher.get(&forecast_url(resolved.latitude, resolved.longitude))?;
    let mut snapshot = parse_forecast(&body)?;
    snapshot.location_name = resolved.name;
    snapshot.location_country = resolved.country;
    Ok(snapshot)
}

fn resolve_place(
    settings: &WorkerSettings,
    fetcher: &dyn HttpFetch,
) -> Result<ResolvedPlace, ApiError> {
    let Location::City(city) = &settings.location else {
        // Coordinates are resolved before the loop starts; nothing to look up.
        return Ok(default_place());
    };
    let body = fetcher.get(&geocoding_url(city, settings.language))?;
    match parse_geocoding(&body, city) {
        Ok(found) => {
            log_info!(
                "weather: \"{city}\" is {}{}{} ({:.4}, {:.4})",
                found.name,
                if found.country.is_empty() { "" } else { ", " },
                found.country,
                found.latitude,
                found.longitude
            );
            Ok(ResolvedPlace {
                latitude: found.latitude,
                longitude: found.longitude,
                name: found.name,
                country: found.country,
            })
        }
        // A name the API does not know will not be known at the next try either.
        Err(ApiError::CityNotFound(_)) => {
            log_warn!("weather: no city named \"{city}\" was found; using {DEFAULT_CITY}");
            Ok(default_place())
        }
        Err(error) => Err(error),
    }
}

fn default_place() -> ResolvedPlace {
    ResolvedPlace {
        latitude: DEFAULT_LATITUDE,
        longitude: DEFAULT_LONGITUDE,
        name: DEFAULT_CITY.to_string(),
        country: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A real answer of the forecast endpoint for Miami.
    const FORECAST_JSON: &str = r#"{
        "latitude": 25.769527, "longitude": -80.19586,
        "generationtime_ms": 0.0612735748291016,
        "utc_offset_seconds": -18000,
        "timezone": "America/New_York", "timezone_abbreviation": "GMT-5",
        "elevation": 3.0,
        "current_units": {
            "time": "iso8601", "interval": "seconds", "weather_code": "wmo code",
            "temperature_2m": "°C", "cloud_cover": "%", "wind_speed_10m": "km/h",
            "wind_direction_10m": "°", "is_day": ""
        },
        "current": {
            "time": "2026-12-29T15:45", "interval": 900, "weather_code": 61,
            "temperature_2m": 24.6, "cloud_cover": 88, "wind_speed_10m": 18.0,
            "wind_direction_10m": 61, "is_day": 1
        }
    }"#;

    const GEOCODING_JSON: &str = r#"{
        "results": [{
            "id": 4164138, "name": "Miami", "latitude": 25.77427, "longitude": -80.19366,
            "elevation": 25.0, "feature_code": "PPLA2", "country_code": "US",
            "timezone": "America/New_York", "population": 441003,
            "country": "United States", "admin1": "Florida"
        }],
        "generationtime_ms": 0.8
    }"#;

    #[test]
    fn the_forecast_url_is_the_documented_one() {
        assert_eq!(
            forecast_url(25.7617, -80.1918),
            "https://api.open-meteo.com/v1/forecast?latitude=25.7617&longitude=-80.1918\
             &current=weather_code,temperature_2m,cloud_cover,wind_speed_10m,wind_direction_10m,is_day\
             &timezone=auto"
        );
    }

    #[test]
    fn the_geocoding_url_encodes_the_city() {
        assert_eq!(
            geocoding_url("Key West", "en"),
            "https://geocoding-api.open-meteo.com/v1/search?name=Key%20West&count=1&language=en&format=json"
        );
        assert_eq!(
            geocoding_url("Pékin", "fr"),
            "https://geocoding-api.open-meteo.com/v1/search?name=P%C3%A9kin&count=1&language=fr&format=json"
        );
        assert_eq!(percent_encode("São Paulo&x=1"), "S%C3%A3o%20Paulo%26x%3D1");
        assert_eq!(percent_encode("St.-Jean_2~"), "St.-Jean_2~");
    }

    #[test]
    fn a_forecast_answer_is_parsed() {
        let snapshot = parse_forecast(FORECAST_JSON).expect("valid answer");
        assert_eq!(snapshot.weather_code, 61);
        assert_eq!(snapshot.temperature_c, 24.6);
        assert_eq!(snapshot.cloud_cover_pct, 88.0);
        assert!(
            (snapshot.wind_speed_ms - 5.0).abs() < 1e-9,
            "18 km/h is 5 m/s"
        );
        assert_eq!(snapshot.wind_direction_deg, 61.0);
        assert!(snapshot.is_day);
        assert_eq!(snapshot.utc_offset_seconds, -18_000);
        assert_eq!(snapshot.observed_at, "2026-12-29T15:45");
        assert_eq!(snapshot.location_name, "");
    }

    #[test]
    fn night_and_other_wind_units_are_read() {
        let json = r#"{"utc_offset_seconds": 3600,
            "current_units": {"wind_speed_10m": "m/s"},
            "current": {"time": "2026-01-01T02:00", "weather_code": 0, "temperature_2m": -1.5,
                        "cloud_cover": 0, "wind_speed_10m": 4.2, "wind_direction_10m": 359, "is_day": 0}}"#;
        let snapshot = parse_forecast(json).unwrap();
        assert!(!snapshot.is_day);
        assert_eq!(snapshot.wind_speed_ms, 4.2);
        assert_eq!(snapshot.temperature_c, -1.5);

        assert!((wind_speed_to_ms(10.0, Some("mp/h")) - 4.4704).abs() < 1e-9);
        assert!((wind_speed_to_ms(10.0, Some("kn")) - 5.14444).abs() < 1e-9);
        assert!((wind_speed_to_ms(36.0, None) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn broken_forecast_answers_are_errors_not_panics() {
        assert!(matches!(parse_forecast(""), Err(ApiError::Json(_))));
        assert!(matches!(
            parse_forecast("<html>502 Bad Gateway</html>"),
            Err(ApiError::Json(_))
        ));
        assert!(matches!(
            parse_forecast("[1, 2, 3]"),
            Err(ApiError::Json(_))
        ));
        assert_eq!(parse_forecast("{}"), Err(ApiError::MissingField("current")));
        assert_eq!(
            parse_forecast(r#"{"current": {"time": "2026-01-01T00:00"}}"#),
            Err(ApiError::MissingField("current.weather_code"))
        );
        assert_eq!(
            parse_forecast(r#"{"current": {"weather_code": 3, "temperature_2m": 20}}"#),
            Err(ApiError::MissingField("current.wind_speed_10m"))
        );
        assert!(matches!(
            parse_forecast(r#"{"current": {"weather_code": "rain"}}"#),
            Err(ApiError::Json(_))
        ));
        assert!(matches!(
            parse_forecast(r#"{"current": {"weather_code": -4, "wind_speed_10m": 1}}"#),
            Err(ApiError::Json(_))
        ));
    }

    #[test]
    fn an_api_error_answer_is_reported_with_its_reason() {
        let json = r#"{"error": true, "reason": "Latitude must be in range of -90 to 90°. Given: 125.0."}"#;
        assert_eq!(
            parse_forecast(json),
            Err(ApiError::Api(
                "Latitude must be in range of -90 to 90°. Given: 125.0.".to_string()
            ))
        );
    }

    #[test]
    fn a_geocoding_answer_is_parsed() {
        let place = parse_geocoding(GEOCODING_JSON, "miami").unwrap();
        assert_eq!(
            place,
            GeoLocation {
                name: "Miami".to_string(),
                country: "United States".to_string(),
                latitude: 25.77427,
                longitude: -80.19366,
            }
        );
    }

    #[test]
    fn an_unknown_city_is_not_found() {
        assert_eq!(
            parse_geocoding(r#"{"generationtime_ms": 0.5}"#, "Zzyzx City"),
            Err(ApiError::CityNotFound("Zzyzx City".to_string()))
        );
        assert_eq!(
            parse_geocoding(r#"{"results": []}"#, "x"),
            Err(ApiError::CityNotFound("x".to_string()))
        );
        assert!(matches!(
            parse_geocoding("not json", "x"),
            Err(ApiError::Json(_))
        ));
        assert_eq!(
            parse_geocoding(r#"{"results": [{"name": "Nowhere"}]}"#, "x"),
            Err(ApiError::MissingField("results[0].latitude"))
        );
    }

    /// Answers requests from a script and remembers the URLs asked for.
    struct ScriptedFetcher {
        answers: Mutex<VecDeque<Result<String, ApiError>>>,
        requests: Arc<Mutex<Vec<String>>>,
    }

    impl ScriptedFetcher {
        fn new(answers: Vec<Result<String, ApiError>>) -> (Self, Arc<Mutex<Vec<String>>>) {
            let requests = Arc::new(Mutex::new(Vec::new()));
            (
                Self {
                    answers: Mutex::new(answers.into()),
                    requests: Arc::clone(&requests),
                },
                requests,
            )
        }
    }

    impl HttpFetch for ScriptedFetcher {
        fn get(&self, url: &str) -> Result<String, ApiError> {
            lock(&self.requests).push(url.to_string());
            lock(&self.answers)
                .pop_front()
                .unwrap_or_else(|| Err(ApiError::Http("offline".to_string())))
        }
    }

    fn settings(location: Location) -> WorkerSettings {
        WorkerSettings {
            location,
            label: "Miami".to_string(),
            poll_interval: Duration::from_secs(900),
            paused: false,
            language: "en",
        }
    }

    const MIAMI: Location = Location::Coordinates {
        latitude: 25.7617,
        longitude: -80.1918,
    };

    /// A worker whose refreshes are not held back, so that tests do not wait for them.
    fn spawn(
        settings: WorkerSettings,
        shared: &SharedWeather,
        fetcher: ScriptedFetcher,
    ) -> WeatherWorker {
        WeatherWorker::spawn_with_spacing(
            settings,
            Arc::clone(shared),
            Box::new(fetcher),
            Duration::from_millis(1),
        )
        .expect("thread starts")
    }

    /// Waits until `done`, five seconds at most.
    fn wait_until(done: impl Fn() -> bool) -> bool {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if done() {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        false
    }

    fn wait_for(shared: &SharedWeather) -> Option<WeatherSnapshot> {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if let Some(snapshot) = lock(shared).clone() {
                return Some(snapshot);
            }
            thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn the_worker_publishes_a_report_and_stops_at_once() {
        let (fetcher, requests) = ScriptedFetcher::new(vec![Ok(FORECAST_JSON.to_string())]);
        let shared: SharedWeather = Arc::new(Mutex::new(None));
        let worker = WeatherWorker::spawn(
            settings(Location::Coordinates {
                latitude: 25.7617,
                longitude: -80.1918,
            }),
            Arc::clone(&shared),
            Box::new(fetcher),
        )
        .expect("thread starts");

        let snapshot = wait_for(&shared).expect("a report within 5 s");
        assert_eq!(snapshot.weather_code, 61);
        assert_eq!(snapshot.location_name, "Miami");
        assert_eq!(
            lock(&requests).as_slice(),
            [forecast_url(25.7617, -80.1918)]
        );

        // The worker now sleeps for 15 minutes: stopping must not wait for that.
        let started = Instant::now();
        assert!(worker.stop(Duration::from_secs(5)));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn the_worker_looks_the_city_up_first() {
        let (fetcher, requests) = ScriptedFetcher::new(vec![
            Ok(GEOCODING_JSON.to_string()),
            Ok(FORECAST_JSON.to_string()),
        ]);
        let shared: SharedWeather = Arc::new(Mutex::new(None));
        let worker = WeatherWorker::spawn(
            settings(Location::City("miami".to_string())),
            Arc::clone(&shared),
            Box::new(fetcher),
        )
        .unwrap();

        let snapshot = wait_for(&shared).expect("a report within 5 s");
        assert_eq!(snapshot.location_name, "Miami");
        assert_eq!(
            lock(&requests).as_slice(),
            [
                geocoding_url("miami", "en"),
                forecast_url(25.77427, -80.19366)
            ]
        );
        assert!(worker.stop(Duration::from_secs(5)));
    }

    #[test]
    fn an_unknown_city_falls_back_to_miami() {
        let mut place = None;
        let (fetcher, requests) =
            ScriptedFetcher::new(vec![Ok("{}".to_string()), Ok(FORECAST_JSON.to_string())]);
        let snapshot = fetch_once(
            &settings(Location::City("Zzyzx".to_string())),
            &mut place,
            &fetcher,
        )
        .unwrap();
        assert_eq!(snapshot.location_name, "Miami");
        assert_eq!(
            lock(&requests)[1],
            forecast_url(DEFAULT_LATITUDE, DEFAULT_LONGITUDE)
        );
    }

    #[test]
    fn offline_keeps_the_last_report_and_the_worker_still_stops() {
        let (fetcher, _) = ScriptedFetcher::new(vec![Err(ApiError::Http("dns error".to_string()))]);
        let last = parse_forecast(FORECAST_JSON).unwrap();
        let shared: SharedWeather = Arc::new(Mutex::new(Some(last.clone())));
        let worker = WeatherWorker::spawn(
            settings(Location::Coordinates {
                latitude: 25.7617,
                longitude: -80.1918,
            }),
            Arc::clone(&shared),
            Box::new(fetcher),
        )
        .unwrap();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(lock(&shared).as_ref(), Some(&last));
        assert!(worker.stop(Duration::from_secs(5)));
    }

    #[test]
    fn a_failed_lookup_is_tried_again_next_round() {
        let mut place = None;
        let (fetcher, _) = ScriptedFetcher::new(vec![
            Err(ApiError::Http("timeout".to_string())),
            Ok(GEOCODING_JSON.to_string()),
            Ok("garbage".to_string()),
        ]);
        let city = settings(Location::City("Miami".to_string()));
        assert_eq!(
            fetch_once(&city, &mut place, &fetcher),
            Err(ApiError::Http("timeout".to_string()))
        );
        assert_eq!(place, None);
        // The lookup works, the forecast does not: the place is kept for the next round.
        assert!(matches!(
            fetch_once(&city, &mut place, &fetcher),
            Err(ApiError::Json(_))
        ));
        assert!(place.is_some());
    }

    #[test]
    fn a_paused_worker_makes_no_request_until_it_is_resumed() {
        let (fetcher, requests) = ScriptedFetcher::new(vec![Ok(FORECAST_JSON.to_string())]);
        let shared: SharedWeather = Arc::new(Mutex::new(None));
        let worker = spawn(
            WorkerSettings {
                paused: true,
                ..settings(MIAMI)
            },
            &shared,
            fetcher,
        );
        thread::sleep(Duration::from_millis(100));
        assert!(lock(&requests).is_empty(), "no request while paused");
        assert!(lock(&shared).is_none());

        worker.set_paused(false);
        assert!(wait_for(&shared).is_some(), "resuming fetches at once");
        assert_eq!(lock(&requests).len(), 1);

        // Paused again: the report in hand is dropped, and a refresh does nothing.
        worker.set_paused(true);
        assert!(lock(&shared).is_none());
        worker.refresh();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(lock(&requests).len(), 1);
        assert!(worker.stop(Duration::from_secs(5)));
    }

    #[test]
    fn a_refresh_fetches_without_waiting_for_the_interval() {
        let (fetcher, requests) = ScriptedFetcher::new(vec![
            Ok(FORECAST_JSON.to_string()),
            Ok(FORECAST_JSON.replace("\"weather_code\": 61", "\"weather_code\": 95")),
        ]);
        let shared: SharedWeather = Arc::new(Mutex::new(None));
        let worker = spawn(settings(MIAMI), &shared, fetcher);
        assert!(wait_for(&shared).is_some());

        // The poll interval is 15 minutes: only the refresh can bring the second report.
        worker.refresh();
        assert!(wait_until(|| lock(&shared)
            .as_ref()
            .map(|s| s.weather_code)
            == Some(95)));
        assert_eq!(lock(&requests).len(), 2);
        assert!(worker.stop(Duration::from_secs(5)));
    }

    #[test]
    fn a_new_place_is_looked_up_and_fetched_at_once() {
        let (fetcher, requests) = ScriptedFetcher::new(vec![
            Ok(FORECAST_JSON.to_string()),
            Ok(GEOCODING_JSON.replace("Miami", "Tampa")),
            Ok(FORECAST_JSON.to_string()),
        ]);
        let shared: SharedWeather = Arc::new(Mutex::new(None));
        let worker = spawn(settings(MIAMI), &shared, fetcher);
        assert_eq!(
            wait_for(&shared).map(|s| s.location_name),
            Some("Miami".to_string())
        );

        // The old place's report goes at once, and the new place is searched in French.
        worker.set_location(
            Location::City("Tampa".to_string()),
            "Tampa".to_string(),
            "fr",
        );
        assert_eq!(
            wait_for(&shared).map(|s| s.location_name),
            Some("Tampa".to_string())
        );
        assert_eq!(lock(&requests)[1], geocoding_url("Tampa", "fr"));

        // The same place again changes nothing.
        worker.set_location(
            Location::City("Tampa".to_string()),
            "Tampa".to_string(),
            "fr",
        );
        thread::sleep(Duration::from_millis(100));
        assert_eq!(lock(&requests).len(), 3);
        assert!(worker.stop(Duration::from_secs(5)));
    }

    #[test]
    fn the_last_error_is_kept_for_the_menu_and_cleared_by_a_good_fetch() {
        let (fetcher, _) = ScriptedFetcher::new(vec![
            Err(ApiError::Http("dns error".to_string())),
            Ok(FORECAST_JSON.to_string()),
        ]);
        let shared: SharedWeather = Arc::new(Mutex::new(None));
        let worker = spawn(settings(MIAMI), &shared, fetcher);
        assert!(wait_until(|| worker.last_error().is_some()));
        assert_eq!(
            worker.last_error(),
            Some(ApiError::Http("dns error".to_string()))
        );

        worker.refresh();
        assert!(wait_for(&shared).is_some());
        assert_eq!(worker.last_error(), None);
        assert!(worker.stop(Duration::from_secs(5)));
    }

    #[test]
    fn a_shorter_interval_takes_effect_while_the_worker_sleeps() {
        let (fetcher, requests) = ScriptedFetcher::new(vec![
            Ok(FORECAST_JSON.to_string()),
            Ok(FORECAST_JSON.to_string()),
        ]);
        let shared: SharedWeather = Arc::new(Mutex::new(None));
        let worker = spawn(settings(MIAMI), &shared, fetcher);
        assert!(wait_for(&shared).is_some());

        worker.set_poll_interval(Duration::from_millis(20));
        assert!(wait_until(|| lock(&requests).len() >= 2));
        assert!(worker.stop(Duration::from_secs(5)));
    }

    #[test]
    fn stopping_wakes_a_sleeping_or_paused_worker() {
        for paused in [false, true] {
            let (fetcher, _) = ScriptedFetcher::new(vec![Ok(FORECAST_JSON.to_string())]);
            let shared: SharedWeather = Arc::new(Mutex::new(None));
            let worker = spawn(
                WorkerSettings {
                    paused,
                    ..settings(MIAMI)
                },
                &shared,
                fetcher,
            );
            thread::sleep(Duration::from_millis(50));
            let started = Instant::now();
            assert!(worker.stop(Duration::from_secs(5)));
            assert!(started.elapsed() < Duration::from_secs(2));
        }
    }

    #[test]
    fn names_from_the_city_search_are_kept_short_and_clean() {
        let long = "N".repeat(4000);
        let json = format!(
            r#"{{"results": [{{"name": "{long}", "country": "Line\nbreak\u0007 land", "latitude": 1.0, "longitude": 2.0}}]}}"#
        );
        let place = parse_geocoding(&json, "x").unwrap();
        assert_eq!(place.name.chars().count(), MAX_PLACE_CHARS);
        assert_eq!(place.country, "Linebreak land");
    }
}
