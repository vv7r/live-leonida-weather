//! The mod's page in the Kerosene menu (F4 > Addons > Live Leonida Weather).
//!
//! Kerosene is a mod menu that runs on ViceHook. It finds its addons by itself: any
//! `.asi` in its folder that exports `kerosene_addon_info` and `kerosene_addon_init`. So
//! the same file is a VISE plugin (`lib.rs`) and, when Kerosene is there, an addon with a
//! page of settings. Without Kerosene nobody calls these exports and nothing changes.
//!
//! The types below are a Rust transcription of Kerosene's `kerosene_addon.h` (addon API
//! 1.3, MIT, Copyright (c) 2026 ACDevkit and the Kerosene contributors). The API table is
//! transcribed as far as the last call the page uses, which is all of addon API 1.1; a
//! layout test holds the offsets to what a C compiler gives for the header.
//!
//! A row changed in the menu changes the running configuration at once
//! (`Plugin::change_config`) and is written back to `live_leonida_weather.toml`, which
//! stays the one place the settings live.

use std::ffi::{c_char, c_void, CStr, CString};
use std::mem::{size_of, MaybeUninit};
use std::path::Path;
use std::sync::Mutex;

use crate::config::{
    Config, MAX_POLL_INTERVAL_MINUTES, MAX_TRANSITION_SECONDS, MIN_POLL_INTERVAL_MINUTES,
};
use crate::i18n::Language;
use crate::mapper::GameWeather;
use crate::{lock, with_plugin, PLUGIN_NAME, PLUGIN_VERSION};

/// The addon's id in Kerosene. Never change it: Kerosene knows the addon by it.
const ADDON_ID: &str = "moddev.liveleonidaweather";

/// A line of Kerosene's own settings (`Kerosene\settings.ini`, beside the plugin):
/// `key=value`. `None` when Kerosene is not there or has no such line.
pub(crate) fn setting(dir: &Path, key: &str) -> Option<String> {
    let bytes = std::fs::read(dir.join("Kerosene").join("settings.ini")).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    text.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| value.trim().to_string())
    })
}

/// Whether the player switched this addon off in Kerosene's Addon Settings, or all
/// addons with them. Kerosene keeps that in its settings (`addons_enabled`, and
/// `addon_disabled=id,id`, as its addon guide says) and then does not start the addon
/// at all, so the plugin has to look for itself to stay quiet from the start.
///
/// Only when Kerosene itself is installed: its folder left behind after Kerosene was
/// removed must not keep the mod off, with no menu to switch it on.
pub(crate) fn addon_switched_off(dir: &Path) -> bool {
    if !dir.join("Kerosene.asi").is_file() {
        return false;
    }
    let all_off = setting(dir, "addons_enabled").is_some_and(|value| value == "0");
    let this_off = setting(dir, "addon_disabled")
        .is_some_and(|list| list.split(',').any(|id| id.trim() == ADDON_ID));
    all_off || this_off
}

const KEROSENE_ADDON_ABI_MAJOR: u32 = 1;
/// The oldest addon API the page needs: 1.1 has events, headings and text prompts.
const ADDON_ABI_MINOR: u32 = 1;

const KEROSENE_OK: i32 = 0;
const KEROSENE_ERROR: i32 = 1;
const KEROSENE_BAD_ARG: i32 = 2;
const KEROSENE_UNSUPPORTED_ABI: i32 = 5;

const KEROSENE_BADGE_EXP: i32 = 1;
const KEROSENE_LOG_INFO: i32 = 0;
const KEROSENE_LOG_WARNING: i32 = 1;
/// "Turn Everything Off" was pressed in Kerosene's settings.
const KEROSENE_EVENT_EFFECTS_OFF: u32 = 5;
const KEROSENE_MANIFEST_MAGIC: u32 = 0x314D_414B; // "KAM1"

const KEROSENE_MAX_ID: usize = 64;
const KEROSENE_MAX_LABEL: usize = 96;
const KEROSENE_MAX_VERSION: usize = 32;

type KeroMenu = u32;
type KeroItem = u32;

type KeroActionFn = unsafe extern "C" fn(user: *mut c_void);
type KeroToggleFn = unsafe extern "C" fn(user: *mut c_void, value: i32);
type KeroIntFn = unsafe extern "C" fn(user: *mut c_void, value: i32);
type KeroStringFn = unsafe extern "C" fn(user: *mut c_void, value: *const c_char);
type KeroTextFn = unsafe extern "C" fn(user: *mut c_void, out: *mut c_char, capacity: u32);
type KeroEventFn = unsafe extern "C" fn(user: *mut c_void, event: *const KeroEventV1);

/// `KeroseneAddonInfoV1`: filled in by the addon in `kerosene_addon_info`.
#[repr(C)]
pub struct KeroseneAddonInfoV1 {
    pub size: u32,
    pub abi_major: u32,
    pub abi_minor: u32,
    pub flags: u32,
    pub id: [u8; KEROSENE_MAX_ID + 1],
    pub name: [u8; KEROSENE_MAX_LABEL + 1],
    pub version: [u8; KEROSENE_MAX_VERSION + 1],
}

/// `KeroseneAddonManifestV1`: the same, readable from the file without running it.
#[repr(C)]
pub struct KeroseneAddonManifestV1 {
    pub magic: u32,
    pub size: u32,
    pub abi_major: u32,
    pub abi_minor: u32,
    pub id: [u8; KEROSENE_MAX_ID + 1],
    pub name: [u8; KEROSENE_MAX_LABEL + 1],
    pub version: [u8; KEROSENE_MAX_VERSION + 1],
}

/// `KeroEventV1`.
#[repr(C)]
pub struct KeroEventV1 {
    pub size: u32,
    pub event_type: u32,
    pub time: f64,
    pub data: *const c_void,
    pub data_size: u32,
}

/// `add_int`'s signature: a number row with its range, step and printf format.
type AddIntFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    menu: KeroMenu,
    label: *const c_char,
    description: *const c_char,
    initial: i32,
    min: i32,
    max: i32,
    step: i32,
    format: *const c_char,
    callback: KeroIntFn,
    user: *mut c_void,
) -> KeroItem;

/// A slot of the API table the page does not call.
type Unused = *const c_void;

/// `KeroseneApiV1`, up to and including `item_set_saved` (the end of addon API 1.1).
/// Kerosene's table goes on after it; this prefix is all the page reads.
#[repr(C)]
pub struct KeroseneApiV1 {
    pub size: u32,
    pub abi_major: u32,
    pub abi_minor: u32,
    pub init_reason: u32,
    pub kerosene_major: u32,
    pub kerosene_minor: u32,
    pub kerosene_patch: u32,
    pub game_build: u32,
    pub kerosene_version: *const c_char,
    pub context: *mut c_void,

    pub register_tick: Unused,
    pub unregister_addon: Unused,
    pub post_job: Unused,

    pub menu_create:
        Option<unsafe extern "C" fn(ctx: *mut c_void, title: *const c_char) -> KeroMenu>,
    pub menu_set_visible: Unused,

    pub add_action: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            menu: KeroMenu,
            label: *const c_char,
            description: *const c_char,
            callback: KeroActionFn,
            user: *mut c_void,
        ) -> KeroItem,
    >,
    pub add_toggle: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            menu: KeroMenu,
            label: *const c_char,
            description: *const c_char,
            initial: i32,
            callback: KeroToggleFn,
            user: *mut c_void,
        ) -> KeroItem,
    >,
    pub add_int: Option<AddIntFn>,
    pub add_float: Unused,
    pub add_list: Unused,
    pub add_link: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            menu: KeroMenu,
            label: *const c_char,
            description: *const c_char,
            target: KeroMenu,
        ) -> KeroItem,
    >,
    pub add_info: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            menu: KeroMenu,
            label: *const c_char,
            description: *const c_char,
            callback: KeroTextFn,
            user: *mut c_void,
        ) -> KeroItem,
    >,

    pub item_set_label: Unused,
    pub item_set_badge:
        Option<unsafe extern "C" fn(ctx: *mut c_void, item: KeroItem, badge: i32) -> i32>,
    pub item_set_toggle:
        Option<unsafe extern "C" fn(ctx: *mut c_void, item: KeroItem, value: i32) -> i32>,
    pub item_set_int:
        Option<unsafe extern "C" fn(ctx: *mut c_void, item: KeroItem, value: i32) -> i32>,
    pub item_set_float: Unused,
    pub item_set_list: Unused,
    pub item_remove: Unused,

    pub notify: Unused,
    pub log: Option<unsafe extern "C" fn(ctx: *mut c_void, level: i32, utf8: *const c_char)>,

    // --- addon API 1.1 ---
    pub subscribe: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            event_type: u32,
            callback: KeroEventFn,
            user: *mut c_void,
        ) -> i32,
    >,
    pub unsubscribe: Unused,
    pub menu_clear: Unused,
    pub item_set_visible: Unused,
    pub item_set_description: Unused,
    pub get_data_dir: Unused,
    pub get_state: Unused,
    pub add_data: Unused,
    pub add_location: Unused,
    pub add_header: Option<
        unsafe extern "C" fn(ctx: *mut c_void, menu: KeroMenu, label: *const c_char) -> KeroItem,
    >,
    pub add_text_input: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            menu: KeroMenu,
            label: *const c_char,
            description: *const c_char,
            prompt: *const c_char,
            initial: *const c_char,
            callback: KeroStringFn,
            user: *mut c_void,
        ) -> KeroItem,
    >,
    pub item_set_text:
        Option<unsafe extern "C" fn(ctx: *mut c_void, item: KeroItem, text: *const c_char) -> i32>,
    pub item_set_saved: Unused,
}

