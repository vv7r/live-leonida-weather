//! Live Leonida Weather: real-world weather in GTA VI, as a VISE plugin.
//!
//! The host loads the `.asi`, calls [`vise_plugin_init`] and, on unload,
//! [`vise_plugin_shutdown`]. In between:
//!
//! - a background thread (`weather_api.rs`) asks Open-Meteo for the weather and keeps the
//!   last report in a shared slot;
//! - the host's tick (`on_tick`, on the game's script thread) hands that report to the
//!   synchronisation logic (`sync.rs`), which calls the game through `bridge.rs`.
//!
//! When the Kerosene menu is installed, it finds the same file as one of its addons
//! (`kerosene.rs`) and shows a page of settings. A row changed there changes the running
//! configuration (`Plugin::change_config`) and is written back to the settings file.
//!
//! Two rules hold everywhere: the game's threads never wait on the network or on a lock
//! another thread may hold for long, and nothing that goes wrong (no network, bad JSON,
//! an unreadable file, even a bug in this code) may take the game down. Every function
//! the host calls catches panics.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

macro_rules! log_info {
    ($($arg:tt)*) => { $crate::logger::write($crate::logger::Level::Info, format_args!($($arg)*)) };
}
macro_rules! log_warn {
    ($($arg:tt)*) => { $crate::logger::write($crate::logger::Level::Warn, format_args!($($arg)*)) };
}
macro_rules! log_error {
    ($($arg:tt)*) => { $crate::logger::write($crate::logger::Level::Error, format_args!($($arg)*)) };
}

mod bridge;
mod config;
mod i18n;
mod kerosene;
mod mapper;
mod sync;
mod vise_abi;
mod weather_api;

use bridge::ViseBridge;
use config::Config;
use i18n::Language;
use sync::{SyncEngine, SyncSettings, SyncState};
use vise_abi::{
    status_name, vise_handle_t, vise_host_api_v1, vise_plugin_info_v1, vise_status_t,
    vise_str_view_t, HostApi, MIN_HOST_ABI_MINOR, VISE_ABI_MAJOR, VISE_ERR_ABI_MISMATCH,
    VISE_ERR_INTERNAL, VISE_ERR_INVALID_ARG, VISE_LOG_INFO, VISE_LOG_WARN, VISE_OK,
};
use weather_api::{HttpFetch, SharedWeather, UreqFetcher, WeatherWorker, WorkerSettings};

const PLUGIN_NAME: &str = "Live Leonida Weather";
const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");
const PLUGIN_AUTHOR: &str = "vv7r";
pub const LOG_FILE_NAME: &str = "live_leonida_weather.log";

/// How long an unload waits for the worker thread. It normally ends within
/// milliseconds; only a request caught mid-flight on a dead network takes longer.
const WORKER_STOP_DEADLINE: Duration = Duration::from_secs(3);

/// Locks a mutex, taking it over when a panic poisoned it: the data behind every mutex
/// here stays usable, and a panic must never spread.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

// ---- Log file -----------------------------------------------------------------

mod logger {
    //! `live_leonida_weather.log`, beside the plugin. Started afresh at each load.
    //! Any thread may write; a line that cannot be written is dropped.

    use std::fmt;
    use std::fs::File;
    use std::io::{self, Write};
    use std::path::Path;
    use std::sync::Mutex;

    #[derive(Clone, Copy)]
    pub enum Level {
        Info,
        Warn,
        Error,
    }

    impl Level {
        fn tag(self) -> &'static str {
            match self {
                Level::Info => "INFO ",
                Level::Warn => "WARN ",
                Level::Error => "ERROR",
            }
        }
    }

    static LOG: Mutex<Option<File>> = Mutex::new(None);

    pub fn init(path: &Path) -> io::Result<()> {
        let file = File::create(path)?;
        *crate::lock(&LOG) = Some(file);
        Ok(())
    }

    pub fn close() {
        *crate::lock(&LOG) = None;
    }

    pub fn write(level: Level, message: fmt::Arguments<'_>) {
        // The line is built before the lock is taken: should formatting ever panic, the
        // panic hook can still log, instead of waiting on a lock this thread holds.
        let line = format!(
            "[{}] [{}] {message}\n",
            format_utc(crate::unix_now()),
            level.tag()
        );
        let mut guard = crate::lock(&LOG);
        if let Some(file) = guard.as_mut() {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
    }

    /// `2026-12-29 20:15:42Z` for a Unix time. The date is the civil-from-days
    /// algorithm of Howard Hinnant.
    pub fn format_utc(unix_seconds: i64) -> String {
        let days = unix_seconds.div_euclid(86_400);
        let seconds = unix_seconds.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_index = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_index + 2) / 5 + 1;
        let month = if month_index < 10 {
            month_index + 3
        } else {
            month_index - 9
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        format!(
            "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z",
            seconds / 3600,
            seconds % 3600 / 60,
            seconds % 60
        )
    }
}

// ---- Where the plugin lives -----------------------------------------------------

#[cfg(windows)]
mod platform {
    //! The two Win32 calls the plugin needs, declared by hand to stay free of a
    //! Windows bindings crate. Signatures as in `libloaderapi.h`.

    use std::ffi::{c_void, OsString};
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;

    const GET_MODULE_HANDLE_EX_FLAG_PIN: u32 = 0x1;
    const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x2;
    const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleExW(flags: u32, module_name: *const u16, module: *mut *mut c_void)
            -> i32;
        fn GetModuleFileNameW(module: *mut c_void, file_name: *mut u16, size: u32) -> u32;
    }

    /// Something that lives in this module's image, to find the module by.
    static ANCHOR: u8 = 0;

    fn own_module(flags: u32) -> Option<*mut c_void> {
        let mut module = std::ptr::null_mut();
        // SAFETY: with FROM_ADDRESS the "name" is an address inside the module wanted,
        // and `module` outlives the call.
        let found = unsafe {
            GetModuleHandleExW(
                flags | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                std::ptr::addr_of!(ANCHOR).cast::<u16>(),
                &mut module,
            )
        };
        (found != 0 && !module.is_null()).then_some(module)
    }

    /// The full path of this `.asi`.
    pub fn module_path() -> Option<PathBuf> {
        let module = own_module(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT)?;
        for capacity in [512_usize, 4_096, 32_768] {
            let mut buffer = vec![0_u16; capacity];
            // SAFETY: `buffer` has `capacity` elements.
            let length = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), capacity as u32) }
                as usize;
            if length == 0 {
                return None;
            }
            if length < capacity {
                return Some(PathBuf::from(OsString::from_wide(&buffer[..length])));
            }
            // The path was cut short: try a larger buffer.
        }
        None
    }

    /// Keeps this module loaded until the game exits. Used when a worker thread could
    /// not be stopped in time: its code must not be unmapped under it.
    pub fn pin_module() -> bool {
        own_module(GET_MODULE_HANDLE_EX_FLAG_PIN).is_some()
    }
}

