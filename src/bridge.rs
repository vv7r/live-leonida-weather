//! Everything that touches the game goes through [`GameBridge`].
//!
//! The synchronisation logic (`sync.rs`) only knows the trait, so it is tested against
//! [`mock::MockGameBridge`]. [`ViseBridge`] is the real adapter: it calls the game
//! through the VISE host table (`vise_abi.rs`).
//!
//! # Where each call comes from
//!
//! Natives are never called by a hard-coded id. Their ids belong to one game build, so
//! the bridge asks the host for them by name with `resolve_native_name`, and a name the
//! host does not know switches that one feature off with a line in the log.
//!
//! | Bridge call | Native | Standing in ViceHook's native table |
//! |---|---|---|
//! | `set_weather_transition` | `MISC::SET_WEATHER_TYPE` (7 cells) | verified in game |
//! | `release_weather` | `MISC::CLEAR_WEATHER_TYPE_PERSIST` (0 cells) | name corroborated |
//! | `set_clock` | `CLOCK::SET_CLOCK_TIME` (4 cells) | verified in game |
//! | `set_wind` | `MISC::SET_WIND_SPEED` (1 cell) | name corroborated |
//!
//! The weather calls were tried in the game through ViceHook's console on 2026-12-30
//! (build 1.0.2.1); the comments on each one below say what was seen.
//!
//! `is_mission_active` uses the host events `mission_started` and `mission_ended`, and
//! `show_notification` draws with the host's HUD callback: the VISE ABI has no
//! notification call of its own.

use std::ffi::c_void;
use std::fmt;
use std::mem::{offset_of, size_of, MaybeUninit};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use crate::config::WeatherNames;
use crate::lock;
use crate::mapper::{joaat, GameWeather, WindTarget};
use crate::vise_abi::{
    status_name, vise_draw_api_v1, vise_handle_t, vise_status_t, vise_str_view_t, HostApi,
    VISE_LOG_INFO, VISE_TEXT_ALIGN_LEFT,
};

/// Why a bridge call did nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeError {
    /// A value the game would not take.
    InvalidArgument(&'static str),
    /// The host's native map has no native of that name.
    NativeNotFound {
        name: &'static str,
        status: vise_status_t,
    },
    /// The host refused the call.
    Host {
        call: &'static str,
        status: vise_status_t,
    },
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BridgeError::InvalidArgument(what) => write!(f, "invalid argument: {what}"),
            BridgeError::NativeNotFound { name, status } => {
                write!(
                    f,
                    "the host does not know the native {name} ({})",
                    status_name(*status)
                )
            }
            BridgeError::Host { call, status } => {
                write!(f, "{call} failed: {}", status_name(*status))
            }
        }
    }
}

/// The game, as the synchronisation logic sees it.
///
/// Every method is called on the game's script tick thread.
pub trait GameBridge {
    /// Starts a change to `weather` that takes `transition_seconds` (0: at once). The
    /// weather then stays: the game's own weather cycle waits.
    fn set_weather_transition(
        &mut self,
        weather: GameWeather,
        transition_seconds: f32,
    ) -> Result<(), BridgeError>;

    /// Hands the weather back to the game's own cycle.
    fn release_weather(&mut self) -> Result<(), BridgeError>;

    /// Sets the wind.
    fn set_wind(&mut self, wind: WindTarget) -> Result<(), BridgeError>;

    /// Sets the game clock to a time of day.
    fn set_clock(&mut self, hour: u8, minute: u8, second: u8) -> Result<(), BridgeError>;

    /// Whether a story mission is running now.
    fn is_mission_active(&self) -> bool;

    /// Shows a short message to the player.
    fn show_notification(&mut self, text: &str);
}

// ---- Script stack cells -----------------------------------------------------
// One native argument is one 8-byte cell: the value's bytes at the low end and zeros
// above, exactly as ViceHook's `vh::push` builds them (sdk/inc/nativecaller.h).

fn cell_hash(hash: u32) -> u64 {
    u64::from(hash)
}

fn cell_bool(value: bool) -> u64 {
    u64::from(value)
}