/// A `[u8; N]` holding `text` and a closing NUL, cut to fit.
const fn fixed_text<const N: usize>(text: &str) -> [u8; N] {
    let bytes = text.as_bytes();
    let mut out = [0_u8; N];
    let mut index = 0;
    while index < bytes.len() && index + 1 < N {
        out[index] = bytes[index];
        index += 1;
    }
    out
}

/// What `KEROSENE_ADDON_MANIFEST(id, name, version, abi_minor)` makes in C: read from the
/// `.asi` file by Kerosene's tools and its Workshop, and checked against
/// `kerosene_addon_info`. The export's name is Kerosene's, hence the lower case.
#[no_mangle]
#[used]
#[allow(non_upper_case_globals)]
pub static kerosene_addon_manifest: KeroseneAddonManifestV1 = KeroseneAddonManifestV1 {
    magic: KEROSENE_MANIFEST_MAGIC,
    size: size_of::<KeroseneAddonManifestV1>() as u32,
    abi_major: KEROSENE_ADDON_ABI_MAJOR,
    abi_minor: ADDON_ABI_MINOR,
    id: fixed_text(ADDON_ID),
    name: fixed_text(PLUGIN_NAME),
    version: fixed_text(PLUGIN_VERSION),
};

/// A C string for Kerosene. A NUL inside the text would end it early, so it is dropped.
fn c_text(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

/// Writes `text` into a buffer of Kerosene's, cut at a whole character, with its NUL.
///
/// # Safety
/// `out` must be null or point to `capacity` writable bytes.
unsafe fn write_text(out: *mut c_char, capacity: u32, text: &str) {
    if out.is_null() || capacity == 0 {
        return;
    }
    let mut length = text.len().min(capacity as usize - 1);
    while !text.is_char_boundary(length) {
        length -= 1;
    }
    std::ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u8>(), length);
    *out.add(length) = 0;
}

/// A copy of the part of Kerosene's table the page uses.
struct KeroApi {
    table: KeroseneApiV1,
}

// SAFETY: plain data (integers and pointers) owned by this struct. It is kept behind a
// mutex and only used from the functions Kerosene itself calls, on its menu fiber.
unsafe impl Send for KeroApi {}

impl KeroApi {
    /// Checks and copies Kerosene's table.
    ///
    /// # Safety
    /// `api` must be null or point to a `KeroseneApiV1` whose `size` field says how many
    /// bytes are readable.
    unsafe fn from_raw(api: *const KeroseneApiV1) -> Option<Self> {
        if api.is_null() {
            return None;
        }
        let size = std::ptr::read_unaligned(api.cast::<u32>()) as usize;
        // Everything the page calls is in addon API 1.1, which ends with item_set_saved.
        if size < size_of::<KeroseneApiV1>() {
            return None;
        }
        let mut table = MaybeUninit::<KeroseneApiV1>::zeroed();
        std::ptr::copy_nonoverlapping(
            api.cast::<u8>(),
            table.as_mut_ptr().cast::<u8>(),
            size_of::<KeroseneApiV1>(),
        );
        // SAFETY: the bytes come from Kerosene's live table, which is at least this long.
        let table = table.assume_init();
        if table.abi_major != KEROSENE_ADDON_ABI_MAJOR || table.abi_minor < ADDON_ABI_MINOR {
            return None;
        }
        let complete = table.menu_create.is_some()
            && table.add_action.is_some()
            && table.add_toggle.is_some()
            && table.add_int.is_some()
            && table.add_link.is_some()
            && table.add_info.is_some()
            && table.add_header.is_some()
            && table.add_text_input.is_some();
        complete.then_some(Self { table })
    }

    fn log(&self, level: i32, text: &str) {
        if let Some(log) = self.table.log {
            let text = c_text(text);
            // SAFETY: a NUL-terminated string that outlives the call.
            unsafe { log(self.table.context, level, text.as_ptr()) };
        }
    }

    fn menu_create(&self, title: &str) -> KeroMenu {
        let Some(menu_create) = self.table.menu_create else {
            return 0;
        };
        let title = c_text(title);
        // SAFETY: as above.
        unsafe { menu_create(self.table.context, title.as_ptr()) }
    }

    fn add_header(&self, menu: KeroMenu, label: &str) -> KeroItem {
        let Some(add_header) = self.table.add_header else {
            return 0;
        };
        let label = c_text(label);
        // SAFETY: as above.
        unsafe { add_header(self.table.context, menu, label.as_ptr()) }
    }

    fn add_info(&self, menu: KeroMenu, label: &str, description: &str, row: Row) -> KeroItem {
        let Some(add_info) = self.table.add_info else {
            return 0;
        };
        let (label, description) = (c_text(label), c_text(description));
        // SAFETY: the strings outlive the call; Kerosene copies them.
        unsafe {
            add_info(
                self.table.context,
                menu,
                label.as_ptr(),
                description.as_ptr(),
                on_info,
                row.as_user(),
            )
        }
    }

    fn add_toggle(
        &self,
        menu: KeroMenu,
        label: &str,
        description: &str,
        initial: bool,
        row: Row,
    ) -> KeroItem {
        let Some(add_toggle) = self.table.add_toggle else {
            return 0;
        };
        let (label, description) = (c_text(label), c_text(description));
        // SAFETY: as above.
        unsafe {
            add_toggle(
                self.table.context,
                menu,
                label.as_ptr(),
                description.as_ptr(),
                i32::from(initial),
                on_toggle,
                row.as_user(),
            )
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_int(
        &self,
        menu: KeroMenu,
        label: &str,
        description: &str,
        initial: i32,
        range: (i32, i32),
        step: i32,
        format: &str,
        row: Row,
    ) -> KeroItem {
        let Some(add_int) = self.table.add_int else {
            return 0;
        };
        let (label, description, format) = (c_text(label), c_text(description), c_text(format));
        // SAFETY: as above.
        unsafe {
            add_int(
                self.table.context,
                menu,
                label.as_ptr(),
                description.as_ptr(),
                initial.clamp(range.0, range.1),
                range.0,
                range.1,
                step,
                format.as_ptr(),
                on_int,
                row.as_user(),
            )
        }
    }

    fn add_text_input(
        &self,
        menu: KeroMenu,
        label: &str,
        description: &str,
        prompt: &str,
        initial: &str,
        row: Row,
    ) -> KeroItem {
        let Some(add_text_input) = self.table.add_text_input else {
            return 0;
        };
        let (label, description) = (c_text(label), c_text(description));
        let (prompt, initial) = (c_text(prompt), c_text(initial));
        // SAFETY: as above.
        unsafe {
            add_text_input(
                self.table.context,
                menu,
                label.as_ptr(),
                description.as_ptr(),
                prompt.as_ptr(),
                initial.as_ptr(),
                on_text,
                row.as_user(),
            )
        }
    }

    fn add_action(&self, menu: KeroMenu, label: &str, description: &str, row: Row) -> KeroItem {
        let Some(add_action) = self.table.add_action else {
            return 0;
        };
        let (label, description) = (c_text(label), c_text(description));
        // SAFETY: as above.
        unsafe {
            add_action(
                self.table.context,
                menu,
                label.as_ptr(),
                description.as_ptr(),
                on_action,
                row.as_user(),
            )
        }
    }

    fn add_link(
        &self,
        menu: KeroMenu,
        label: &str,
        description: &str,
        target: KeroMenu,
    ) -> KeroItem {
        let Some(add_link) = self.table.add_link else {
            return 0;
        };
        let (label, description) = (c_text(label), c_text(description));
        // SAFETY: as above.
        unsafe {
            add_link(
                self.table.context,
                menu,
                label.as_ptr(),
                description.as_ptr(),
                target,
            )
        }
    }

    fn set_badge(&self, item: KeroItem, badge: i32) {
        if let (Some(item_set_badge), true) = (self.table.item_set_badge, item != 0) {
            // SAFETY: plain value arguments.
            unsafe { item_set_badge(self.table.context, item, badge) };
        }
    }

    fn set_toggle(&self, item: KeroItem, value: bool) {
        if let (Some(item_set_toggle), true) = (self.table.item_set_toggle, item != 0) {
            // SAFETY: plain value arguments.
            unsafe { item_set_toggle(self.table.context, item, i32::from(value)) };
        }
    }

    fn set_int(&self, item: KeroItem, value: i32) {
        if let (Some(item_set_int), true) = (self.table.item_set_int, item != 0) {
            // SAFETY: plain value arguments.
            unsafe { item_set_int(self.table.context, item, value) };
        }
    }

    fn set_text(&self, item: KeroItem, text: &str) {
        if let (Some(item_set_text), true) = (self.table.item_set_text, item != 0) {
            let text = c_text(text);
            // SAFETY: a NUL-terminated string that outlives the call.
            unsafe { item_set_text(self.table.context, item, text.as_ptr()) };
        }
    }

    fn subscribe(&self, event_type: u32) -> i32 {
        let Some(subscribe) = self.table.subscribe else {
            return 0;
        };
        // SAFETY: plain value arguments and a function of this module.
        unsafe {
            subscribe(
                self.table.context,
                event_type,
                on_event,
                std::ptr::null_mut(),
            )
        }
    }
}

/// Which row a callback is for. It travels as the `user` pointer of the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Enabled,
    SyncWind,
    SyncTime,
    PauseDuringMissions,
    ShowNotifications,
    PollInterval,
    Transition,
    City,
    UpdateNow,
    ApplyAgain,
    WeatherNow,
    Status,
    /// The game's weather type for one kind of weather: an index into `GameWeather::ALL`.
    WeatherName(usize),
}

const WEATHER_NAME_BASE: usize = 100;

impl Row {
    fn as_user(self) -> *mut c_void {
        let code = match self {
            Row::Enabled => 1,
            Row::SyncWind => 2,
            Row::SyncTime => 3,
            Row::PauseDuringMissions => 4,
            Row::ShowNotifications => 5,
            Row::PollInterval => 6,
            Row::Transition => 7,
            Row::City => 8,
            Row::UpdateNow => 9,
            Row::ApplyAgain => 10,
            Row::WeatherNow => 11,
            Row::Status => 12,
            Row::WeatherName(index) => WEATHER_NAME_BASE + index,
        };
        code as *mut c_void
    }