#[cfg(not(windows))]
mod platform {
    use std::path::PathBuf;

    /// TODO: `dladdr` on Linux. Until then the files go beside the game's executable.
    pub fn module_path() -> Option<PathBuf> {
        None
    }

    pub fn pin_module() -> bool {
        false
    }
}

/// The folder the configuration and the log live in: the `.asi`'s own.
fn plugin_dir() -> PathBuf {
    platform::module_path()
        .or_else(|| std::env::current_exe().ok())
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

// ---- The plugin -----------------------------------------------------------------

/// After a setting changed in the menu, how long before the file is written: a number
/// held down in the menu changes many times a second and is written once.
const SAVE_DELAY_SECONDS: f64 = 1.0;

pub(crate) struct Plugin {
    dir: PathBuf,
    config: Config,
    bridge: ViseBridge,
    engine: SyncEngine,
    shared: SharedWeather,
    worker: Option<WeatherWorker>,
    tick: Option<vise_handle_t>,
    /// The player switched the addon off in Kerosene's Addon Settings: the mod stays
    /// quiet, whatever `enabled` says, until Kerosene starts it again.
    addon_off: bool,
    /// Seconds since a setting changed and was not written to the file yet.
    unsaved_for: Option<f64>,
    /// The language of the menu page and of the messages.
    language: Language,
    /// The settings file was there but could not be read, so the settings in use are
    /// the defaults. The player's file is put aside before it is written over.
    config_unreadable: bool,
}

impl Plugin {
    /// Whether the mod acts on the game and asks for the weather now.
    fn active(&self) -> bool {
        self.config.enabled && !self.addon_off
    }

    fn on_tick(&mut self, dt_seconds: f64) {
        let Plugin {
            bridge,
            engine,
            shared,
            ..
        } = self;
        engine.tick(dt_seconds, || lock(shared).clone(), unix_now(), bridge);

        if let Some(waited) = self.unsaved_for.as_mut() {
            if dt_seconds.is_finite() && dt_seconds > 0.0 {
                *waited += dt_seconds;
            }
            if *waited >= SAVE_DELAY_SECONDS {
                self.save_config();
            }
        }
    }

    pub(crate) fn config(&self) -> &Config {
        &self.config
    }

    /// Changes settings while the game runs (the menu). The new values are validated,
    /// take effect at once, and are written to the file a moment later.
    pub(crate) fn change_config(&mut self, change: impl FnOnce(&mut Config)) {
        let old = self.config.clone();
        change(&mut self.config);
        for warning in self.config.validate() {
            log_warn!("config: {warning}");
        }
        if self.config == old {
            return;
        }
        self.apply(Some(&old));
        self.unsaved_for = Some(0.0);
    }

    /// Kerosene stopped (`true`) or started (`false`) the addon.
    pub(crate) fn set_addon_off(&mut self, off: bool) {
        if self.addon_off != off {
            self.addon_off = off;
            log_info!(
                "Kerosene switched the addon {}",
                if off {
                    "off: the mod stays quiet"
                } else {
                    "on"
                }
            );
            self.apply(None);
        }
    }

    /// Fetches the weather now instead of at the end of the interval.
    pub(crate) fn refresh_weather(&mut self) {
        if let Some(worker) = &self.worker {
            log_info!("a weather update was asked for");
            worker.refresh();
        }
    }

    /// Sets the weather again, even though it did not change.
    pub(crate) fn reapply_weather(&mut self) {
        log_info!("the weather is applied again, as asked");
        self.engine.force_reapply();
    }

    /// Brings the engine, the bridge and the worker in line with the configuration.
    /// `old` is the configuration before a change, `None` when nothing was applied yet.
    fn apply(&mut self, old: Option<&Config>) {
        let active = self.active();
        self.engine.set_settings(SyncSettings {
            enabled: active,
            language: self.language,
            ..SyncSettings::from(&self.config)
        });

        // ViceHook searches the game's scripts for missions while someone listens: the
        // mod only listens while it needs to.
        let listen = active && self.config.pause_during_missions;
        if listen && !self.bridge.has_mission_events() {
            self.bridge.enable_mission_events();
        } else if !listen && self.bridge.has_mission_events() {
            self.bridge.disable_mission_events();
        }

        let notify = active && self.config.show_notifications;
        if notify && !self.bridge.has_notifications() {
            self.bridge.enable_notifications();
        } else if !notify && self.bridge.has_notifications() {
            self.bridge.disable_notifications();
        }

        if let Some(old) = old {
            if old.weather_names != self.config.weather_names {
                self.bridge
                    .set_weather_names(self.config.weather_names.clone());
                self.engine.force_reapply();
            }
        }

        if let Some(worker) = &self.worker {
            worker.set_poll_interval(self.config.poll_interval());
            // Changes nothing when the place and the language are the ones it has.
            if worker.set_location(
                self.config.location(),
                self.config.location_label(),
                self.language.code(),
            ) {
                log_info!("config: the place is now {}", self.config.location_label());
            }
            worker.set_paused(!active);
        }
    }

    fn save_config(&mut self) {
        self.unsaved_for = None;
        let path = self.dir.join(config::CONFIG_FILE_NAME);
        if self.config_unreadable {
            // The file has a mistake the player may want to repair: keep it.
            let aside = path.with_extension("toml.unreadable");
            match std::fs::copy(&path, &aside) {
                Ok(_) => log_warn!(
                    "config: the file could not be read at load; it is kept as {}",
                    aside.display()
                ),
                Err(error) => {
                    log_warn!(
                        "config: {} could not be put aside ({error}): the settings are not saved",
                        path.display()
                    );
                    return;
                }
            }
            self.config_unreadable = false;
        }
        match config::save(&path, &self.config) {
            Ok(()) => log_info!("config: saved to {}", path.display()),
            Err(error) => log_warn!("config: could not write {}: {error}", path.display()),
        }
    }

    pub(crate) fn language(&self) -> Language {
        self.language
    }

    /// Finds the language again: Kerosene's may have changed since the plugin loaded.
    pub(crate) fn refresh_language(&mut self) {
        let language = i18n::detect(&self.config.language, &self.dir);
        if language != self.language {
            self.language = language;
            log_info!("language: {}", language.name());
            self.apply(None);
        }
    }

    /// One line on what the mod is doing, for the menu.
    pub(crate) fn status_line(&self) -> String {
        let language = self.language;
        if !self.config.enabled {
            return language.status_off().to_string();
        }
        match self.engine.state() {
            SyncState::SuspendedForMission => language.status_paused_for_mission().to_string(),
            SyncState::Active => match self.engine.applied_weather() {
                Some(_) => language.status_following().to_string(),
                None => language.status_not_taken().to_string(),
            },
            SyncState::WaitingForData => {
                match self.worker.as_ref().and_then(WeatherWorker::last_error) {
                    Some(error) => language.status_failed(&error),
                    None => language.status_waiting().to_string(),
                }
            }
        }
    }

    /// The last weather report in one line, for the menu.
    pub(crate) fn weather_line(&self) -> String {
        match lock(&self.shared).as_ref() {
            Some(report) => self.language.weather_line(
                &report.location_name,
                &report.location_country,
                mapper::map_wmo_code(report.weather_code),
                report.temperature_c,
                report.wind_speed_ms * 3.6,
            ),
            None => self.language.no_report().to_string(),
        }
    }
}

/// `None` before `vise_plugin_init` and after `vise_plugin_shutdown`.
static PLUGIN: Mutex<Option<Plugin>> = Mutex::new(None);

/// Set when a tick panicked: the plugin then stays quiet until it is loaded again.
static TICK_FAULTED: AtomicBool = AtomicBool::new(false);

/// Runs `action` on the loaded plugin. `None` when there is none, or when another
/// thread holds it right now (the callers are on the game's script thread and must not
/// wait).
pub(crate) fn with_plugin<R>(action: impl FnOnce(&mut Plugin) -> R) -> Option<R> {
    let mut guard = match PLUGIN.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return None,
    };
    guard.as_mut().map(action)
}