fn cell_int(value: i32) -> u64 {
    u64::from(value as u32)
}

fn cell_float(value: f32) -> u64 {
    u64::from(value.to_bits())
}

/// The shortest change the game takes. `SET_WEATHER_TYPE` with a time of 0 does nothing
/// at all on game build 1.0.2.1 (seen in game: the call returns and the weather stays as
/// it was), while 0.1 s changes it at once. "At once" is therefore this long.
pub const MIN_TRANSITION_SECONDS: f32 = 0.2;

/// A native looked up by name, at its first use.
struct NativeSlot {
    name: &'static str,
    id: Option<u64>,
}

impl NativeSlot {
    const fn new(name: &'static str) -> Self {
        Self { name, id: None }
    }

    /// The native's id. A name the host does not know is asked for again at the next
    /// call: the host may load its native map after the plugin.
    fn resolve(&mut self, host: &HostApi) -> Result<u64, BridgeError> {
        if let Some(id) = self.id {
            return Ok(id);
        }
        match host.resolve_native(self.name) {
            Ok(id) if id != 0 => {
                log_info!("bridge: {} is native 0x{id:016X}", self.name);
                self.id = Some(id);
                Ok(id)
            }
            Ok(_) => Err(BridgeError::NativeNotFound {
                name: self.name,
                status: 6,
            }),
            Err(status) => Err(BridgeError::NativeNotFound {
                name: self.name,
                status,
            }),
        }
    }
}

// ---- State shared with host callbacks ---------------------------------------
// The event and HUD callbacks get no `self`, and the HUD one runs on the overlay
// render thread. What they share with the bridge lives here.

/// Set by the `mission_started` / `mission_ended` host events.
static MISSION_ACTIVE: AtomicBool = AtomicBool::new(false);

/// The message on screen, if any.
static TOAST: Mutex<Option<Toast>> = Mutex::new(None);

struct Toast {
    text: String,
    shown_at: Instant,
}

const TOAST_SECONDS: f32 = 6.0;
const TOAST_FADE_IN_SECONDS: f32 = 0.25;
const TOAST_FADE_OUT_SECONDS: f32 = 1.0;

const EVENT_MISSION_STARTED: &str = "mission_started";
const EVENT_MISSION_ENDED: &str = "mission_ended";

unsafe extern "C" fn on_mission_event(
    _user: *mut c_void,
    name: vise_str_view_t,
    _payload_json: vise_str_view_t,
) {
    // Nothing here can panic; the guard is for the day someone adds something that can.
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: the host passes a view that is valid for the duration of this call.
        let name = unsafe { name.as_bytes() };
        if name == EVENT_MISSION_STARTED.as_bytes() {
            MISSION_ACTIVE.store(true, Ordering::Relaxed);
        } else if name == EVENT_MISSION_ENDED.as_bytes() {
            MISSION_ACTIVE.store(false, Ordering::Relaxed);
        }
    });
}

/// How many HUD callbacks are running now. The callback may be on a render thread: after
/// it is unregistered, the bridge waits for this to reach zero before the plugin's code
/// can be unloaded under it.
static HUD_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_hud(_user: *mut c_void, draw: *const vise_draw_api_v1) {
    HUD_IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: the host passes its draw table, valid for the duration of this call.
        unsafe { draw_toast(draw) }
    });
    HUD_IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
}