    fn from_user(user: *mut c_void) -> Option<Self> {
        Some(match user as usize {
            1 => Row::Enabled,
            2 => Row::SyncWind,
            3 => Row::SyncTime,
            4 => Row::PauseDuringMissions,
            5 => Row::ShowNotifications,
            6 => Row::PollInterval,
            7 => Row::Transition,
            8 => Row::City,
            9 => Row::UpdateNow,
            10 => Row::ApplyAgain,
            11 => Row::WeatherNow,
            12 => Row::Status,
            code if (WEATHER_NAME_BASE..WEATHER_NAME_BASE + GameWeather::ALL.len())
                .contains(&code) =>
            {
                Row::WeatherName(code - WEATHER_NAME_BASE)
            }
            _ => return None,
        })
    }
}

/// The page as built: Kerosene's table, and the rows whose value the mod may change.
struct Addon {
    api: KeroApi,
    /// The language the page was built in.
    language: Language,
    enabled: KeroItem,
    sync_wind: KeroItem,
    sync_time: KeroItem,
    pause_during_missions: KeroItem,
    show_notifications: KeroItem,
    poll_interval: KeroItem,
    transition: KeroItem,
    city: KeroItem,
    weather_names: [KeroItem; GameWeather::ALL.len()],
}

impl Addon {
    /// Shows the configuration's values on the rows. Kerosene keeps each row's value
    /// itself, so this is for what the mod changed: a value it corrected, or everything
    /// switched off.
    fn show(&self, config: &Config) {
        self.api.set_toggle(self.enabled, config.enabled);
        self.api.set_toggle(self.sync_wind, config.sync_wind);
        self.api.set_toggle(self.sync_time, config.sync_time);
        self.api
            .set_toggle(self.pause_during_missions, config.pause_during_missions);
        self.api
            .set_toggle(self.show_notifications, config.show_notifications);
        self.api
            .set_int(self.poll_interval, config.poll_interval_minutes as i32);
        self.api
            .set_int(self.transition, config.transition_seconds.round() as i32);
        self.api.set_text(self.city, &config.city);
        for (index, weather) in GameWeather::ALL.into_iter().enumerate() {
            self.api
                .set_text(self.weather_names[index], config.weather_names.get(weather));
        }
    }
}

/// `None` until Kerosene starts the addon, and after it stops it.
static ADDON: Mutex<Option<Addon>> = Mutex::new(None);

/// Changes the configuration from a row, then shows on the rows what it became.
fn change(change: impl FnOnce(&mut Config)) {
    let config = with_plugin(|plugin| {
        plugin.change_config(change);
        plugin.config().clone()
    });
    if let (Some(config), Some(addon)) = (config, lock(&ADDON).as_ref()) {
        addon.show(&config);
    }
}

unsafe extern "C" fn on_toggle(user: *mut c_void, value: i32) {
    let _ = std::panic::catch_unwind(|| {
        let on = value != 0;
        match Row::from_user(user) {
            Some(Row::Enabled) => change(|config| config.enabled = on),
            Some(Row::SyncWind) => change(|config| config.sync_wind = on),
            Some(Row::SyncTime) => change(|config| config.sync_time = on),
            Some(Row::PauseDuringMissions) => change(|config| config.pause_during_missions = on),
            Some(Row::ShowNotifications) => change(|config| config.show_notifications = on),
            _ => {}
        }
    });
}

unsafe extern "C" fn on_int(user: *mut c_void, value: i32) {
    let _ = std::panic::catch_unwind(|| match Row::from_user(user) {
        Some(Row::PollInterval) => {
            change(|config| config.poll_interval_minutes = i64::from(value));
        }
        Some(Row::Transition) => change(|config| config.transition_seconds = value as f32),
        _ => {}
    });
}

unsafe extern "C" fn on_text(user: *mut c_void, value: *const c_char) {
    let _ = std::panic::catch_unwind(|| {
        if value.is_null() {
            return;
        }
        // SAFETY: Kerosene passes the typed text, NUL-terminated, valid during the call.
        let text = unsafe { CStr::from_ptr(value) }
            .to_string_lossy()
            .into_owned();
        match Row::from_user(user) {
            // A city typed in the menu is looked up by its name: coordinates left in the
            // file would keep the weather of the old place.
            Some(Row::City) => change(|config| {
                config.city = text;
                config.latitude = None;
                config.longitude = None;
            }),
            Some(Row::WeatherName(index)) => {
                if let Some(weather) = GameWeather::ALL.get(index).copied() {
                    change(|config| config.weather_names.set(weather, text));
                }
            }
            _ => {}
        }
    });
}

unsafe extern "C" fn on_action(user: *mut c_void) {
    let _ = std::panic::catch_unwind(|| match Row::from_user(user) {
        Some(Row::UpdateNow) => {
            with_plugin(|plugin| plugin.refresh_weather());
        }
        Some(Row::ApplyAgain) => {
            with_plugin(|plugin| plugin.reapply_weather());
        }
        _ => {}
    });
}

/// A live row's text. Kerosene calls it every frame the row is on screen.
unsafe extern "C" fn on_info(user: *mut c_void, out: *mut c_char, capacity: u32) {
    let _ = std::panic::catch_unwind(|| {
        let text = match Row::from_user(user) {
            Some(Row::WeatherNow) => with_plugin(|plugin| plugin.weather_line()),
            Some(Row::Status) => with_plugin(|plugin| plugin.status_line()),
            _ => None,
        };
        let text = text.unwrap_or_else(|| {
            let language = lock(&ADDON).as_ref().map(|addon| addon.language);
            language
                .unwrap_or(Language::English)
                .not_running()
                .to_string()
        });
        // SAFETY: Kerosene's buffer, `capacity` bytes long.
        unsafe { write_text(out, capacity, &text) };
    });
}

unsafe extern "C" fn on_event(_user: *mut c_void, event: *const KeroEventV1) {
    let _ = std::panic::catch_unwind(|| {
        if event.is_null() {
            return;
        }
        // SAFETY: Kerosene passes a KeroEventV1; the type is its second field.
        let event_type = unsafe { std::ptr::addr_of!((*event).event_type).read_unaligned() };
        if event_type == KEROSENE_EVENT_EFFECTS_OFF {
            log_info!("Kerosene's Turn Everything Off: the mod is switched off");
            change(|config| config.enabled = false);
        }
    });
}

/// Builds the page, in `language`. Returns the addon, or `None` when Kerosene made no
/// page.
fn build_page(api: KeroApi, config: &Config, language: Language) -> Option<Addon> {
    let texts = language.menu();
    let page = api.menu_create(PLUGIN_NAME);
    if page == 0 {
        return None;
    }

    api.add_header(page, texts.now_header);
    api.add_info(
        page,
        texts.weather.label,
        texts.weather.description,
        Row::WeatherNow,
    );
    api.add_info(
        page,
        texts.status.label,
        texts.status.description,
        Row::Status,
    );

    api.add_header(page, texts.settings_header);
    let enabled = api.add_toggle(
        page,
        texts.enabled.label,
        texts.enabled.description,
        config.enabled,
        Row::Enabled,
    );
    let city = api.add_text_input(
        page,
        texts.city.label,
        texts.city.description,
        texts.city_prompt,
        &config.city,
        Row::City,
    );
    let poll_interval = api.add_int(
        page,
        texts.update_every.label,
        texts.update_every.description,
        config.poll_interval_minutes as i32,
        (
            MIN_POLL_INTERVAL_MINUTES as i32,
            MAX_POLL_INTERVAL_MINUTES as i32,
        ),
        5,
        "%d min",
        Row::PollInterval,
    );
    let transition = api.add_int(
        page,
        texts.change_time.label,
        texts.change_time.description,
        config.transition_seconds.round() as i32,
        (0, MAX_TRANSITION_SECONDS as i32),
        5,
        "%d s",
        Row::Transition,
    );
    // Wind and clock are marked EXP: what they do has not been checked in the game yet.
    let sync_wind = api.add_toggle(
        page,
        texts.wind.label,
        texts.wind.description,
        config.sync_wind,
        Row::SyncWind,
    );
    api.set_badge(sync_wind, KEROSENE_BADGE_EXP);
    let sync_time = api.add_toggle(
        page,
        texts.clock.label,
        texts.clock.description,
        config.sync_time,
        Row::SyncTime,
    );
    api.set_badge(sync_time, KEROSENE_BADGE_EXP);
    let pause_during_missions = api.add_toggle(
        page,
        texts.pause_during_missions.label,
        texts.pause_during_missions.description,
        config.pause_during_missions,
        Row::PauseDuringMissions,
    );
    let show_notifications = api.add_toggle(
        page,
        texts.notifications.label,
        texts.notifications.description,
        config.show_notifications,
        Row::ShowNotifications,
    );

    api.add_header(page, texts.actions_header);
    api.add_action(
        page,
        texts.update_now.label,
        texts.update_now.description,
        Row::UpdateNow,
    );
    api.add_action(
        page,
        texts.apply_again.label,
        texts.apply_again.description,
        Row::ApplyAgain,
    );

    // The game's weather type for each kind of weather, on a page of its own.
    let names_page = api.menu_create(texts.weather_types.label);
    let mut weather_names = [0; GameWeather::ALL.len()];
    if names_page != 0 {
        api.add_link(
            page,
            texts.weather_types.label,
            texts.weather_types.description,
            names_page,
        );
        for (index, weather) in GameWeather::ALL.into_iter().enumerate() {
            weather_names[index] = api.add_text_input(
                names_page,
                language.weather(weather),
                texts.weather_type_description,
                texts.weather_type_prompt,
                config.weather_names.get(weather),
                Row::WeatherName(index),
            );
        }
    }

    // Kerosene's "Turn Everything Off" switches the mod off too.
    api.subscribe(KEROSENE_EVENT_EFFECTS_OFF);

    Some(Addon {
        api,
        language,
        enabled,
        sync_wind,
        sync_time,
        pause_during_missions,
        show_notifications,
        poll_interval,
        transition,
        city,
        weather_names,
    })
}

/// Kerosene asks who the addon is.
///
/// # Safety
/// Called by Kerosene with a `KeroseneAddonInfoV1` to fill.
#[no_mangle]
pub unsafe extern "C" fn kerosene_addon_info(out: *mut KeroseneAddonInfoV1) -> i32 {
    if out.is_null() {
        return KEROSENE_BAD_ARG;
    }
    // Field by field, as the header's example does: size and flags stay Kerosene's.
    std::ptr::addr_of_mut!((*out).abi_major).write_unaligned(KEROSENE_ADDON_ABI_MAJOR);
    std::ptr::addr_of_mut!((*out).abi_minor).write_unaligned(ADDON_ABI_MINOR);
    std::ptr::addr_of_mut!((*out).id).write_unaligned(fixed_text(ADDON_ID));
    std::ptr::addr_of_mut!((*out).name).write_unaligned(fixed_text(PLUGIN_NAME));
    std::ptr::addr_of_mut!((*out).version).write_unaligned(fixed_text(PLUGIN_VERSION));
    KEROSENE_OK
}

/// Kerosene starts the addon: build the page.
///
/// # Safety
/// Called by Kerosene, on its menu fiber, with its API table.
#[no_mangle]
pub unsafe extern "C" fn kerosene_addon_init(api: *const KeroseneApiV1) -> i32 {
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: Kerosene's table, passed on as it came.
        let Some(api) = (unsafe { KeroApi::from_raw(api) }) else {
            return KEROSENE_UNSUPPORTED_ABI;
        };
        *lock(&ADDON) = None;

        // The VISE host loads the plugin before Kerosene finds the addon. Should it not
        // have (no VISE host, or it refused the plugin), the page says so.
        let loaded = with_plugin(|plugin| {
            plugin.set_addon_off(false);
            // Kerosene's language may have changed since the plugin loaded.
            plugin.refresh_language();
            (plugin.config().clone(), plugin.language())
        });
        let Some((config, language)) = loaded else {
            let texts = Language::English.menu();
            let page = api.menu_create(PLUGIN_NAME);
            api.add_info(
                page,
                texts.status.label,
                texts.not_started_description,
                Row::Status,
            );
            api.log(
                KEROSENE_LOG_WARNING,
                "the VISE plugin is not running: the page has no settings",
            );
            return KEROSENE_OK;
        };

        let Some(addon) = build_page(api, &config, language) else {
            return KEROSENE_ERROR;
        };
        addon.api.log(KEROSENE_LOG_INFO, "settings page ready");
        log_info!("Kerosene: the settings page is under Addons > {PLUGIN_NAME}");
        *lock(&ADDON) = Some(addon);
        KEROSENE_OK
    });
    outcome.unwrap_or(KEROSENE_ERROR)
}