fn fill_info(info: &mut vise_plugin_info_v1) {
    info.size = std::mem::size_of::<vise_plugin_info_v1>() as u32;
    info.abi_major = VISE_ABI_MAJOR;
    // The oldest ABI the plugin runs on. Events (1.3) and the HUD (1.4) are optional
    // and looked for at run time.
    info.abi_minor = MIN_HOST_ABI_MINOR;
    // 'static strings: the views stay valid for the life of the plugin, as asked.
    info.name = vise_str_view_t::from_str(PLUGIN_NAME);
    info.version = vise_str_view_t::from_str(PLUGIN_VERSION);
    info.author = vise_str_view_t::from_str(PLUGIN_AUTHOR);
}

/// Everything `vise_plugin_init` does, with the folder and the HTTP client passed in so
/// that tests can run it without a game or a network.
///
/// # Safety
/// `host` and `info` must be null or valid as the VISE ABI says.
unsafe fn init_plugin(
    host: *const vise_host_api_v1,
    info: *mut vise_plugin_info_v1,
    dir: &Path,
    fetcher: Box<dyn HttpFetch>,
) -> vise_status_t {
    if info.is_null() {
        return VISE_ERR_INVALID_ARG;
    }
    fill_info(&mut *info);
    if host.is_null() {
        return VISE_ERR_INVALID_ARG;
    }

    // An init without a shutdown before it: start from a clean state.
    shutdown_plugin();
    TICK_FAULTED.store(false, Ordering::Relaxed);

    let log_path = dir.join(LOG_FILE_NAME);
    let log_error = logger::init(&log_path).err();
    log_info!(
        "{PLUGIN_NAME} {PLUGIN_VERSION} loading from {}",
        dir.display()
    );

    let host_api = match HostApi::from_raw(host) {
        Ok(host_api) => host_api,
        Err(error) => {
            log_error!("cannot run on this host: {error}");
            logger::close();
            return VISE_ERR_ABI_MISMATCH;
        }
    };
    log_info!("host ABI {VISE_ABI_MAJOR}.{}", host_api.abi_minor());
    if let Some(error) = log_error {
        host_api.log(
            VISE_LOG_WARN,
            &format!(
                "[{PLUGIN_NAME}] cannot write {}: {error}",
                log_path.display()
            ),
        );
    }

    let config_path = dir.join(config::CONFIG_FILE_NAME);
    let loaded = config::load_or_create(&config_path);
    if loaded.created {
        log_info!("config: wrote the default {}", config_path.display());
    }
    for warning in &loaded.warnings {
        log_warn!("config: {warning}");
    }
    let config_unreadable = loaded.unreadable;
    let config = loaded.config;
    log_info!(
        "config: {}, {}, every {} min, {} s transitions, wind {}, time {}, pause in missions {}, notifications {}",
        on_off(config.enabled),
        config.location_label(),
        config.poll_interval_minutes,
        config.transition_seconds,
        on_off(config.sync_wind),
        on_off(config.sync_time),
        on_off(config.pause_during_missions),
        on_off(config.show_notifications)
    );

    let language = i18n::detect(&config.language, dir);
    log_info!(
        "language: {} (language = \"{}\")",
        language.name(),
        config.language
    );

    // Switched off in Kerosene's Addon Settings, Kerosene does not start the addon: the
    // mod then stays quiet from the start, as it does when switched off while running.
    let addon_off = kerosene::addon_switched_off(dir);
    if addon_off {
        log_info!("the addon is switched off in Kerosene's Addon Settings: the mod stays quiet");
    }
    let active = config.enabled && !addon_off;

    let bridge = ViseBridge::new(host_api, config.weather_names.clone());

    // Switched off, the thread still starts, paused: it makes no request, and the menu
    // can switch the mod on without a reload.
    let shared: SharedWeather = Arc::new(Mutex::new(None));
    let worker_settings = WorkerSettings {
        location: config.location(),
        label: config.location_label(),
        poll_interval: config.poll_interval(),
        paused: !active,
        language: language.code(),
    };
    let worker = match WeatherWorker::spawn(worker_settings, Arc::clone(&shared), fetcher) {
        Ok(worker) => worker,
        Err(error) => {
            log_error!("the weather thread could not start: {error}");
            bridge.host().log(
                VISE_LOG_WARN,
                &format!("[{PLUGIN_NAME}] could not start: {error}"),
            );
            logger::close();
            return VISE_ERR_INTERNAL;
        }
    };

    // A tick that comes before the plugin is stored below finds nothing and returns.
    let tick = match bridge.host().register_tick(on_tick) {
        Ok(tick) => tick,
        Err(status) => {
            log_error!("register_tick failed: {}", status_name(status));
            stop_worker(worker);
            logger::close();
            return status;
        }
    };

    bridge.host().log(
        VISE_LOG_INFO,
        &if active {
            format!(
                "[{PLUGIN_NAME}] {PLUGIN_VERSION} ready: {}, every {} min. Log: {}",
                config.location_label(),
                config.poll_interval_minutes,
                log_path.display()
            )
        } else {
            format!(
                "[{PLUGIN_NAME}] {PLUGIN_VERSION} loaded, switched off in {}",
                if addon_off {
                    "Kerosene's Addon Settings"
                } else {
                    config::CONFIG_FILE_NAME
                }
            )
        },
    );

    let mut plugin = Plugin {
        dir: dir.to_path_buf(),
        engine: SyncEngine::new(SyncSettings::from(&config)),
        config,
        bridge,
        shared,
        worker: Some(worker),
        tick: Some(tick),
        addon_off,
        config_unreadable,
        language,
        unsaved_for: None,
    };
    // Registers what the configuration asks for: mission events, notifications.
    plugin.apply(None);
    log_info!("ready");

    *lock(&PLUGIN) = Some(plugin);
    VISE_OK
}