/// Waits, a quarter of a second at most, for a HUD callback in flight to return.
fn wait_for_hud_to_finish() {
    let started = Instant::now();
    while HUD_IN_FLIGHT.load(Ordering::SeqCst) != 0
        && started.elapsed() < Duration::from_millis(250)
    {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Copies the host's draw table, as far as the host says it goes.
///
/// # Safety
/// `draw` must be null or point to a table whose `size` field says how many bytes are
/// readable.
unsafe fn read_draw_api(draw: *const vise_draw_api_v1) -> Option<vise_draw_api_v1> {
    if draw.is_null() {
        return None;
    }
    let size = std::ptr::read_unaligned(draw.cast::<u32>()) as usize;
    // Everything up to and including `measure_text` is the ABI 1.4 table.
    if size < offset_of!(vise_draw_api_v1, measure_text) + size_of::<usize>() {
        return None;
    }
    let mut table = MaybeUninit::<vise_draw_api_v1>::zeroed();
    std::ptr::copy_nonoverlapping(
        draw.cast::<u8>(),
        table.as_mut_ptr().cast::<u8>(),
        size.min(size_of::<vise_draw_api_v1>()),
    );
    // SAFETY: all-zero is valid for every field, and the prefix comes from the host.
    Some(table.assume_init())
}

/// Draws the current message, top centre, fading in and out.
///
/// # Safety
/// As [`read_draw_api`]. Called on the overlay render thread: no natives, no blocking.
unsafe fn draw_toast(draw: *const vise_draw_api_v1) {
    let Some(api) = read_draw_api(draw) else {
        return;
    };
    let (Some(draw_rect), Some(draw_text)) = (api.draw_rect, api.draw_text) else {
        return;
    };
    let (width, height) = (api.viewport_width, api.viewport_height);
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return;
    }

    // Never wait on the render thread: skip a frame instead.
    let mut guard = match TOAST.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    let Some(toast) = guard.as_ref() else {
        return;
    };
    let age = toast.shown_at.elapsed().as_secs_f32();
    if age >= TOAST_SECONDS {
        *guard = None;
        return;
    }
    let text = toast.text.clone();
    drop(guard);

    let alpha = (age / TOAST_FADE_IN_SECONDS)
        .min((TOAST_SECONDS - age) / TOAST_FADE_OUT_SECONDS)
        .clamp(0.0, 1.0);
    let scale = (height / 1080.0).clamp(0.75, 2.5);
    let view = vise_str_view_t::from_str(&text);

    let (mut text_width, mut text_height) = (0.0_f32, 0.0_f32);
    if let Some(measure_text) = api.measure_text {
        measure_text(api.ctx, view, scale, &mut text_width, &mut text_height);
    }
    if !(text_width.is_finite() && text_width > 0.0) {
        text_width = text.chars().count() as f32 * 9.0 * scale;
    }
    if !(text_height.is_finite() && text_height > 0.0) {
        text_height = 20.0 * scale;
    }

    let pad_x = text_height * 0.7;
    let pad_y = text_height * 0.4;
    let box_width = text_width + 2.0 * pad_x;
    let box_height = text_height + 2.0 * pad_y;
    let x = (width - box_width) * 0.5;
    let y = height * 0.045;
    draw_rect(
        api.ctx,
        x,
        y,
        box_width,
        box_height,
        0.06,
        0.08,
        0.10,
        0.82 * alpha,
        6.0 * scale,
    );
    draw_text(
        api.ctx,
        x + pad_x,
        y + pad_y,
        view,
        scale,
        1.0,
        1.0,
        1.0,
        alpha,
        VISE_TEXT_ALIGN_LEFT,
    );
}

// ---- The VISE adapter -------------------------------------------------------

/// [`GameBridge`] over a VISE host.
pub struct ViseBridge {
    host: HostApi,
    names: WeatherNames,
    set_weather_type: NativeSlot,
    set_wind_speed: NativeSlot,
    set_clock_time: NativeSlot,
    clear_weather_type_persist: NativeSlot,
    mission_events: Vec<vise_handle_t>,
    hud: Option<vise_handle_t>,
    wind_direction_noted: bool,
}

impl ViseBridge {
    pub fn new(host: HostApi, names: WeatherNames) -> Self {
        Self {
            host,
            names,
            set_weather_type: NativeSlot::new("MISC::SET_WEATHER_TYPE"),
            set_wind_speed: NativeSlot::new("MISC::SET_WIND_SPEED"),
            set_clock_time: NativeSlot::new("CLOCK::SET_CLOCK_TIME"),
            clear_weather_type_persist: NativeSlot::new("MISC::CLEAR_WEATHER_TYPE_PERSIST"),
            mission_events: Vec::new(),
            hud: None,
            wind_direction_noted: false,
        }
    }

    pub fn host(&self) -> &HostApi {
        &self.host
    }

    /// Starts listening for story missions. `false` when the host has no events.
    ///
    /// `mission_started` and `mission_ended` are raised by ViceHook's VISE host on game
    /// build 1.0.2.1 (sdk/inc/main.h, "Events"). ViceHook searches the game's scripts
    /// for the mission state while someone listens, so call this only when the mod
    /// needs it.
    ///
    /// TODO(bind): a host that raises no such events never reports a mission, and a
    /// mission already running when the plugin loads is not seen until the next one
    /// starts. Neither has a call in the VISE ABI to fall back on.
    pub fn enable_mission_events(&mut self) -> bool {
        MISSION_ACTIVE.store(false, Ordering::Relaxed);
        for name in [EVENT_MISSION_STARTED, EVENT_MISSION_ENDED] {
            match self.host.subscribe_event(name, on_mission_event) {
                Ok(handle) => self.mission_events.push(handle),
                Err(status) => {
                    log_warn!(
                        "bridge: the host has no `{name}` event ({}): missions will not pause the weather",
                        status_name(status)
                    );
                    self.disable_mission_events();
                    return false;
                }
            }
        }
        true
    }

    /// Whether the bridge listens for story missions now.
    pub fn has_mission_events(&self) -> bool {
        !self.mission_events.is_empty()
    }

    /// Stops listening for story missions (and so ViceHook's search for them).
    pub fn disable_mission_events(&mut self) {
        for handle in self.mission_events.drain(..) {
            self.host.unsubscribe_event(handle);
        }
        MISSION_ACTIVE.store(false, Ordering::Relaxed);
    }

    /// Starts drawing notifications. `false` when the host has no overlay: messages
    /// then go to the host's log only.
    pub fn enable_notifications(&mut self) -> bool {
        if self.hud.is_some() {
            return true;
        }
        if self.host.has_capability("overlay_draw") == Some(false) {
            log_warn!("bridge: the host has no overlay: notifications go to its log");
            return false;
        }
        match self.host.register_hud(on_hud) {
            Ok(handle) if handle.is_valid() => {
                self.hud = Some(handle);
                true
            }
            Ok(_) => {
                log_warn!("bridge: the host gave no HUD handle: notifications go to its log");
                false
            }
            Err(status) => {
                log_warn!(
                    "bridge: register_hud failed ({}): notifications go to the host's log",
                    status_name(status)
                );
                false
            }
        }
    }

    pub fn has_notifications(&self) -> bool {
        self.hud.is_some()
    }

    /// Stops drawing notifications, and takes the one on screen away.
    pub fn disable_notifications(&mut self) {
        if let Some(handle) = self.hud.take() {
            self.host.unregister_hud(handle);
            wait_for_hud_to_finish();
        }
        *lock(&TOAST) = None;
    }

    /// The game's weather type names to use from now on.
    pub fn set_weather_names(&mut self, names: WeatherNames) {
        self.names = names;
    }

    /// Gives the host back everything the bridge registered.
    pub fn shutdown(&mut self) {
        self.disable_mission_events();
        self.disable_notifications();
    }
}

impl GameBridge for ViseBridge {
    fn set_weather_transition(
        &mut self,
        weather: GameWeather,
        transition_seconds: f32,
    ) -> Result<(), BridgeError> {
        if !transition_seconds.is_finite() || transition_seconds < 0.0 {
            return Err(BridgeError::InvalidArgument("transition_seconds"));
        }
        let native = self.set_weather_type.resolve(&self.host)?;
        let weather_type = joaat(self.names.get(weather));
        // MISC::SET_WEATHER_TYPE(Hash, BOOL, BOOL, BOOL, float, BOOL, BOOL).
        // The flags are the ones ViceHook's cookbook passes (recipe 28:
        // `joaat(name), true, false, true, 0.0, false, false`). Seen in game with these
        // flags: the float is how long the change takes, in real seconds; rain fades
        // in or out over it; the weather is then the game's forced weather and stays;
        // a call made during a change replaces it; a name the game has not loaded
        // changes nothing. And a time of 0 changes nothing either, hence the minimum.
        let cells = [
            cell_hash(weather_type),
            cell_bool(true),
            cell_bool(false),
            cell_bool(true),
            cell_float(transition_seconds.max(MIN_TRANSITION_SECONDS)),
            cell_bool(false),
            cell_bool(false),
        ];
        self.host
            .invoke_native(native, &cells)
            .map_err(|status| BridgeError::Host {
                call: "MISC::SET_WEATHER_TYPE",
                status,
            })
    }

    fn release_weather(&mut self) -> Result<(), BridgeError> {
        let native = self.clear_weather_type_persist.resolve(&self.host)?;
        // MISC::CLEAR_WEATHER_TYPE_PERSIST(). Seen in game: the forced weather goes back
        // to the weather of the game's own cycle over about a minute, rain fading with
        // it. (CLEAR_OVERRIDE_WEATHER, tried first, changed nothing.)
        self.host
            .invoke_native(native, &[])
            .map_err(|status| BridgeError::Host {
                call: "MISC::CLEAR_WEATHER_TYPE_PERSIST",
                status,
            })
    }

    fn set_wind(&mut self, wind: WindTarget) -> Result<(), BridgeError> {
        if !wind.speed_ms.is_finite() || wind.speed_ms < 0.0 {
            return Err(BridgeError::InvalidArgument("wind speed"));
        }
        let native = self.set_wind_speed.resolve(&self.host)?;
        // MISC::SET_WIND_SPEED(float).
        self.host
            .invoke_native(native, &[cell_float(wind.speed_ms)])
            .map_err(|status| BridgeError::Host {
                call: "MISC::SET_WIND_SPEED",
                status,
            })?;

        // TODO(bind): wind direction. No native for it is known in GTA VI. The one the
        // native table called SET_WIND_DIRECTION sets how wet the ground is: ViceHook
        // 0.34.0 renamed it VI_SET_WETNESS_OVERRIDE. It must not be called here.
        if !self.wind_direction_noted {
            self.wind_direction_noted = true;
            log_info!(
                "bridge: wind speed set; wind direction ({:.0} deg) has no known native and is not applied",
                wind.direction_deg
            );
        }
        Ok(())
    }

    fn set_clock(&mut self, hour: u8, minute: u8, second: u8) -> Result<(), BridgeError> {
        if hour > 23 || minute > 59 || second > 59 {
            return Err(BridgeError::InvalidArgument("time of day"));
        }
        let native = self.set_clock_time.resolve(&self.host)?;
        // CLOCK::SET_CLOCK_TIME(int hours, int minutes, int seconds, BOOL), the BOOL
        // false as in ViceHook's cookbook (recipe 26).
        let cells = [
            cell_int(i32::from(hour)),
            cell_int(i32::from(minute)),
            cell_int(i32::from(second)),
            cell_bool(false),
        ];
        self.host
            .invoke_native(native, &cells)
            .map_err(|status| BridgeError::Host {
                call: "CLOCK::SET_CLOCK_TIME",
                status,
            })
    }

    fn is_mission_active(&self) -> bool {
        !self.mission_events.is_empty() && MISSION_ACTIVE.load(Ordering::Relaxed)
    }

    fn show_notification(&mut self, text: &str) {
        log_info!("notification: {text}");
        if self.hud.is_some() {
            *lock(&TOAST) = Some(Toast {
                text: text.to_string(),
                shown_at: Instant::now(),
            });
        } else {
            self.host
                .log(VISE_LOG_INFO, &format!("[Live Leonida Weather] {text}"));
        }
    }
}

#[cfg(test)]
pub mod mock {
    //! A bridge that records what it is asked to do.

    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    pub enum Call {
        Weather(GameWeather, f32),
        Wind(WindTarget),
        Clock(u8, u8, u8),
        Release,
        Notification(String),
    }

    #[derive(Default)]
    pub struct MockGameBridge {
        pub calls: Vec<Call>,
        pub mission_active: bool,
        /// When set, `set_weather_transition` fails with it.
        pub weather_error: Option<BridgeError>,
        pub wind_error: Option<BridgeError>,
        pub clock_error: Option<BridgeError>,
        pub release_error: Option<BridgeError>,
    }

    impl MockGameBridge {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn weather_calls(&self) -> Vec<(GameWeather, f32)> {
            self.calls
                .iter()
                .filter_map(|call| match call {
                    Call::Weather(weather, seconds) => Some((*weather, *seconds)),
                    _ => None,
                })
                .collect()
        }

        pub fn wind_calls(&self) -> Vec<WindTarget> {
            self.calls
                .iter()
                .filter_map(|call| match call {
                    Call::Wind(wind) => Some(*wind),
                    _ => None,
                })
                .collect()
        }

        pub fn clock_calls(&self) -> Vec<(u8, u8, u8)> {
            self.calls
                .iter()
                .filter_map(|call| match call {
                    Call::Clock(h, m, s) => Some((*h, *m, *s)),
                    _ => None,
                })
                .collect()
        }

        pub fn releases(&self) -> usize {
            self.calls
                .iter()
                .filter(|call| matches!(call, Call::Release))
                .count()
        }

        pub fn notifications(&self) -> Vec<String> {
            self.calls
                .iter()
                .filter_map(|call| match call {
                    Call::Notification(text) => Some(text.clone()),
                    _ => None,
                })
                .collect()
        }
    }

    impl GameBridge for MockGameBridge {
        fn set_weather_transition(
            &mut self,
            weather: GameWeather,
            transition_seconds: f32,
        ) -> Result<(), BridgeError> {
            if let Some(error) = &self.weather_error {
                return Err(error.clone());
            }
            self.calls.push(Call::Weather(weather, transition_seconds));
            Ok(())
        }

        fn set_wind(&mut self, wind: WindTarget) -> Result<(), BridgeError> {
            if let Some(error) = &self.wind_error {
                return Err(error.clone());
            }
            self.calls.push(Call::Wind(wind));
            Ok(())
        }

        fn release_weather(&mut self) -> Result<(), BridgeError> {
            if let Some(error) = &self.release_error {
                return Err(error.clone());
            }
            self.calls.push(Call::Release);
            Ok(())
        }

        fn set_clock(&mut self, hour: u8, minute: u8, second: u8) -> Result<(), BridgeError> {
            if let Some(error) = &self.clock_error {
                return Err(error.clone());
            }
            self.calls.push(Call::Clock(hour, minute, second));
            Ok(())
        }

        fn is_mission_active(&self) -> bool {
            self.mission_active
        }

        fn show_notification(&mut self, text: &str) {
            self.calls.push(Call::Notification(text.to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeHost, GLOBAL_STATE};

    // Ids from sdk/inc/natives.h for game build 1794606036, as the fake host's map.
    const SET_WEATHER_TYPE: u64 = 0x01F6_A4A5_A6E8_B0E5;
    const SET_WIND_SPEED: u64 = 0x23FB_5660_2FF3_D27D;
    const SET_CLOCK_TIME: u64 = 0x04D2_1127_C5AD_3A60;

    fn bridge_on(fake: &FakeHost) -> ViseBridge {
        ViseBridge::new(fake.host_api(), WeatherNames::default())
    }

    #[test]
    fn cells_are_the_value_at_the_low_end() {
        assert_eq!(cell_bool(true), 1);
        assert_eq!(cell_bool(false), 0);
        assert_eq!(cell_hash(0xCF3A_0F21), 0x0000_0000_CF3A_0F21);
        assert_eq!(cell_int(13), 13);
        assert_eq!(cell_int(-1), 0x0000_0000_FFFF_FFFF);
        assert_eq!(cell_float(45.0), 0x0000_0000_4234_0000);
        assert_eq!(cell_float(0.0), 0);
    }

    #[test]
    fn weather_is_set_with_the_cookbook_call() {
        let fake = FakeHost::new();
        let mut bridge = bridge_on(&fake);
        bridge
            .set_weather_transition(GameWeather::Thunder, 45.0)
            .unwrap();

        let calls = fake.native_calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, SET_WEATHER_TYPE);
        assert_eq!(
            calls[0].1,
            vec![
                u64::from(joaat("am_thunder_storm")),
                1,
                0,
                1,
                u64::from(45.0_f32.to_bits()),
                0,
                0
            ]
        );
        assert_eq!(
            fake.resolved_names(),
            vec!["MISC::SET_WEATHER_TYPE".to_string()]
        );

        // The id is asked for once.
        bridge
            .set_weather_transition(GameWeather::Clear, 0.0)
            .unwrap();
        assert_eq!(fake.resolved_names().len(), 1);
        // "At once" is the shortest change the game takes: it ignores a time of 0.
        assert_eq!(
            fake.native_calls()[1].1[4],
            u64::from(MIN_TRANSITION_SECONDS.to_bits())
        );
        assert_eq!(fake.native_calls()[1].1[0], u64::from(joaat("am_clear")));
    }

    #[test]
    fn weather_names_come_from_the_configuration() {
        let fake = FakeHost::new();
        let names = WeatherNames {
            rain: "am_shower".to_string(),
            ..WeatherNames::default()
        };
        let mut bridge = ViseBridge::new(fake.host_api(), names);
        bridge
            .set_weather_transition(GameWeather::Rain, 10.0)
            .unwrap();
        assert_eq!(fake.native_calls()[0].1[0], u64::from(joaat("am_shower")));
    }

    #[test]
    fn wind_sets_the_speed_only() {
        let fake = FakeHost::new();
        let mut bridge = bridge_on(&fake);
        bridge
            .set_wind(WindTarget {
                speed_ms: 6.5,
                direction_deg: 120.0,
            })
            .unwrap();
        assert_eq!(
            fake.native_calls(),
            vec![(SET_WIND_SPEED, vec![u64::from(6.5_f32.to_bits())])]
        );
        // The wetness native that used to be called SET_WIND_DIRECTION is never asked for.
        assert_eq!(
            fake.resolved_names(),
            vec!["MISC::SET_WIND_SPEED".to_string()]
        );
    }

    #[test]
    fn the_clock_is_set_and_bad_times_are_refused() {
        let fake = FakeHost::new();
        let mut bridge = bridge_on(&fake);
        bridge.set_clock(18, 30, 5).unwrap();
        assert_eq!(
            fake.native_calls(),
            vec![(SET_CLOCK_TIME, vec![18, 30, 5, 0])]
        );
        assert_eq!(
            bridge.set_clock(24, 0, 0),
            Err(BridgeError::InvalidArgument("time of day"))
        );
        assert_eq!(
            bridge.set_clock(0, 60, 0),
            Err(BridgeError::InvalidArgument("time of day"))
        );
        assert_eq!(fake.native_calls().len(), 1);
    }

    #[test]
    fn an_unknown_native_is_an_error_and_is_asked_for_again() {
        let fake = FakeHost::new();
        fake.forget_native("MISC::SET_WEATHER_TYPE");
        let mut bridge = bridge_on(&fake);
        assert_eq!(
            bridge.set_weather_transition(GameWeather::Rain, 1.0),
            Err(BridgeError::NativeNotFound {
                name: "MISC::SET_WEATHER_TYPE",
                status: 6
            })
        );
        assert!(fake.native_calls().is_empty());

        // The host's native map arrives later: the next call finds it.
        fake.learn_native("MISC::SET_WEATHER_TYPE", SET_WEATHER_TYPE);
        bridge
            .set_weather_transition(GameWeather::Rain, 1.0)
            .unwrap();
        assert_eq!(fake.native_calls().len(), 1);
    }

    #[test]
    fn a_refused_native_call_is_an_error() {
        let fake = FakeHost::new();
        fake.fail_invokes_with(7);
        let mut bridge = bridge_on(&fake);
        assert_eq!(
            bridge.set_weather_transition(GameWeather::Rain, 1.0),
            Err(BridgeError::Host {
                call: "MISC::SET_WEATHER_TYPE",
                status: 7
            })
        );
        assert_eq!(
            bridge.set_weather_transition(GameWeather::Rain, f32::NAN),
            Err(BridgeError::InvalidArgument("transition_seconds"))
        );
    }

    #[test]
    fn mission_events_switch_the_mission_state() {
        let _guard = lock(&GLOBAL_STATE);
        let fake = FakeHost::new();
        let mut bridge = bridge_on(&fake);
        assert!(!bridge.is_mission_active());

        assert!(bridge.enable_mission_events());
        assert_eq!(
            fake.subscribed_events(),
            vec!["mission_started", "mission_ended"]
        );
        assert!(!bridge.is_mission_active());

        fake.emit_event("mission_started");
        assert!(bridge.is_mission_active());
        fake.emit_event("wanted_changed");
        assert!(bridge.is_mission_active());
        fake.emit_event("mission_ended");
        assert!(!bridge.is_mission_active());

        fake.emit_event("mission_started");
        bridge.shutdown();
        assert!(!bridge.is_mission_active());
        assert!(fake.subscribed_events().is_empty());
    }

    #[test]
    fn a_host_without_events_never_reports_a_mission() {
        let _guard = lock(&GLOBAL_STATE);
        let fake = FakeHost::with_abi_minor(1);
        let mut bridge = bridge_on(&fake);
        assert!(!bridge.enable_mission_events());
        assert!(!bridge.is_mission_active());
    }

    #[test]
    fn notifications_are_drawn_by_the_hud_callback() {
        let _guard = lock(&GLOBAL_STATE);
        let fake = FakeHost::new();
        let mut bridge = bridge_on(&fake);
        assert!(bridge.enable_notifications());

        // Nothing to show: nothing drawn.
        fake.render_hud(1920.0, 1080.0);
        assert!(fake.drawn_texts().is_empty());

        bridge.show_notification("Miami: Rain, 25 C");
        fake.render_hud(1920.0, 1080.0);
        assert_eq!(fake.drawn_texts(), vec!["Miami: Rain, 25 C".to_string()]);
        assert_eq!(fake.drawn_rects(), 1);

        bridge.shutdown();
        fake.render_hud(1920.0, 1080.0);
        assert_eq!(fake.drawn_texts().len(), 1);
    }

    #[test]
    fn without_an_overlay_notifications_go_to_the_host_log() {
        let _guard = lock(&GLOBAL_STATE);
        let fake = FakeHost::new();
        fake.set_capability("overlay_draw", false);
        let mut bridge = bridge_on(&fake);
        assert!(!bridge.enable_notifications());
        bridge.show_notification("Miami: Clear, 30 C");
        assert_eq!(
            fake.log_lines(),
            vec!["[Live Leonida Weather] Miami: Clear, 30 C".to_string()]
        );
    }

    #[test]
    fn a_short_or_null_draw_table_is_ignored() {
        // SAFETY: null and a table that says it is too short are both handled.
        unsafe {
            assert!(read_draw_api(std::ptr::null()).is_none());
            let mut table: vise_draw_api_v1 = MaybeUninit::zeroed().assume_init();
            table.size = 24;
            assert!(read_draw_api(&table).is_none());
            table.size = size_of::<vise_draw_api_v1>() as u32;
            assert!(read_draw_api(&table).is_some());
            // A table with no functions draws nothing and does not crash.
            draw_toast(&table);
        }
    }

    #[test]
    fn the_weather_is_handed_back_with_clear_weather_type_persist() {
        let fake = FakeHost::new();
        let mut bridge = bridge_on(&fake);
        bridge.release_weather().unwrap();
        assert_eq!(
            fake.native_calls(),
            vec![(0xECE1_B516_27A2_01A3, Vec::<u64>::new())]
        );
        assert_eq!(
            fake.resolved_names(),
            vec!["MISC::CLEAR_WEATHER_TYPE_PERSIST".to_string()]
        );

        fake.forget_native("MISC::CLEAR_WEATHER_TYPE_PERSIST");
        let mut other = bridge_on(&fake);
        assert!(matches!(
            other.release_weather(),
            Err(BridgeError::NativeNotFound { .. })
        ));
    }
}