/// Kerosene stops the addon: the player switched it off in Addon Settings, or the plugins
/// are being reloaded. The mod stops acting on the game until it is started again.
///
/// # Safety
/// Called by Kerosene, on its menu fiber.
#[no_mangle]
pub unsafe extern "C" fn kerosene_addon_shutdown() {
    let _ = std::panic::catch_unwind(|| {
        if lock(&ADDON).take().is_some() {
            with_plugin(|plugin| plugin.set_addon_off(true));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeHost, TempDir, UrlFetcher, GLOBAL_STATE};
    use crate::vise_abi::{vise_plugin_info_v1, VISE_OK};
    use std::collections::HashMap;
    use std::mem::offset_of;
    use std::time::{Duration, Instant};

    // Expected values are what gcc prints for the real kerosene_addon.h on x86_64.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn layout_matches_the_c_header() {
        assert_eq!(size_of::<KeroseneAddonInfoV1>(), 212);
        assert_eq!(offset_of!(KeroseneAddonInfoV1, id), 16);
        assert_eq!(offset_of!(KeroseneAddonInfoV1, name), 81);
        assert_eq!(offset_of!(KeroseneAddonInfoV1, version), 178);
        assert_eq!(size_of::<KeroseneAddonManifestV1>(), 212);
        assert_eq!(offset_of!(KeroseneAddonManifestV1, id), 16);
        assert_eq!(offset_of!(KeroseneAddonManifestV1, version), 178);
        assert_eq!(size_of::<KeroEventV1>(), 32);
        assert_eq!(offset_of!(KeroEventV1, time), 8);
        assert_eq!(offset_of!(KeroEventV1, data), 16);
        assert_eq!(offset_of!(KeroEventV1, data_size), 24);

        assert_eq!(offset_of!(KeroseneApiV1, init_reason), 12);
        assert_eq!(offset_of!(KeroseneApiV1, game_build), 28);
        assert_eq!(offset_of!(KeroseneApiV1, kerosene_version), 32);
        assert_eq!(offset_of!(KeroseneApiV1, context), 40);
        assert_eq!(offset_of!(KeroseneApiV1, register_tick), 48);
        assert_eq!(offset_of!(KeroseneApiV1, menu_create), 72);
        assert_eq!(offset_of!(KeroseneApiV1, add_action), 88);
        assert_eq!(offset_of!(KeroseneApiV1, add_toggle), 96);
        assert_eq!(offset_of!(KeroseneApiV1, add_int), 104);
        assert_eq!(offset_of!(KeroseneApiV1, add_link), 128);
        assert_eq!(offset_of!(KeroseneApiV1, add_info), 136);
        assert_eq!(offset_of!(KeroseneApiV1, item_set_label), 144);
        assert_eq!(offset_of!(KeroseneApiV1, item_set_badge), 152);
        assert_eq!(offset_of!(KeroseneApiV1, item_set_toggle), 160);
        assert_eq!(offset_of!(KeroseneApiV1, item_set_int), 168);
        assert_eq!(offset_of!(KeroseneApiV1, item_remove), 192);
        assert_eq!(offset_of!(KeroseneApiV1, notify), 200);
        assert_eq!(offset_of!(KeroseneApiV1, log), 208);
        assert_eq!(offset_of!(KeroseneApiV1, subscribe), 216);
        assert_eq!(offset_of!(KeroseneApiV1, unsubscribe), 224);
        assert_eq!(offset_of!(KeroseneApiV1, menu_clear), 232);
        assert_eq!(offset_of!(KeroseneApiV1, get_data_dir), 256);
        assert_eq!(offset_of!(KeroseneApiV1, add_header), 288);
        assert_eq!(offset_of!(KeroseneApiV1, add_text_input), 296);
        assert_eq!(offset_of!(KeroseneApiV1, item_set_text), 304);
        assert_eq!(offset_of!(KeroseneApiV1, item_set_saved), 312);
        // The next field of the real table, spawn_vehicle, is at 320.
        assert_eq!(size_of::<KeroseneApiV1>(), 320);
    }

    #[test]
    fn the_manifest_says_what_the_info_says() {
        let text = |bytes: &[u8]| {
            let end = bytes
                .iter()
                .position(|byte| *byte == 0)
                .expect("a closing NUL");
            String::from_utf8_lossy(&bytes[..end]).into_owned()
        };
        assert_eq!(kerosene_addon_manifest.magic, 0x314D_414B);
        assert_eq!(kerosene_addon_manifest.size, 212);
        assert_eq!(
            (
                kerosene_addon_manifest.abi_major,
                kerosene_addon_manifest.abi_minor
            ),
            (1, 1)
        );

        // SAFETY: all-zero is a valid info struct.
        let mut info: KeroseneAddonInfoV1 = unsafe { MaybeUninit::zeroed().assume_init() };
        info.size = 212;
        assert_eq!(unsafe { kerosene_addon_info(&mut info) }, KEROSENE_OK);
        assert_eq!(info.size, 212, "the size is Kerosene's to set");
        assert_eq!((info.abi_major, info.abi_minor), (1, 1));
        assert_eq!(text(&info.id), "moddev.liveleonidaweather");
        assert_eq!(text(&info.name), "Live Leonida Weather");
        assert_eq!(text(&info.version), env!("CARGO_PKG_VERSION"));
        assert_eq!(text(&kerosene_addon_manifest.id), text(&info.id));
        assert_eq!(text(&kerosene_addon_manifest.name), text(&info.name));
        assert_eq!(text(&kerosene_addon_manifest.version), text(&info.version));

        assert_eq!(
            unsafe { kerosene_addon_info(std::ptr::null_mut()) },
            KEROSENE_BAD_ARG
        );
    }

    #[test]
    fn text_is_cut_to_fit_at_a_whole_character() {
        assert_eq!(fixed_text::<4>("abcdef"), *b"abc\0");
        assert_eq!(fixed_text::<8>("ab"), *b"ab\0\0\0\0\0\0");

        let mut buffer = [0x7F_u8; 8];
        unsafe { write_text(buffer.as_mut_ptr().cast(), 8, "16\u{00B0}C ok") };
        assert_eq!(&buffer, b"16\xC2\xB0C o\0");
        // Seven bytes fit; "é" is two, so it is left out whole.
        let mut buffer = [0x7F_u8; 8];
        unsafe { write_text(buffer.as_mut_ptr().cast(), 8, "abcdef\u{00E9}") };
        assert_eq!(&buffer, b"abcdef\0\x7F");
        unsafe { write_text(std::ptr::null_mut(), 8, "x") };
        unsafe { write_text(buffer.as_mut_ptr().cast(), 0, "x") };
        assert_eq!(c_text("a\0b").as_bytes(), b"ab");
    }

    #[test]
    fn rows_survive_the_trip_through_the_user_pointer() {
        let mut rows = vec![
            Row::Enabled,
            Row::SyncWind,
            Row::SyncTime,
            Row::PauseDuringMissions,
            Row::ShowNotifications,
            Row::PollInterval,
            Row::Transition,
            Row::City,
            Row::UpdateNow,
            Row::ApplyAgain,
            Row::WeatherNow,
            Row::Status,
        ];
        rows.extend((0..GameWeather::ALL.len()).map(Row::WeatherName));
        for row in rows {
            assert_eq!(Row::from_user(row.as_user()), Some(row));
        }
        assert_eq!(Row::from_user(std::ptr::null_mut()), None);
        assert_eq!(Row::from_user(109 as *mut c_void), None);
        assert_eq!(Row::from_user(usize::MAX as *mut c_void), None);
    }

    // ---- A Kerosene that needs no game -------------------------------------------

    #[derive(Clone)]
    enum Kind {
        Header,
        Info(KeroTextFn),
        Toggle(KeroToggleFn),
        Int(KeroIntFn, i32, i32),
        Text(KeroStringFn),
        Action(KeroActionFn),
        Link(KeroMenu),
    }

    #[derive(Clone)]
    struct FakeRow {
        menu: KeroMenu,
        label: String,
        kind: Kind,
        user: usize,
        /// What the row shows: "1" / "0", a number, or text.
        value: String,
        badge: i32,
    }

    #[derive(Default)]
    struct FakeMenuState {
        menus: Vec<String>,
        rows: Vec<FakeRow>,
        events: HashMap<u32, KeroEventFn>,
        log: Vec<String>,
    }

    struct FakeKerosene {
        table: Box<KeroseneApiV1>,
        state: Box<Mutex<FakeMenuState>>,
    }

    unsafe fn state<'a>(ctx: *mut c_void) -> &'a Mutex<FakeMenuState> {
        &*ctx.cast::<Mutex<FakeMenuState>>()
    }

    unsafe fn text_of(text: *const c_char) -> String {
        CStr::from_ptr(text).to_string_lossy().into_owned()
    }

    fn push_row(
        ctx: *mut c_void,
        menu: KeroMenu,
        label: String,
        kind: Kind,
        user: usize,
        value: String,
    ) -> KeroItem {
        let mut state = lock(unsafe { state(ctx) });
        state.rows.push(FakeRow {
            menu,
            label,
            kind,
            user,
            value,
            badge: 0,
        });
        state.rows.len() as KeroItem
    }

    unsafe extern "C" fn fake_menu_create(ctx: *mut c_void, title: *const c_char) -> KeroMenu {
        let mut state = lock(state(ctx));
        state.menus.push(text_of(title));
        state.menus.len() as KeroMenu
    }

    unsafe extern "C" fn fake_add_action(
        ctx: *mut c_void,
        menu: KeroMenu,
        label: *const c_char,
        _description: *const c_char,
        callback: KeroActionFn,
        user: *mut c_void,
    ) -> KeroItem {
        push_row(
            ctx,
            menu,
            text_of(label),
            Kind::Action(callback),
            user as usize,
            String::new(),
        )
    }

    unsafe extern "C" fn fake_add_toggle(
        ctx: *mut c_void,
        menu: KeroMenu,
        label: *const c_char,
        _description: *const c_char,
        initial: i32,
        callback: KeroToggleFn,
        user: *mut c_void,
    ) -> KeroItem {
        push_row(
            ctx,
            menu,
            text_of(label),
            Kind::Toggle(callback),
            user as usize,
            initial.to_string(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    unsafe extern "C" fn fake_add_int(
        ctx: *mut c_void,
        menu: KeroMenu,
        label: *const c_char,
        _description: *const c_char,
        initial: i32,
        min: i32,
        max: i32,
        _step: i32,
        _format: *const c_char,
        callback: KeroIntFn,
        user: *mut c_void,
    ) -> KeroItem {
        push_row(
            ctx,
            menu,
            text_of(label),
            Kind::Int(callback, min, max),
            user as usize,
            initial.to_string(),
        )
    }

    unsafe extern "C" fn fake_add_link(
        ctx: *mut c_void,
        menu: KeroMenu,
        label: *const c_char,
        _description: *const c_char,
        target: KeroMenu,
    ) -> KeroItem {
        push_row(
            ctx,
            menu,
            text_of(label),
            Kind::Link(target),
            0,
            String::new(),
        )
    }

    unsafe extern "C" fn fake_add_info(
        ctx: *mut c_void,
        menu: KeroMenu,
        label: *const c_char,
        _description: *const c_char,
        callback: KeroTextFn,
        user: *mut c_void,
    ) -> KeroItem {
        push_row(
            ctx,
            menu,
            text_of(label),
            Kind::Info(callback),
            user as usize,
            String::new(),
        )
    }

    unsafe extern "C" fn fake_add_header(
        ctx: *mut c_void,
        menu: KeroMenu,
        label: *const c_char,
    ) -> KeroItem {
        push_row(ctx, menu, text_of(label), Kind::Header, 0, String::new())
    }

    #[allow(clippy::too_many_arguments)]
    unsafe extern "C" fn fake_add_text_input(
        ctx: *mut c_void,
        menu: KeroMenu,
        label: *const c_char,
        _description: *const c_char,
        _prompt: *const c_char,
        initial: *const c_char,
        callback: KeroStringFn,
        user: *mut c_void,
    ) -> KeroItem {
        push_row(
            ctx,
            menu,
            text_of(label),
            Kind::Text(callback),
            user as usize,
            text_of(initial),
        )
    }

    fn set_value(ctx: *mut c_void, item: KeroItem, value: String) -> i32 {
        let mut state = lock(unsafe { state(ctx) });
        match state.rows.get_mut(item as usize - 1) {
            Some(row) => {
                row.value = value;
                KEROSENE_OK
            }
            None => 3,
        }
    }

    unsafe extern "C" fn fake_item_set_badge(ctx: *mut c_void, item: KeroItem, badge: i32) -> i32 {
        lock(state(ctx)).rows[item as usize - 1].badge = badge;
        KEROSENE_OK
    }

    unsafe extern "C" fn fake_item_set_toggle(ctx: *mut c_void, item: KeroItem, value: i32) -> i32 {
        set_value(ctx, item, value.to_string())
    }

    unsafe extern "C" fn fake_item_set_int(ctx: *mut c_void, item: KeroItem, value: i32) -> i32 {
        set_value(ctx, item, value.to_string())
    }

    unsafe extern "C" fn fake_item_set_text(
        ctx: *mut c_void,
        item: KeroItem,
        text: *const c_char,
    ) -> i32 {
        set_value(ctx, item, text_of(text))
    }

    unsafe extern "C" fn fake_log(ctx: *mut c_void, _level: i32, utf8: *const c_char) {
        lock(state(ctx)).log.push(text_of(utf8));
    }

    unsafe extern "C" fn fake_subscribe(
        ctx: *mut c_void,
        event_type: u32,
        callback: KeroEventFn,
        _user: *mut c_void,
    ) -> i32 {
        lock(state(ctx)).events.insert(event_type, callback);
        1
    }

    impl FakeKerosene {
        fn new() -> Self {
            let state = Box::new(Mutex::new(FakeMenuState::default()));
            // SAFETY: all-zero is a valid table (null pointers and `None` functions).
            let mut table: Box<KeroseneApiV1> =
                Box::new(unsafe { MaybeUninit::zeroed().assume_init() });
            // The real table is 832 bytes; only the part this struct has is read.
            table.size = size_of::<KeroseneApiV1>() as u32;
            table.abi_major = 1;
            table.abi_minor = 3;
            table.context = (&*state as *const Mutex<FakeMenuState>).cast_mut().cast();
            table.menu_create = Some(fake_menu_create);
            table.add_action = Some(fake_add_action);
            table.add_toggle = Some(fake_add_toggle);
            table.add_int = Some(fake_add_int);
            table.add_link = Some(fake_add_link);
            table.add_info = Some(fake_add_info);
            table.add_header = Some(fake_add_header);
            table.add_text_input = Some(fake_add_text_input);
            table.item_set_badge = Some(fake_item_set_badge);
            table.item_set_toggle = Some(fake_item_set_toggle);
            table.item_set_int = Some(fake_item_set_int);
            table.item_set_text = Some(fake_item_set_text);
            table.log = Some(fake_log);
            table.subscribe = Some(fake_subscribe);
            Self { table, state }
        }

        fn raw(&self) -> *const KeroseneApiV1 {
            &*self.table
        }

        fn row(&self, label: &str) -> FakeRow {
            lock(&self.state)
                .rows
                .iter()
                .find(|row| row.label == label)
                .cloned()
                .unwrap_or_else(|| panic!("no row \"{label}\""))
        }

        fn value(&self, label: &str) -> String {
            self.row(label).value
        }

        fn labels(&self, menu: KeroMenu) -> Vec<String> {
            lock(&self.state)
                .rows
                .iter()
                .filter(|row| row.menu == menu)
                .map(|row| row.label.clone())
                .collect()
        }

        /// The player flips a switch: Kerosene keeps the value and calls the addon.
        fn toggle(&self, label: &str, on: bool) {
            let row = self.row(label);
            let Kind::Toggle(callback) = row.kind else {
                panic!("\"{label}\" is not a switch");
            };
            self.keep(label, i32::from(on).to_string());
            unsafe { callback(row.user as *mut c_void, i32::from(on)) };
        }

        fn set_number(&self, label: &str, value: i32) {
            let row = self.row(label);
            let Kind::Int(callback, min, max) = row.kind else {
                panic!("\"{label}\" is not a number");
            };
            assert!(
                (min..=max).contains(&value),
                "{value} is outside {min}..={max}"
            );
            self.keep(label, value.to_string());
            unsafe { callback(row.user as *mut c_void, value) };
        }

        fn type_text(&self, label: &str, text: &str) {
            let row = self.row(label);
            let Kind::Text(callback) = row.kind else {
                panic!("\"{label}\" is not a text row");
            };
            self.keep(label, text.to_string());
            let text = CString::new(text).unwrap();
            unsafe { callback(row.user as *mut c_void, text.as_ptr()) };
        }

        fn press(&self, label: &str) {
            let row = self.row(label);
            let Kind::Action(callback) = row.kind else {
                panic!("\"{label}\" is not a button");
            };
            unsafe { callback(row.user as *mut c_void) };
        }

        /// What a live row shows, through a buffer of `capacity` bytes.
        fn info(&self, label: &str, capacity: usize) -> String {
            let row = self.row(label);
            let Kind::Info(callback) = row.kind else {
                panic!("\"{label}\" is not a live row");
            };
            let mut buffer = vec![0x7F_u8; capacity];
            unsafe {
                callback(
                    row.user as *mut c_void,
                    buffer.as_mut_ptr().cast(),
                    capacity as u32,
                )
            };
            let end = buffer
                .iter()
                .position(|byte| *byte == 0)
                .expect("a closing NUL");
            String::from_utf8(buffer[..end].to_vec()).expect("whole characters")
        }

        fn keep(&self, label: &str, value: String) {
            let mut state = lock(&self.state);
            if let Some(row) = state.rows.iter_mut().find(|row| row.label == label) {
                row.value = value;
            }
        }

        fn emit(&self, event_type: u32) {
            let callback = lock(&self.state).events.get(&event_type).copied();
            if let Some(callback) = callback {
                let event = KeroEventV1 {
                    size: size_of::<KeroEventV1>() as u32,
                    event_type,
                    time: 0.0,
                    data: std::ptr::null(),
                    data_size: 0,
                };
                unsafe { callback(std::ptr::null_mut(), &event) };
            }
        }
    }

    const FORECAST: &str = r#"{"utc_offset_seconds": -18000,
        "current_units": {"wind_speed_10m": "km/h"},
        "current": {"time": "2026-12-29T15:45", "weather_code": 61, "temperature_2m": 24.6,
                    "cloud_cover": 88, "wind_speed_10m": 18.0, "wind_direction_10m": 61, "is_day": 1}}"#;
    const GEOCODING: &str = r#"{"results": [{"name": "Tampa", "latitude": 27.9475,
        "longitude": -82.4584, "country": "United States"}]}"#;

    const SET_WEATHER_TYPE: u64 = 0x01F6_A4A5_A6E8_B0E5;
    const SET_WIND_SPEED: u64 = 0x23FB_5660_2FF3_D27D;

    /// A loaded plugin on a fake VISE host, with Kerosene's page built.
    struct Game {
        dir: TempDir,
        host: FakeHost,
        kerosene: FakeKerosene,
        fetcher_requests: std::sync::Arc<Mutex<Vec<String>>>,
    }

    impl Game {
        fn start(config: Option<&str>) -> Self {
            Self::start_with(config, None)
        }

        /// As `start`, with Kerosene's own settings beside the plugin saying which
        /// language its menu is in.
        fn start_with(config: Option<&str>, kerosene_language: Option<&str>) -> Self {
            let dir = TempDir::new("kerosene");
            if let Some(language) = kerosene_language {
                let folder = dir.path().join("Kerosene");
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(
                    folder.join("settings.ini"),
                    format!("pricedown_headings=1\r\nlanguage={language}\r\nexperimental=1\r\n"),
                )
                .unwrap();
            }
            if let Some(config) = config {
                std::fs::write(dir.path().join(crate::config::CONFIG_FILE_NAME), config).unwrap();
            }
            let host = FakeHost::new();
            let (fetcher, fetcher_requests) = UrlFetcher::new(FORECAST, GEOCODING);
            // SAFETY: all-zero is a valid (empty) info struct.
            let mut info: vise_plugin_info_v1 = unsafe { MaybeUninit::zeroed().assume_init() };
            let status =
                unsafe { crate::init_plugin(host.raw(), &mut info, dir.path(), Box::new(fetcher)) };
            assert_eq!(status, VISE_OK);

            let kerosene = FakeKerosene::new();
            assert_eq!(unsafe { kerosene_addon_init(kerosene.raw()) }, KEROSENE_OK);
            Self {
                dir,
                host,
                kerosene,
                fetcher_requests,
            }
        }

        /// Ticks until `done`, five seconds at most.
        fn tick_until(&self, done: impl Fn() -> bool) -> bool {
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(5) {
                self.host.run_tick(1.0);
                if done() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            false
        }

        fn weather_calls(&self) -> usize {
            self.host
                .native_calls()
                .iter()
                .filter(|call| call.0 == SET_WEATHER_TYPE)
                .count()
        }

        fn wind_calls(&self) -> usize {
            self.host
                .native_calls()
                .iter()
                .filter(|call| call.0 == SET_WIND_SPEED)
                .count()
        }

        fn saved_config(&self) -> Config {
            let text =
                std::fs::read_to_string(self.dir.path().join(crate::config::CONFIG_FILE_NAME))
                    .expect("the settings file");
            Config::parse(&text).expect("valid TOML").0
        }

        fn requests(&self) -> Vec<String> {
            lock(&self.fetcher_requests).clone()
        }
    }

    impl Drop for Game {
        fn drop(&mut self) {
            unsafe {
                kerosene_addon_shutdown();
                crate::vise_plugin_shutdown(self.host.raw());
            }
        }
    }

    #[test]
    fn the_page_has_every_setting_with_its_value() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(None);
        let kerosene = &game.kerosene;

        assert_eq!(
            lock(&kerosene.state).menus,
            vec!["Live Leonida Weather", "Weather Types"]
        );
        assert_eq!(
            kerosene.labels(1),
            vec![
                "Now",
                "Weather",
                "Status",
                "Settings",
                "Enabled",
                "City",
                "Update Every",
                "Change Time",
                "Wind",
                "Clock",
                "Pause During Missions",
                "Notifications",
                "Actions",
                "Update Now",
                "Apply Again",
                "Weather Types",
            ]
        );
        assert_eq!(
            kerosene.labels(2),
            vec![
                "Sunny",
                "Clear",
                "Partly cloudy",
                "Overcast",
                "Fog",
                "Drizzle",
                "Rain",
                "Heavy rain",
                "Thunderstorm"
            ]
        );

        // The values of the default settings file.
        assert_eq!(kerosene.value("Enabled"), "1");
        assert_eq!(kerosene.value("City"), "Miami");
        assert_eq!(kerosene.value("Update Every"), "15");
        assert_eq!(kerosene.value("Change Time"), "45");
        assert_eq!(kerosene.value("Wind"), "1");
        assert_eq!(kerosene.value("Clock"), "0");
        assert_eq!(kerosene.value("Pause During Missions"), "1");
        assert_eq!(kerosene.value("Notifications"), "1");
        assert_eq!(kerosene.value("Rain"), "am_rain");
        assert!(matches!(kerosene.row("Weather Types").kind, Kind::Link(2)));

        // What is not checked in the game yet says so.
        assert_eq!(kerosene.row("Wind").badge, KEROSENE_BADGE_EXP);
        assert_eq!(kerosene.row("Clock").badge, KEROSENE_BADGE_EXP);
        assert_eq!(kerosene.row("Enabled").badge, 0);
        assert!(lock(&kerosene.state)
            .events
            .contains_key(&KEROSENE_EVENT_EFFECTS_OFF));
        assert_eq!(lock(&kerosene.state).log, vec!["settings page ready"]);
    }

    #[test]
    fn the_live_rows_say_what_the_mod_is_doing() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(None);
        assert!(game.tick_until(|| game.weather_calls() == 1));

        assert_eq!(
            game.kerosene.info("Weather", 128),
            "Miami: Rain, 25\u{00B0}C, wind 18 km/h"
        );
        assert_eq!(
            game.kerosene.info("Status", 128),
            "Following the real weather"
        );
        // A short buffer gets a cut text, never half a character or a missing NUL.
        assert_eq!(game.kerosene.info("Weather", 17), "Miami: Rain, 25");
        assert_eq!(game.kerosene.info("Status", 1), "");

        game.host.emit_event("mission_started");
        game.host.run_tick(1.0);
        assert_eq!(
            game.kerosene.info("Status", 128),
            "Paused: a mission is running"
        );
    }

    #[test]
    fn switches_take_effect_at_once_and_are_saved() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(None);
        assert!(game.tick_until(|| game.wind_calls() == 1));
        assert_eq!(game.host.subscribed_events().len(), 2);
        assert!(game.host.has_hud());

        game.kerosene.toggle("Pause During Missions", false);
        assert!(
            game.host.subscribed_events().is_empty(),
            "ViceHook stops looking for missions"
        );
        game.kerosene.toggle("Notifications", false);
        assert!(!game.host.has_hud());
        game.kerosene.toggle("Clock", true);
        game.kerosene.set_number("Change Time", 10);
        game.kerosene.set_number("Update Every", 30);

        // The file is written a moment later, once.
        assert!(game.saved_config().pause_during_missions, "not written yet");
        game.host.run_tick(1.0);
        let saved = game.saved_config();
        assert!(!saved.pause_during_missions);
        assert!(!saved.show_notifications);
        assert!(saved.sync_time);
        assert_eq!(saved.transition_seconds, 10.0);
        assert_eq!(saved.poll_interval_minutes, 30);
        assert!(saved.enabled);
        assert_eq!(saved.city, "Miami");

        // The clock is set from now on.
        assert!(game
            .host
            .native_calls()
            .iter()
            .any(|call| call.0 == 0x04D2_1127_C5AD_3A60));

        // Back on: registered again.
        game.kerosene.toggle("Pause During Missions", true);
        game.kerosene.toggle("Notifications", true);
        assert_eq!(game.host.subscribed_events().len(), 2);
        assert!(game.host.has_hud());
    }

    #[test]
    fn switching_the_mod_off_stops_everything_and_on_starts_it_again() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(None);
        assert!(game.tick_until(|| game.weather_calls() == 1));
        let requests = game.requests().len();

        game.kerosene.toggle("Enabled", false);
        assert!(game.host.subscribed_events().is_empty());
        assert!(!game.host.has_hud());
        assert_eq!(game.kerosene.info("Status", 128), "Off");
        game.kerosene.press("Update Now");
        for _ in 0..5 {
            game.host.run_tick(1.0);
        }
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(game.weather_calls(), 1, "nothing is applied while off");
        assert_eq!(
            game.requests().len(),
            requests,
            "nothing is asked for while off"
        );
        assert!(!game.saved_config().enabled);

        // On again: a fresh report, and the weather goes back on.
        game.kerosene.toggle("Enabled", true);
        assert!(game.tick_until(|| game.weather_calls() == 2));
        assert_eq!(game.host.subscribed_events().len(), 2);
        assert!(game.requests().len() > requests);
    }

    #[test]
    fn a_plugin_loaded_switched_off_is_switched_on_from_the_menu() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(Some("enabled = false\n"));
        assert_eq!(game.kerosene.value("Enabled"), "0");
        for _ in 0..3 {
            game.host.run_tick(1.0);
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(game.requests().is_empty(), "no request while off");
        assert!(game.host.native_calls().is_empty());

        game.kerosene.toggle("Enabled", true);
        assert!(game.tick_until(|| game.weather_calls() == 1));
        assert!(game.saved_config().enabled);
    }

    #[test]
    fn a_city_typed_in_the_menu_is_looked_up_and_followed() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(None);
        assert!(game.tick_until(|| game.weather_calls() == 1));
        assert_eq!(
            game.requests().len(),
            1,
            "Miami's coordinates are in the file: no lookup"
        );

        game.kerosene.type_text("City", "  Tampa ");
        assert_eq!(
            game.kerosene.value("City"),
            "Tampa",
            "the row shows the cleaned name"
        );

        assert!(game.tick_until(|| game.kerosene.info("Weather", 128).starts_with("Tampa")));
        // The country is shown: a slip of the keyboard can name a village elsewhere.
        assert_eq!(
            game.kerosene.info("Weather", 128),
            "Tampa (United States): Rain, 25\u{00B0}C, wind 18 km/h"
        );
        let requests = game.requests();
        assert!(
            requests[1].contains("geocoding-api.open-meteo.com")
                && requests[1].contains("name=Tampa")
        );
        assert!(
            requests[2].contains("latitude=27.9475&longitude=-82.4584"),
            "{}",
            requests[2]
        );

        // Saved as a city without coordinates, so that the next start looks it up too.
        game.host.run_tick(1.0);
        let saved = game.saved_config();
        assert_eq!(saved.city, "Tampa");
        assert_eq!((saved.latitude, saved.longitude), (None, None));

        // An empty name goes back to Miami, and the row says so.
        game.kerosene.type_text("City", "");
        assert_eq!(game.kerosene.value("City"), "Miami");
    }

    #[test]
    fn a_weather_type_name_changed_in_the_menu_is_used_at_once() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(None);
        assert!(game.tick_until(|| game.weather_calls() == 1));

        game.kerosene.type_text("Rain", "AM_Shower");
        assert_eq!(game.kerosene.value("Rain"), "am_shower");
        game.host.run_tick(0.016);
        let calls = game.host.native_calls();
        let last = calls
            .iter()
            .rev()
            .find(|call| call.0 == SET_WEATHER_TYPE)
            .unwrap();
        assert_eq!(last.1[0], u64::from(crate::mapper::joaat("am_shower")));
        assert_eq!(game.weather_calls(), 2);

        // A name that cannot be one goes back to the default, on the row too.
        game.kerosene.type_text("Rain", "not a name!");
        assert_eq!(game.kerosene.value("Rain"), "am_rain");
        game.host.run_tick(1.0);
        assert_eq!(
            game.saved_config().weather_names.get(GameWeather::Rain),
            "am_rain"
        );
    }

    #[test]
    fn the_buttons_fetch_and_apply_again() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(None);
        assert!(game.tick_until(|| game.weather_calls() == 1));

        game.kerosene.press("Apply Again");
        game.host.run_tick(0.016);
        assert_eq!(game.weather_calls(), 2);
        assert_eq!(game.wind_calls(), 2);

        // "Update Now" asks the worker; requests are spaced, so only the asking is checked.
        game.kerosene.press("Update Now");
        let log = std::fs::read_to_string(game.dir.path().join(crate::LOG_FILE_NAME)).unwrap();
        assert!(log.contains("a weather update was asked for"), "{log}");
    }

    #[test]
    fn turn_everything_off_switches_the_mod_off() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(None);
        assert!(game.tick_until(|| game.weather_calls() == 1));

        game.kerosene.emit(KEROSENE_EVENT_EFFECTS_OFF);
        assert_eq!(game.kerosene.value("Enabled"), "0", "the switch shows it");
        assert_eq!(game.kerosene.info("Status", 128), "Off");
        game.host.run_tick(1.0);
        assert!(!game.saved_config().enabled);
        // Another event changes nothing.
        game.kerosene.emit(1);
        assert_eq!(game.kerosene.value("Enabled"), "0");
    }

    #[test]
    fn kerosene_switching_the_addon_off_quiets_the_mod_without_changing_the_file() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(None);
        assert!(game.tick_until(|| game.weather_calls() == 1));

        unsafe { kerosene_addon_shutdown() };
        assert!(game.host.subscribed_events().is_empty());
        assert!(!game.host.has_hud());
        for _ in 0..5 {
            game.host.run_tick(1.0);
        }
        assert_eq!(game.weather_calls(), 1);
        assert!(
            game.saved_config().enabled,
            "the player's setting is untouched"
        );

        // Switched back on in Addon Settings: Kerosene calls init again.
        let again = FakeKerosene::new();
        assert_eq!(unsafe { kerosene_addon_init(again.raw()) }, KEROSENE_OK);
        assert_eq!(again.value("Enabled"), "1");
        assert!(game.tick_until(|| game.weather_calls() == 2));
        assert_eq!(game.host.subscribed_events().len(), 2);
    }

    #[test]
    fn a_setting_changed_just_before_unloading_is_still_saved() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start(None);
        game.kerosene.toggle("Wind", false);
        let path = game.dir.path().join(crate::config::CONFIG_FILE_NAME);
        // No tick in between: the unload writes it.
        unsafe { crate::vise_plugin_shutdown(game.host.raw()) };
        let saved = Config::parse(&std::fs::read_to_string(path).unwrap())
            .unwrap()
            .0;
        assert!(!saved.sync_wind);
    }

    #[test]
    fn a_kerosene_too_old_or_broken_is_refused() {
        let _guard = lock(&GLOBAL_STATE);
        assert_eq!(
            unsafe { kerosene_addon_init(std::ptr::null()) },
            KEROSENE_UNSUPPORTED_ABI
        );

        let mut old = FakeKerosene::new();
        old.table.abi_minor = 0;
        assert_eq!(
            unsafe { kerosene_addon_init(old.raw()) },
            KEROSENE_UNSUPPORTED_ABI
        );

        let mut short = FakeKerosene::new();
        short.table.size = 216;
        assert_eq!(
            unsafe { kerosene_addon_init(short.raw()) },
            KEROSENE_UNSUPPORTED_ABI
        );

        let mut other = FakeKerosene::new();
        other.table.abi_major = 2;
        assert_eq!(
            unsafe { kerosene_addon_init(other.raw()) },
            KEROSENE_UNSUPPORTED_ABI
        );
        assert!(lock(&old.state).rows.is_empty());
        assert!(lock(&ADDON).is_none());
    }

    #[test]
    fn without_the_vise_plugin_the_page_says_so() {
        let _guard = lock(&GLOBAL_STATE);
        let kerosene = FakeKerosene::new();
        assert_eq!(unsafe { kerosene_addon_init(kerosene.raw()) }, KEROSENE_OK);
        assert_eq!(kerosene.labels(1), vec!["Status"]);
        assert_eq!(kerosene.info("Status", 64), "Not running");
        // Rows used with nothing loaded do nothing.
        unsafe {
            on_toggle(Row::Enabled.as_user(), 1);
            on_action(Row::UpdateNow.as_user());
            on_text(Row::City.as_user(), std::ptr::null());
            on_event(std::ptr::null_mut(), std::ptr::null());
            kerosene_addon_shutdown();
        }
    }

    #[test]
    fn with_kerosene_in_french_the_page_and_the_messages_are_in_french() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start_with(None, Some("fr-FR"));
        let kerosene = &game.kerosene;

        assert_eq!(
            lock(&kerosene.state).menus,
            vec!["Live Leonida Weather", "Types de météo"]
        );
        assert_eq!(
            kerosene.labels(1),
            vec![
                "Maintenant",
                "Météo",
                "État",
                "Réglages",
                "Activé",
                "Ville",
                "Mise à jour toutes les",
                "Durée du changement",
                "Vent",
                "Horloge",
                "Pause pendant les missions",
                "Notifications",
                "Actions",
                "Mettre à jour maintenant",
                "Réappliquer",
                "Types de météo",
            ]
        );
        assert_eq!(
            kerosene.labels(2),
            vec![
                "Ensoleillé",
                "Dégagé",
                "Partiellement nuageux",
                "Couvert",
                "Brouillard",
                "Bruine",
                "Pluie",
                "Forte pluie",
                "Orage"
            ]
        );

        assert!(game.tick_until(|| game.weather_calls() == 1));
        assert_eq!(
            kerosene.info("Météo", 128),
            "Miami : Pluie, 25 \u{00B0}C, vent 18 km/h"
        );
        assert_eq!(kerosene.info("État", 128), "Suit la météo réelle");
        game.host.render_hud(1920.0, 1080.0);
        assert_eq!(
            game.host.drawn_texts(),
            vec!["Miami : Pluie, 25 \u{00B0}C".to_string()]
        );

        // A city is searched in French, so that "Londres" or "Singapour" is found.
        kerosene.type_text("Ville", "Tampa");
        assert!(game.tick_until(|| kerosene.info("Météo", 128).starts_with("Tampa")));
        let requests = game.requests();
        assert!(
            requests
                .iter()
                .any(|url| url.contains("name=Tampa&count=1&language=fr")),
            "{requests:?}"
        );
        assert!(kerosene
            .info("Météo", 128)
            .starts_with("Tampa (United States) : Pluie"));

        // The rows work as the English ones do.
        kerosene.toggle("Activé", false);
        assert_eq!(kerosene.info("État", 128), "Désactivé");
        kerosene.type_text("Pluie", "am_shower");
        assert_eq!(kerosene.value("Pluie"), "am_shower");
        game.host.run_tick(1.0);
        let saved = game.saved_config();
        assert!(!saved.enabled);
        assert_eq!(saved.weather_names.get(GameWeather::Rain), "am_shower");
        // The file's own words do not change with the language.
        assert_eq!(saved.language, "auto");

        let log = std::fs::read_to_string(game.dir.path().join(crate::LOG_FILE_NAME)).unwrap();
        assert!(log.contains("language: French"), "{log}");
        assert!(
            log.contains("weather set to Rain"),
            "the log stays in English: {log}"
        );
    }

    #[test]
    fn the_language_setting_wins_over_kerosene_s() {
        let _guard = lock(&GLOBAL_STATE);
        let english = Game::start_with(Some("language = \"en\"\n"), Some("fr-FR"));
        assert_eq!(english.kerosene.value("Enabled"), "1");
        drop(english);

        let french = Game::start_with(Some("language = \"fr\"\n"), Some("en-US"));
        assert_eq!(french.kerosene.value("Activé"), "1");
        drop(french);

        // A language the mod has no texts in: English.
        let german = Game::start_with(None, Some("de-DE"));
        assert_eq!(german.kerosene.value("Enabled"), "1");
    }

    #[test]
    fn kerosene_s_language_is_read_again_when_the_addon_starts_again() {
        let _guard = lock(&GLOBAL_STATE);
        let game = Game::start_with(None, Some("en-US"));
        assert_eq!(game.kerosene.value("Enabled"), "1");

        // The player changes Kerosene's language, then switches the addon off and on.
        std::fs::write(
            game.dir.path().join("Kerosene").join("settings.ini"),
            "language=fr-FR\n",
        )
        .unwrap();
        unsafe { kerosene_addon_shutdown() };
        let again = FakeKerosene::new();
        assert_eq!(unsafe { kerosene_addon_init(again.raw()) }, KEROSENE_OK);
        assert_eq!(again.value("Activé"), "1");
        assert_eq!(again.info("État", 128), "En attente d'Open-Meteo");
    }

    fn kerosene_folder(settings: &str, with_asi: bool) -> TempDir {
        let dir = TempDir::new("kerosene-settings");
        std::fs::create_dir_all(dir.path().join("Kerosene")).unwrap();
        std::fs::write(dir.path().join("Kerosene").join("settings.ini"), settings).unwrap();
        if with_asi {
            std::fs::write(dir.path().join("Kerosene.asi"), b"").unwrap();
        }
        dir
    }

    #[test]
    fn kerosene_s_settings_are_read_line_by_line() {
        let dir = kerosene_folder(
            "a=1\r\n language = fr-FR \r\naddon_disabled=\r\nlanguage_pack=x\r\n",
            true,
        );
        assert_eq!(setting(dir.path(), "language").as_deref(), Some("fr-FR"));
        assert_eq!(setting(dir.path(), "addon_disabled").as_deref(), Some(""));
        assert_eq!(setting(dir.path(), "missing"), None);
        assert_eq!(
            setting(TempDir::new("no-kerosene").path(), "language"),
            None
        );
    }

    #[test]
    fn an_addon_switched_off_in_kerosene_is_seen_in_its_settings() {
        let on = kerosene_folder("addons_enabled=1\naddon_disabled=\n", true);
        assert!(!addon_switched_off(on.path()));

        let other = kerosene_folder(
            "addons_enabled=1\naddon_disabled=overboard.hoverboard\n",
            true,
        );
        assert!(!addon_switched_off(other.path()));

        let off = kerosene_folder(
            "addons_enabled=1\naddon_disabled=overboard.hoverboard, moddev.liveleonidaweather\n",
            true,
        );
        assert!(addon_switched_off(off.path()));

        let all_off = kerosene_folder("addons_enabled=0\naddon_disabled=\n", true);
        assert!(addon_switched_off(all_off.path()));

        // Kerosene removed, its folder left behind: the mod is not kept off.
        let removed = kerosene_folder("addon_disabled=moddev.liveleonidaweather\n", false);
        assert!(!addon_switched_off(removed.path()));
        assert!(!addon_switched_off(TempDir::new("no-kerosene-2").path()));
    }

    #[test]
    fn an_addon_switched_off_in_kerosene_keeps_the_mod_quiet_from_the_start() {
        let _guard = lock(&GLOBAL_STATE);
        let dir = kerosene_folder("addon_disabled=moddev.liveleonidaweather\n", true);
        let host = FakeHost::new();
        let (fetcher, requests) = UrlFetcher::new(FORECAST, GEOCODING);
        // SAFETY: all-zero is a valid (empty) info struct.
        let mut info: vise_plugin_info_v1 = unsafe { MaybeUninit::zeroed().assume_init() };
        let status =
            unsafe { crate::init_plugin(host.raw(), &mut info, dir.path(), Box::new(fetcher)) };
        assert_eq!(status, VISE_OK);
        for _ in 0..5 {
            host.run_tick(1.0);
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(lock(&requests).is_empty(), "no request");
        assert!(host.native_calls().is_empty(), "nothing set in the game");
        assert!(host.subscribed_events().is_empty());

        // The player switches it back on in Addon Settings: Kerosene starts the addon.
        let kerosene = FakeKerosene::new();
        assert_eq!(unsafe { kerosene_addon_init(kerosene.raw()) }, KEROSENE_OK);
        let started = Instant::now();
        while host.native_calls().is_empty() && started.elapsed() < Duration::from_secs(5) {
            host.run_tick(1.0);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!host.native_calls().is_empty(), "the weather goes on");
        unsafe {
            kerosene_addon_shutdown();
            crate::vise_plugin_shutdown(host.raw());
        }
    }

    #[test]
    fn a_settings_file_with_a_mistake_is_put_aside_before_the_menu_saves() {
        let _guard = lock(&GLOBAL_STATE);
        let broken = "enabled = true\ncity = Miami   # the quotes are missing\n";
        let game = Game::start(Some(broken));
        let path = game.dir.path().join(crate::config::CONFIG_FILE_NAME);
        // Loaded with the defaults, and left as the player wrote it.
        assert_eq!(game.kerosene.value("City"), "Miami");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);

        game.kerosene.toggle("Wind", false);
        game.host.run_tick(1.0);
        // The menu's change is saved, and the player's file is kept beside it.
        assert!(!game.saved_config().sync_wind);
        let aside = path.with_extension("toml.unreadable");
        assert_eq!(std::fs::read_to_string(aside).unwrap(), broken);
    }
}