fn on_off(value: bool) -> &'static str {
    if value {
        "on"
    } else {
        "off"
    }
}

fn stop_worker(worker: WeatherWorker) {
    if !worker.stop(WORKER_STOP_DEADLINE) {
        // The thread is inside a request that has not timed out yet. It ends by itself;
        // until then its code has to stay in memory.
        let pinned = platform::pin_module();
        log_warn!(
            "the weather thread is still in a request; {}",
            if pinned {
                "the plugin stays in memory until the game closes"
            } else {
                "it ends by itself"
            }
        );
    }
}

/// How long an unload waits for the plugin's lock. It is free unless a tick is running
/// on another thread, which takes well under a millisecond.
const PLUGIN_LOCK_DEADLINE: Duration = Duration::from_millis(500);

/// Takes the loaded plugin out, so that ticks find nothing from now on. `Err` when the
/// lock never came free.
fn take_plugin() -> Result<Option<Plugin>, ()> {
    let started = std::time::Instant::now();
    loop {
        match PLUGIN.try_lock() {
            Ok(mut guard) => return Ok(guard.take()),
            Err(TryLockError::Poisoned(poisoned)) => return Ok(poisoned.into_inner().take()),
            Err(TryLockError::WouldBlock) => {
                if started.elapsed() >= PLUGIN_LOCK_DEADLINE {
                    return Err(());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

fn shutdown_plugin() {
    let plugin = match take_plugin() {
        Ok(plugin) => plugin,
        Err(()) => {
            // A host that cuts a faulting call short above this code can leave the lock
            // held for good. Waiting for it would freeze the game at every unload, so the
            // plugin is left as it is, and its code is kept in memory for the callbacks
            // and the thread that still point into it.
            let pinned = platform::pin_module();
            log_error!(
                "the plugin's state is locked and cannot be shut down{}",
                if pinned {
                    "; the plugin stays in memory until the game closes"
                } else {
                    ""
                }
            );
            return;
        }
    };
    if let Some(mut plugin) = plugin {
        if plugin.unsaved_for.is_some() {
            plugin.save_config();
        }
        if let Some(tick) = plugin.tick.take() {
            plugin.bridge.host().unregister_tick(tick);
        }
        plugin.bridge.shutdown();
        if let Some(worker) = plugin.worker.take() {
            stop_worker(worker);
        }
        log_info!("unloaded");
    }
    logger::close();
}

/// The host's tick, on the game's script thread. Must return at once.
unsafe extern "C" fn on_tick(_user: *mut c_void, dt_seconds: f64) {
    if TICK_FAULTED.load(Ordering::Relaxed) {
        return;
    }
    let outcome = std::panic::catch_unwind(|| {
        // Never waits: when init or shutdown holds the plugin, the frame is skipped.
        with_plugin(|plugin| plugin.on_tick(dt_seconds));
    });
    if outcome.is_err() {
        TICK_FAULTED.store(true, Ordering::Relaxed);
        log_error!("internal error in the tick: the plugin stays quiet until it is loaded again");
    }
}

/// Entry point the VISE host looks for in every `.asi`.
///
/// # Safety
/// Called by the host with its table and a `vise_plugin_info_v1` to fill.
#[no_mangle]
pub unsafe extern "C" fn vise_plugin_init(
    host: *const vise_host_api_v1,
    info: *mut vise_plugin_info_v1,
) -> vise_status_t {
    let outcome = std::panic::catch_unwind(|| {
        // Panics go to the log file instead of a console nobody sees.
        std::panic::set_hook(Box::new(|panic| log_error!("internal error: {panic}")));
        // SAFETY: the host's pointers, passed on as they came.
        unsafe { init_plugin(host, info, &plugin_dir(), Box::new(UreqFetcher::new())) }
    });
    outcome.unwrap_or(VISE_ERR_INTERNAL)
}

/// Called by the host before the plugin is unloaded.
///
/// # Safety
/// Called by the host, after a `vise_plugin_init` that returned `VISE_OK`.
#[no_mangle]
pub unsafe extern "C" fn vise_plugin_shutdown(_host: *const vise_host_api_v1) {
    let _ = std::panic::catch_unwind(shutdown_plugin);
}

// ---- Test helpers ---------------------------------------------------------------

#[cfg(test)]
pub(crate) mod test_support {
    //! A folder that cleans up after itself, and a VISE host that needs no game.

    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::mem::{offset_of, size_of, MaybeUninit};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    use crate::lock;
    use crate::vise_abi::*;
    use crate::weather_api::{ApiError, HttpFetch};

    /// Held by tests that use the plugin's process-wide state (the loaded plugin, the
    /// mission flag, the notification on screen), so that they run one at a time.
    pub static GLOBAL_STATE: Mutex<()> = Mutex::new(());

    pub struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        pub fn new(name: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "live-leonida-weather-test-{}-{}-{name}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).expect("temp folder");
            Self { path }
        }

        pub fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    /// Answers every request with the same body.
    pub struct StaticFetcher(pub String);

    impl HttpFetch for StaticFetcher {
        fn get(&self, _url: &str) -> Result<String, ApiError> {
            Ok(self.0.clone())
        }
    }

    /// Answers a forecast request with one body and a geocoding request with another,
    /// and remembers the URLs asked for.
    pub struct UrlFetcher {
        forecast: String,
        geocoding: String,
        requests: std::sync::Arc<Mutex<Vec<String>>>,
    }

    impl UrlFetcher {
        pub fn new(forecast: &str, geocoding: &str) -> (Self, std::sync::Arc<Mutex<Vec<String>>>) {
            let requests = std::sync::Arc::new(Mutex::new(Vec::new()));
            let fetcher = Self {
                forecast: forecast.to_string(),
                geocoding: geocoding.to_string(),
                requests: std::sync::Arc::clone(&requests),
            };
            (fetcher, requests)
        }
    }

    impl HttpFetch for UrlFetcher {
        fn get(&self, url: &str) -> Result<String, ApiError> {
            lock(&self.requests).push(url.to_string());
            if url.starts_with(crate::weather_api::GEOCODING_ENDPOINT) {
                Ok(self.geocoding.clone())
            } else {
                Ok(self.forecast.clone())
            }
        }
    }

    #[derive(Default)]
    struct FakeState {
        natives: HashMap<String, u64>,
        resolved: Vec<String>,
        native_calls: Vec<(u64, Vec<u64>)>,
        invoke_status: vise_status_t,
        capabilities: HashMap<String, bool>,
        log: Vec<String>,
        next_handle: u32,
        tick: Option<(vise_handle_t, vise_tick_fn)>,
        events: Vec<(vise_handle_t, String, vise_event_fn)>,
        hud: Option<(vise_handle_t, vise_hud_fn)>,
        drawn_texts: Vec<String>,
        drawn_rects: usize,
    }

    impl FakeState {
        fn new_handle(&mut self) -> vise_handle_t {
            self.next_handle += 1;
            vise_handle_t {
                id: self.next_handle,
                generation: 1,
            }
        }
    }

    struct FakeInner {
        table: vise_host_api_v1,
        state: Mutex<FakeState>,
    }

    /// A VISE host table whose functions record what the plugin asks for.
    pub struct FakeHost {
        inner: Box<FakeInner>,
    }

    unsafe fn inner<'a>(ctx: *mut c_void) -> &'a FakeInner {
        &*ctx.cast::<FakeInner>()
    }

    unsafe fn view_to_string(view: vise_str_view_t) -> String {
        String::from_utf8_lossy(view.as_bytes()).into_owned()
    }

    unsafe extern "C" fn fake_log(
        ctx: *mut c_void,
        _level: vise_log_level_t,
        message: vise_str_view_t,
    ) {
        lock(&inner(ctx).state).log.push(view_to_string(message));
    }

    unsafe extern "C" fn fake_register_tick(
        ctx: *mut c_void,
        callback: vise_tick_fn,
        _user: *mut c_void,
        out_handle: *mut vise_handle_t,
    ) -> vise_status_t {
        let mut state = lock(&inner(ctx).state);
        let handle = state.new_handle();
        state.tick = Some((handle, callback));
        *out_handle = handle;
        VISE_OK
    }

    unsafe extern "C" fn fake_unregister_tick(
        ctx: *mut c_void,
        handle: vise_handle_t,
    ) -> vise_status_t {
        let mut state = lock(&inner(ctx).state);
        if state.tick.map(|(registered, _)| registered) == Some(handle) {
            state.tick = None;
        }
        VISE_OK
    }

    unsafe extern "C" fn fake_query_capability(
        ctx: *mut c_void,
        name: vise_str_view_t,
        out_present: *mut i32,
    ) -> vise_status_t {
        let state = lock(&inner(ctx).state);
        // Unknown names are VISE_OK and 0, as the header says.
        *out_present = i32::from(
            state
                .capabilities
                .get(&view_to_string(name))
                .copied()
                .unwrap_or(false),
        );
        VISE_OK
    }

    unsafe extern "C" fn fake_invoke_native(
        ctx: *mut c_void,
        native_hash: u64,
        call_ctx: *mut vise_native_ctx_v1,
    ) -> vise_status_t {
        let mut state = lock(&inner(ctx).state);
        if state.invoke_status != VISE_OK {
            return state.invoke_status;
        }
        let call = &*call_ctx;
        if call.size as usize != size_of::<vise_native_ctx_v1>() || call.flags != 0 {
            return VISE_ERR_INVALID_ARG;
        }
        state
            .native_calls
            .push((native_hash, call.args[..call.arg_count as usize].to_vec()));
        VISE_OK
    }

    unsafe extern "C" fn fake_resolve_native_name(
        ctx: *mut c_void,
        name: vise_str_view_t,
        out_hash: *mut u64,
    ) -> vise_status_t {
        let mut state = lock(&inner(ctx).state);
        let name = view_to_string(name);
        state.resolved.push(name.clone());
        match state.natives.get(&name) {
            Some(id) => {
                *out_hash = *id;
                VISE_OK
            }
            None => 6, // VISE_ERR_NOT_FOUND
        }
    }

    unsafe extern "C" fn fake_subscribe_event(
        ctx: *mut c_void,
        name: vise_str_view_t,
        callback: vise_event_fn,
        _user: *mut c_void,
        out_handle: *mut vise_handle_t,
    ) -> vise_status_t {
        let mut state = lock(&inner(ctx).state);
        let handle = state.new_handle();
        state.events.push((handle, view_to_string(name), callback));
        *out_handle = handle;
        VISE_OK
    }

    unsafe extern "C" fn fake_unsubscribe_event(
        ctx: *mut c_void,
        handle: vise_handle_t,
    ) -> vise_status_t {
        lock(&inner(ctx).state)
            .events
            .retain(|(registered, _, _)| *registered != handle);
        VISE_OK
    }

    unsafe extern "C" fn fake_register_hud(
        ctx: *mut c_void,
        callback: vise_hud_fn,
        _user: *mut c_void,
        out_handle: *mut vise_handle_t,
    ) -> vise_status_t {
        let mut state = lock(&inner(ctx).state);
        let handle = state.new_handle();
        state.hud = Some((handle, callback));
        *out_handle = handle;
        VISE_OK
    }

    unsafe extern "C" fn fake_unregister_hud(
        ctx: *mut c_void,
        handle: vise_handle_t,
    ) -> vise_status_t {
        let mut state = lock(&inner(ctx).state);
        if state.hud.map(|(registered, _)| registered) == Some(handle) {
            state.hud = None;
        }
        VISE_OK
    }

    #[allow(clippy::too_many_arguments)]
    unsafe extern "C" fn fake_draw_rect(
        ctx: *mut c_void,
        _x: f32,
        _y: f32,
        _w: f32,
        _h: f32,
        _r: f32,
        _g: f32,
        _b: f32,
        _a: f32,
        _rounding: f32,
    ) {
        lock(&inner(ctx).state).drawn_rects += 1;
    }

    #[allow(clippy::too_many_arguments)]
    unsafe extern "C" fn fake_draw_text(
        ctx: *mut c_void,
        _x: f32,
        _y: f32,
        text: vise_str_view_t,
        _font_scale: f32,
        _r: f32,
        _g: f32,
        _b: f32,
        _a: f32,
        _align: i32,
    ) {
        lock(&inner(ctx).state)
            .drawn_texts
            .push(view_to_string(text));
    }

    unsafe extern "C" fn fake_measure_text(
        _ctx: *mut c_void,
        text: vise_str_view_t,
        font_scale: f32,
        out_width: *mut f32,
        out_height: *mut f32,
    ) {
        *out_width = text.len as f32 * 8.0 * font_scale;
        *out_height = 18.0 * font_scale;
    }

    impl FakeHost {
        /// A host at ABI 1.8 that knows the three natives the plugin uses, by the ids
        /// sdk/inc/natives.h gives them.
        pub fn new() -> Self {
            Self::with_abi_minor(8)
        }

        /// A host of an older ABI: its table stops where that ABI's did.
        pub fn with_abi_minor(abi_minor: u16) -> Self {
            // SAFETY: all-zero is a valid table.
            let mut table: vise_host_api_v1 = unsafe { MaybeUninit::zeroed().assume_init() };
            table.abi_major = VISE_ABI_MAJOR;
            table.abi_minor = abi_minor;
            table.log = Some(fake_log);
            table.register_tick = Some(fake_register_tick);
            table.unregister_tick = Some(fake_unregister_tick);
            table.query_capability = Some(fake_query_capability);
            table.invoke_native = Some(fake_invoke_native);
            table.resolve_native_name = Some(fake_resolve_native_name);
            let mut size = offset_of!(vise_host_api_v1, is_menu_open);
            if abi_minor >= 2 {
                size = offset_of!(vise_host_api_v1, subscribe_event);
            }
            if abi_minor >= 3 {
                table.subscribe_event = Some(fake_subscribe_event);
                table.unsubscribe_event = Some(fake_unsubscribe_event);
                size = offset_of!(vise_host_api_v1, register_script);
            }
            if abi_minor >= 4 {
                table.register_hud = Some(fake_register_hud);
                table.unregister_hud = Some(fake_unregister_hud);
                size = offset_of!(vise_host_api_v1, register_pause_entry);
            }
            if abi_minor >= 7 {
                size = size_of::<vise_host_api_v1>();
            }
            table.size = size as u32;

            let mut state = FakeState::default();
            for (name, id) in [
                ("MISC::SET_WEATHER_TYPE", 0x01F6_A4A5_A6E8_B0E5_u64),
                ("MISC::SET_WIND_SPEED", 0x23FB_5660_2FF3_D27D),
                ("CLOCK::SET_CLOCK_TIME", 0x04D2_1127_C5AD_3A60),
                ("MISC::CLEAR_WEATHER_TYPE_PERSIST", 0xECE1_B516_27A2_01A3),
            ] {
                state.natives.insert(name.to_string(), id);
            }
            state
                .capabilities
                .insert("overlay_draw".to_string(), abi_minor >= 4);

            let mut inner = Box::new(FakeInner {
                table,
                state: Mutex::new(state),
            });
            let ctx: *mut FakeInner = &mut *inner;
            inner.table.ctx = ctx.cast();
            Self { inner }
        }

        pub fn raw(&self) -> *const vise_host_api_v1 {
            &self.inner.table
        }

        pub fn host_api(&self) -> HostApi {
            // SAFETY: the table is a valid one, and it lives as long as `self`.
            unsafe { HostApi::from_raw(self.raw()) }.expect("the fake host is a valid host")
        }

        pub fn native_calls(&self) -> Vec<(u64, Vec<u64>)> {
            lock(&self.inner.state).native_calls.clone()
        }

        pub fn resolved_names(&self) -> Vec<String> {
            lock(&self.inner.state).resolved.clone()
        }

        pub fn forget_native(&self, name: &str) {
            lock(&self.inner.state).natives.remove(name);
        }

        pub fn learn_native(&self, name: &str, id: u64) {
            lock(&self.inner.state).natives.insert(name.to_string(), id);
        }

        pub fn fail_invokes_with(&self, status: vise_status_t) {
            lock(&self.inner.state).invoke_status = status;
        }

        pub fn set_capability(&self, name: &str, present: bool) {
            lock(&self.inner.state)
                .capabilities
                .insert(name.to_string(), present);
        }

        pub fn log_lines(&self) -> Vec<String> {
            lock(&self.inner.state).log.clone()
        }

        pub fn has_tick(&self) -> bool {
            lock(&self.inner.state).tick.is_some()
        }

        pub fn has_hud(&self) -> bool {
            lock(&self.inner.state).hud.is_some()
        }

        /// Runs the registered tick, as the host does every frame. `false` without one.
        pub fn run_tick(&self, dt_seconds: f64) -> bool {
            let tick = lock(&self.inner.state).tick;
            match tick {
                Some((_, callback)) => {
                    // SAFETY: the callback is the plugin's tick function.
                    unsafe { callback(std::ptr::null_mut(), dt_seconds) };
                    true
                }
                None => false,
            }
        }

        pub fn subscribed_events(&self) -> Vec<String> {
            lock(&self.inner.state)
                .events
                .iter()
                .map(|(_, name, _)| name.clone())
                .collect()
        }

        /// Delivers an event to the callbacks subscribed to its name.
        pub fn emit_event(&self, name: &str) {
            let callbacks: Vec<vise_event_fn> = lock(&self.inner.state)
                .events
                .iter()
                .filter(|(_, subscribed, _)| subscribed == name || subscribed == "*")
                .map(|(_, _, callback)| *callback)
                .collect();
            for callback in callbacks {
                // SAFETY: both views are valid for the duration of the call.
                unsafe {
                    callback(
                        std::ptr::null_mut(),
                        vise_str_view_t::from_str(name),
                        vise_str_view_t::from_str("{}"),
                    )
                };
            }
        }

        /// Runs the HUD callback once, as the overlay does every frame.
        pub fn render_hud(&self, width: f32, height: f32) {
            let hud = lock(&self.inner.state).hud;
            let Some((_, callback)) = hud else {
                return;
            };
            let draw = vise_draw_api_v1 {
                size: size_of::<vise_draw_api_v1>() as u32,
                ctx: self.inner.table.ctx,
                viewport_width: width,
                viewport_height: height,
                draw_rect: Some(fake_draw_rect),
                draw_rect_outline: std::ptr::null(),
                draw_line: std::ptr::null(),
                draw_text: Some(fake_draw_text),
                measure_text: Some(fake_measure_text),
                draw_text_px: std::ptr::null(),
                measure_text_px: std::ptr::null(),
            };
            // SAFETY: `draw` is a full table that outlives the call.
            unsafe { callback(std::ptr::null_mut(), &draw) };
        }

        pub fn drawn_texts(&self) -> Vec<String> {
            lock(&self.inner.state).drawn_texts.clone()
        }

        pub fn drawn_rects(&self) -> usize {
            lock(&self.inner.state).drawn_rects
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapper::joaat;
    use crate::test_support::{FakeHost, StaticFetcher, TempDir, GLOBAL_STATE};
    use std::mem::MaybeUninit;
    use std::time::Instant;

    const FORECAST_RAIN: &str = r#"{"utc_offset_seconds": -18000,
        "current_units": {"wind_speed_10m": "km/h"},
        "current": {"time": "2026-12-29T15:45", "weather_code": 61, "temperature_2m": 24.6,
                    "cloud_cover": 88, "wind_speed_10m": 18.0, "wind_direction_10m": 61, "is_day": 1}}"#;

    const SET_WEATHER_TYPE: u64 = 0x01F6_A4A5_A6E8_B0E5;
    const SET_WIND_SPEED: u64 = 0x23FB_5660_2FF3_D27D;

    fn empty_info() -> vise_plugin_info_v1 {
        // SAFETY: all-zero is a valid (empty) info struct.
        unsafe { MaybeUninit::zeroed().assume_init() }
    }

    fn view_text(view: vise_str_view_t) -> String {
        // SAFETY: the plugin's info views point at 'static strings.
        String::from_utf8_lossy(unsafe { view.as_bytes() }).into_owned()
    }

    /// Ticks the plugin until `done`, five seconds at most.
    fn tick_until(fake: &FakeHost, done: impl Fn() -> bool) -> bool {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            fake.run_tick(1.0);
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn the_plugin_loads_follows_the_weather_and_unloads() {
        let _guard = lock(&GLOBAL_STATE);
        let dir = TempDir::new("lifecycle");
        let fake = FakeHost::new();
        let mut info = empty_info();

        let status = unsafe {
            init_plugin(
                fake.raw(),
                &mut info,
                dir.path(),
                Box::new(StaticFetcher(FORECAST_RAIN.to_string())),
            )
        };
        assert_eq!(status, VISE_OK);

        // What the host is told about the plugin.
        assert_eq!(
            info.size as usize,
            std::mem::size_of::<vise_plugin_info_v1>()
        );
        assert_eq!((info.abi_major, info.abi_minor), (1, 1));
        assert_eq!(view_text(info.name), "Live Leonida Weather");
        assert_eq!(view_text(info.version), env!("CARGO_PKG_VERSION"));

        // The files beside the plugin.
        let config_path = dir.path().join(config::CONFIG_FILE_NAME);
        assert_eq!(
            std::fs::read_to_string(&config_path).unwrap(),
            config::default_toml()
        );
        assert!(dir.path().join(LOG_FILE_NAME).exists());

        // What it registered with the host.
        assert!(fake.has_tick());
        assert!(fake.has_hud());
        assert_eq!(
            fake.subscribed_events(),
            vec!["mission_started", "mission_ended"]
        );

        // The worker fetches, the tick applies: rain, with the 45 s transition, and wind.
        assert!(
            tick_until(&fake, || fake.native_calls().len() >= 2),
            "weather applied within 5 s"
        );
        let calls = fake.native_calls();
        assert_eq!(
            calls[0],
            (
                SET_WEATHER_TYPE,
                vec![
                    u64::from(joaat("am_rain")),
                    1,
                    0,
                    1,
                    u64::from(45.0_f32.to_bits()),
                    0,
                    0
                ]
            )
        );
        assert_eq!(
            calls[1],
            (SET_WIND_SPEED, vec![u64::from(5.0_f32.to_bits())])
        );

        // More ticks with the same weather: no more calls.
        for _ in 0..20 {
            fake.run_tick(1.0);
        }
        assert_eq!(fake.native_calls().len(), 2);

        // The player is told once.
        fake.render_hud(1920.0, 1080.0);
        assert_eq!(
            fake.drawn_texts(),
            vec!["Miami: Rain, 25\u{00B0}C".to_string()]
        );

        // A mission holds the weather, its end puts it back.
        fake.emit_event("mission_started");
        for _ in 0..5 {
            fake.run_tick(1.0);
        }
        assert_eq!(fake.native_calls().len(), 2);
        fake.emit_event("mission_ended");
        fake.run_tick(1.0);
        let calls = fake.native_calls();
        assert_eq!(calls.len(), 4);
        assert_eq!(calls[2].0, SET_WEATHER_TYPE);
        assert_eq!(calls[3].0, SET_WIND_SPEED);

        // Unloading gives everything back and stops the thread.
        let started = Instant::now();
        unsafe { vise_plugin_shutdown(fake.raw()) };
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(!fake.has_tick());
        assert!(!fake.has_hud());
        assert!(fake.subscribed_events().is_empty());
        assert!(lock(&PLUGIN).is_none());

        let log = std::fs::read_to_string(dir.path().join(LOG_FILE_NAME)).unwrap();
        assert!(log.contains("weather set to Rain"), "{log}");
        assert!(log.contains("a mission started"), "{log}");
        assert!(log.contains("unloaded"), "{log}");
    }

    #[test]
    fn a_plugin_switched_off_asks_for_nothing_and_touches_nothing() {
        let _guard = lock(&GLOBAL_STATE);
        let dir = TempDir::new("disabled");
        let text = "enabled = false\n";
        std::fs::write(dir.path().join(config::CONFIG_FILE_NAME), text).unwrap();
        let fake = FakeHost::new();
        let mut info = empty_info();
        let (fetcher, requests) = test_support::UrlFetcher::new(FORECAST_RAIN, "{}");

        let status = unsafe { init_plugin(fake.raw(), &mut info, dir.path(), Box::new(fetcher)) };
        assert_eq!(status, VISE_OK);
        // It stays loaded, so that the menu can switch it on, but does nothing.
        assert!(fake.has_tick());
        assert!(!fake.has_hud());
        assert!(fake.subscribed_events().is_empty());
        assert!(fake
            .log_lines()
            .iter()
            .any(|line| line.contains("switched off")));

        for _ in 0..5 {
            fake.run_tick(1.0);
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(lock(&requests).is_empty(), "no request is made");
        assert!(fake.native_calls().is_empty());

        unsafe { vise_plugin_shutdown(fake.raw()) };
        // The player's file is as they wrote it.
        assert_eq!(
            std::fs::read_to_string(dir.path().join(config::CONFIG_FILE_NAME)).unwrap(),
            text
        );
    }

    #[test]
    fn options_switched_off_are_not_registered() {
        let _guard = lock(&GLOBAL_STATE);
        let dir = TempDir::new("options");
        std::fs::write(
            dir.path().join(config::CONFIG_FILE_NAME),
            "pause_during_missions = false\nshow_notifications = false\nsync_wind = false\n",
        )
        .unwrap();
        let fake = FakeHost::new();
        let mut info = empty_info();

        let status = unsafe {
            init_plugin(
                fake.raw(),
                &mut info,
                dir.path(),
                Box::new(StaticFetcher(FORECAST_RAIN.to_string())),
            )
        };
        assert_eq!(status, VISE_OK);
        // No mission events: ViceHook searches for missions only while someone listens.
        assert!(fake.subscribed_events().is_empty());
        assert!(!fake.has_hud());

        assert!(tick_until(&fake, || !fake.native_calls().is_empty()));
        fake.run_tick(1.0);
        let calls = fake.native_calls();
        assert_eq!(calls.len(), 1, "weather only, no wind");
        assert_eq!(calls[0].0, SET_WEATHER_TYPE);
        // Nothing is shown and nothing is said: the host's log has the start line only.
        fake.render_hud(1920.0, 1080.0);
        assert!(fake.drawn_texts().is_empty());
        assert!(!fake
            .log_lines()
            .iter()
            .any(|line| line.contains("Miami: Rain")));

        unsafe { vise_plugin_shutdown(fake.raw()) };
    }

    #[test]
    fn an_old_host_still_gets_the_weather() {
        let _guard = lock(&GLOBAL_STATE);
        let dir = TempDir::new("abi-1-1");
        let fake = FakeHost::with_abi_minor(1);
        let mut info = empty_info();

        let status = unsafe {
            init_plugin(
                fake.raw(),
                &mut info,
                dir.path(),
                Box::new(StaticFetcher(FORECAST_RAIN.to_string())),
            )
        };
        assert_eq!(status, VISE_OK);
        assert!(fake.has_tick());
        assert!(!fake.has_hud());
        assert!(tick_until(&fake, || !fake.native_calls().is_empty()));
        assert_eq!(fake.native_calls()[0].0, SET_WEATHER_TYPE);

        unsafe { vise_plugin_shutdown(fake.raw()) };
    }

    #[test]
    fn bad_arguments_and_hosts_are_refused_without_a_crash() {
        let _guard = lock(&GLOBAL_STATE);
        let dir = TempDir::new("refused");
        let fetcher = || Box::new(StaticFetcher(String::new()));
        let fake = FakeHost::new();
        let mut info = empty_info();

        unsafe {
            assert_eq!(
                init_plugin(fake.raw(), std::ptr::null_mut(), dir.path(), fetcher()),
                VISE_ERR_INVALID_ARG
            );
            assert_eq!(
                init_plugin(std::ptr::null(), &mut info, dir.path(), fetcher()),
                VISE_ERR_INVALID_ARG
            );
            // The info is filled even then.
            assert_eq!(view_text(info.name), "Live Leonida Weather");

            let old = FakeHost::with_abi_minor(0);
            assert_eq!(
                init_plugin(old.raw(), &mut info, dir.path(), fetcher()),
                VISE_ERR_ABI_MISMATCH
            );
            assert!(!old.has_tick());

            // A shutdown with nothing loaded, and a tick with nothing loaded.
            vise_plugin_shutdown(std::ptr::null());
            on_tick(std::ptr::null_mut(), 0.016);
        }
        assert!(lock(&PLUGIN).is_none());
    }

    #[test]
    fn a_folder_that_cannot_be_written_does_not_stop_the_plugin() {
        let _guard = lock(&GLOBAL_STATE);
        let dir = TempDir::new("no-folder");
        let missing = dir.path().join("gone");
        let fake = FakeHost::new();
        let mut info = empty_info();

        let status = unsafe {
            init_plugin(
                fake.raw(),
                &mut info,
                &missing,
                Box::new(StaticFetcher(FORECAST_RAIN.to_string())),
            )
        };
        assert_eq!(status, VISE_OK);
        assert!(fake
            .log_lines()
            .iter()
            .any(|line| line.contains("cannot write")));
        // No log, no config file: the defaults still drive the game.
        assert!(tick_until(&fake, || !fake.native_calls().is_empty()));

        unsafe { vise_plugin_shutdown(fake.raw()) };
    }

    #[test]
    fn log_timestamps_are_utc_dates() {
        assert_eq!(logger::format_utc(0), "1970-01-01 00:00:00Z");
        assert_eq!(logger::format_utc(1_700_000_000), "2023-11-14 22:13:20Z");
        assert_eq!(logger::format_utc(1_782_934_215), "2026-07-01 19:30:15Z");
        // 29 February of a leap year, and the day after.
        assert_eq!(logger::format_utc(1_709_164_800), "2024-02-29 00:00:00Z");
        assert_eq!(logger::format_utc(1_709_251_200), "2024-03-01 00:00:00Z");
        assert_eq!(logger::format_utc(-1), "1969-12-31 23:59:59Z");
    }

    #[test]
    fn the_plugin_folder_is_found() {
        let dir = plugin_dir();
        assert!(dir.is_dir(), "{}", dir.display());
    }
}
