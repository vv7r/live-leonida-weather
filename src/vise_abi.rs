//! Rust transcription of the VISE public C ABI (`vise.h`, ABI 1.8).
//!
//! Source of truth: `sdk/vicehook-0.27.0/compat/vise/vise.h` (MIT, Copyright (c) 2026
//! letilav0). Nothing here is guessed: every struct mirrors the header field for field,
//! and the layout tests at the bottom assert the sizes and offsets printed by a C
//! compiler for that same header on x86_64.
//!
//! Only the functions this plugin calls are given a typed signature. The other slots of
//! the host table are kept as opaque pointers so the layout stays exact.

#![allow(non_camel_case_types)]

use std::ffi::c_void;
use std::mem::{offset_of, size_of, MaybeUninit};

pub const VISE_ABI_MAJOR: u16 = 1;

/// `vise_status_t`. Kept as a plain integer: a host newer than this header may return a
/// value we do not know, and an out-of-range Rust enum would be undefined behaviour.
pub type vise_status_t = i32;
pub const VISE_OK: vise_status_t = 0;
pub const VISE_ERR_INVALID_ARG: vise_status_t = 1;
pub const VISE_ERR_ABI_MISMATCH: vise_status_t = 2;
pub const VISE_ERR_NOT_SUPPORTED: vise_status_t = 3;
pub const VISE_ERR_INTERNAL: vise_status_t = 8;

/// `vise_log_level_t`.
pub type vise_log_level_t = i32;
pub const VISE_LOG_INFO: vise_log_level_t = 2;
pub const VISE_LOG_WARN: vise_log_level_t = 3;

pub const VISE_TEXT_ALIGN_LEFT: i32 = 0;

pub const VISE_NATIVE_MAX_ARGS: usize = 32;
pub const VISE_NATIVE_MAX_RETURNS: usize = 4;

/// Borrowed UTF-8 view, valid only for the duration of the call it is passed to.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct vise_str_view_t {
    pub data: *const u8,
    pub len: usize,
}

impl vise_str_view_t {
    pub fn from_str(text: &str) -> Self {
        Self {
            data: text.as_ptr(),
            len: text.len(),
        }
    }

    /// The bytes behind the view, or an empty slice for a null view.
    ///
    /// # Safety
    /// `data` must point to `len` readable bytes (the host guarantees it for the views it
    /// hands to callbacks, for the duration of the callback).
    pub unsafe fn as_bytes<'a>(&self) -> &'a [u8] {
        if self.data.is_null() || self.len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(self.data, self.len)
        }
    }
}

/// Opaque generation-counted handle. `id == 0` is never a valid object.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct vise_handle_t {
    pub id: u32,
    pub generation: u32,
}

impl vise_handle_t {
    pub fn is_valid(self) -> bool {
        self.id != 0
    }
}

/// Call context for `invoke_native`. Each 64-bit slot is one 8-byte script stack cell.
#[repr(C)]
pub struct vise_native_ctx_v1 {
    pub size: u32,
    pub arg_count: u32,
    pub return_count: u32,
    pub flags: u32,
    pub args: [u64; VISE_NATIVE_MAX_ARGS],
    pub returns: [u64; VISE_NATIVE_MAX_RETURNS],
}

#[repr(C)]
pub struct vise_plugin_info_v1 {
    pub size: u32,
    pub abi_major: u16,
    pub abi_minor: u16,
    pub name: vise_str_view_t,
    pub version: vise_str_view_t,
    pub author: vise_str_view_t,
}

pub type vise_tick_fn = unsafe extern "C" fn(user: *mut c_void, dt_seconds: f64);
pub type vise_event_fn =
    unsafe extern "C" fn(user: *mut c_void, name: vise_str_view_t, payload_json: vise_str_view_t);
pub type vise_hud_fn = unsafe extern "C" fn(user: *mut c_void, draw: *const vise_draw_api_v1);

/// 2D overlay drawing table handed to a `vise_hud_fn` (ABI 1.4). Pixels, origin top-left,
/// colours 0.0..1.0. Only valid during the callback.
#[repr(C)]
pub struct vise_draw_api_v1 {
    pub size: u32,
    pub ctx: *mut c_void,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub draw_rect: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            r: f32,
            g: f32,
            b: f32,
            a: f32,
            rounding: f32,
        ),
    >,
    pub draw_rect_outline: *const c_void,
    pub draw_line: *const c_void,
    pub draw_text: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            x: f32,
            y: f32,
            text: vise_str_view_t,
            font_scale: f32,
            r: f32,
            g: f32,
            b: f32,
            a: f32,
            align: i32,
        ),
    >,
    pub measure_text: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            text: vise_str_view_t,
            font_scale: f32,
            out_width: *mut f32,
            out_height: *mut f32,
        ),
    >,
    /// ABI 1.8, unused here.
    pub draw_text_px: *const c_void,
    /// ABI 1.8, unused here.
    pub measure_text_px: *const c_void,
}

/// Size-tagged host vtable (`vise_host_api_v1`). `ctx` goes back as the first argument of
/// every function.
#[repr(C)]
pub struct vise_host_api_v1 {
    pub size: u32,
    pub abi_major: u16,
    pub abi_minor: u16,
    pub ctx: *mut c_void,

    // --- ABI 1.0 ---
    pub log: Option<
        unsafe extern "C" fn(ctx: *mut c_void, level: vise_log_level_t, message: vise_str_view_t),
    >,
    pub register_tick: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            callback: vise_tick_fn,
            user: *mut c_void,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unregister_tick:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,
    pub query_capability: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            name: vise_str_view_t,
            out_present: *mut i32,
        ) -> vise_status_t,
    >,
    pub register_ui: *const c_void,
    pub unregister_ui: *const c_void,

    // --- ABI 1.1 ---
    pub invoke_native: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            native_hash: u64,
            call_ctx: *mut vise_native_ctx_v1,
        ) -> vise_status_t,
    >,
    pub invoke_interface: *const c_void,
    pub resolve_native_name: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            name: vise_str_view_t,
            out_hash: *mut u64,
        ) -> vise_status_t,
    >,

    // --- ABI 1.2 ---
    pub is_menu_open: *const c_void,
    pub target_image: *const c_void,

    // --- ABI 1.3 ---
    pub subscribe_event: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            name: vise_str_view_t,
            callback: vise_event_fn,
            user: *mut c_void,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unsubscribe_event:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,
    pub emit_event: *const c_void,

    // --- ABI 1.4 ---
    pub register_script: *const c_void,
    pub unregister_script: *const c_void,
    pub script_wait: *const c_void,
    pub register_hud: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            callback: vise_hud_fn,
            user: *mut c_void,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unregister_hud:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,
    pub register_key: *const c_void,
    pub unregister_key: *const c_void,

    // --- ABI 1.5 ---
    pub register_pause_entry: *const c_void,
    pub unregister_pause_entry: *const c_void,
    pub set_pause_page_active: *const c_void,
    pub return_to_pause_entry: *const c_void,

    // --- ABI 1.6 ---
    pub register_hook: *const c_void,
    pub unregister_hook: *const c_void,

    // --- ABI 1.7 ---
    pub read_log: *const c_void,
}

/// The oldest host table this plugin can work with: everything up to and including
/// `resolve_native_name` (ABI 1.1). Later blocks are optional and detected at run time.
pub const MIN_HOST_ABI_MINOR: u16 = 1;
pub const MIN_HOST_TABLE_SIZE: usize =
    offset_of!(vise_host_api_v1, resolve_native_name) + size_of::<usize>();

/// Why a host table was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostError {
    Null,
    TooSmall(u32),
    AbiMajor(u16),
    AbiMinor(u16),
    MissingFunction(&'static str),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostError::Null => write!(f, "the host table is null"),
            HostError::TooSmall(size) => write!(
                f,
                "the host table is {size} bytes, at least {MIN_HOST_TABLE_SIZE} are needed"
            ),
            HostError::AbiMajor(major) => {
                write!(
                    f,
                    "host ABI major is {major}, this plugin speaks {VISE_ABI_MAJOR}"
                )
            }
            HostError::AbiMinor(minor) => write!(
                f,
                "host ABI is 1.{minor}, at least 1.{MIN_HOST_ABI_MINOR} is needed (natives)"
            ),
            HostError::MissingFunction(name) => write!(f, "the host table has no `{name}`"),
        }
    }
}

/// A private copy of the host table.
///
/// Only the first `min(host.size, sizeof)` bytes are copied into a zeroed table, so a
/// function an older host does not have reads as `None` instead of as memory past the end
/// of its table. Every wrapper below returns `VISE_ERR_NOT_SUPPORTED` for a missing one.
pub struct HostApi {
    table: vise_host_api_v1,
}

// SAFETY: the table is plain data (integers and pointers) owned by this struct, so it can
// move to another thread. The plugin keeps it behind a mutex. Natives are only called from
// the host's tick; registering and unregistering callbacks also happens from init, from
// shutdown and from the menu's callbacks, which the host's functions allow.
unsafe impl Send for HostApi {}

impl HostApi {
    /// Validates and copies the table the host passed to `vise_plugin_init`.
    ///
    /// # Safety
    /// `host` must be null or point to a `vise_host_api_v1` whose `size` field says how
    /// many bytes are readable.
    pub unsafe fn from_raw(host: *const vise_host_api_v1) -> Result<Self, HostError> {
        if host.is_null() {
            return Err(HostError::Null);
        }
        // `size` is the first field, so it is readable for any non-null table.
        let size = std::ptr::read_unaligned(host.cast::<u32>());
        if (size as usize) < MIN_HOST_TABLE_SIZE {
            return Err(HostError::TooSmall(size));
        }
        let copy_len = (size as usize).min(size_of::<vise_host_api_v1>());
        let mut table = MaybeUninit::<vise_host_api_v1>::zeroed();
        std::ptr::copy_nonoverlapping(host.cast::<u8>(), table.as_mut_ptr().cast::<u8>(), copy_len);
        // SAFETY: all-zero is a valid value for every field (integers, null pointers and
        // `None` function pointers), and the copied prefix comes from a live host table.
        let table = table.assume_init();

        if table.abi_major != VISE_ABI_MAJOR {
            return Err(HostError::AbiMajor(table.abi_major));
        }
        if table.abi_minor < MIN_HOST_ABI_MINOR {
            return Err(HostError::AbiMinor(table.abi_minor));
        }
        if table.register_tick.is_none() {
            return Err(HostError::MissingFunction("register_tick"));
        }
        if table.invoke_native.is_none() {
            return Err(HostError::MissingFunction("invoke_native"));
        }
        if table.resolve_native_name.is_none() {
            return Err(HostError::MissingFunction("resolve_native_name"));
        }
        Ok(Self { table })
    }

    pub fn abi_minor(&self) -> u16 {
        self.table.abi_minor
    }

    pub fn log(&self, level: vise_log_level_t, message: &str) {
        if let Some(log) = self.table.log {
            // SAFETY: the view borrows `message` for the duration of the call only.
            unsafe { log(self.table.ctx, level, vise_str_view_t::from_str(message)) };
        }
    }

    pub fn register_tick(&self, callback: vise_tick_fn) -> Result<vise_handle_t, vise_status_t> {
        let Some(register) = self.table.register_tick else {
            return Err(VISE_ERR_NOT_SUPPORTED);
        };
        let mut handle = vise_handle_t::default();
        // SAFETY: `handle` outlives the call; `callback` is a plain function of this module.
        let status =
            unsafe { register(self.table.ctx, callback, std::ptr::null_mut(), &mut handle) };
        status_to_result(status, handle)
    }

    pub fn unregister_tick(&self, handle: vise_handle_t) {
        if let Some(unregister) = self.table.unregister_tick {
            // SAFETY: plain value arguments.
            unsafe { unregister(self.table.ctx, handle) };
        }
    }

    /// `Some(true)` or `Some(false)` as the host answers, `None` when it cannot be asked.
    pub fn has_capability(&self, name: &str) -> Option<bool> {
        let query = self.table.query_capability?;
        let mut present: i32 = 0;
        // SAFETY: the view and `present` outlive the call.
        let status = unsafe {
            query(
                self.table.ctx,
                vise_str_view_t::from_str(name),
                &mut present,
            )
        };
        (status == VISE_OK).then_some(present != 0)
    }

    /// Looks a native up by its canonical name in the host's native map.
    pub fn resolve_native(&self, name: &str) -> Result<u64, vise_status_t> {
        let Some(resolve) = self.table.resolve_native_name else {
            return Err(VISE_ERR_NOT_SUPPORTED);
        };
        let mut hash: u64 = 0;
        // SAFETY: the view and `hash` outlive the call.
        let status = unsafe { resolve(self.table.ctx, vise_str_view_t::from_str(name), &mut hash) };
        status_to_result(status, hash)
    }

    /// Calls a native that returns nothing. One `u64` per script stack cell.
    /// Must be called on the script tick thread.
    pub fn invoke_native(&self, native: u64, cells: &[u64]) -> Result<(), vise_status_t> {
        let Some(invoke) = self.table.invoke_native else {
            return Err(VISE_ERR_NOT_SUPPORTED);
        };
        if cells.len() > VISE_NATIVE_MAX_ARGS {
            return Err(VISE_ERR_INVALID_ARG);
        }
        let mut call = vise_native_ctx_v1 {
            size: size_of::<vise_native_ctx_v1>() as u32,
            arg_count: cells.len() as u32,
            return_count: 0,
            flags: 0,
            args: [0; VISE_NATIVE_MAX_ARGS],
            returns: [0; VISE_NATIVE_MAX_RETURNS],
        };
        call.args[..cells.len()].copy_from_slice(cells);
        // SAFETY: `call` is a correctly sized, initialised context that outlives the call.
        let status = unsafe { invoke(self.table.ctx, native, &mut call) };
        status_to_result(status, ())
    }

    /// Needs a host at ABI 1.3 or newer.
    pub fn subscribe_event(
        &self,
        name: &str,
        callback: vise_event_fn,
    ) -> Result<vise_handle_t, vise_status_t> {
        let Some(subscribe) = self.table.subscribe_event else {
            return Err(VISE_ERR_NOT_SUPPORTED);
        };
        let mut handle = vise_handle_t::default();
        // SAFETY: the view and `handle` outlive the call.
        let status = unsafe {
            subscribe(
                self.table.ctx,
                vise_str_view_t::from_str(name),
                callback,
                std::ptr::null_mut(),
                &mut handle,
            )
        };
        status_to_result(status, handle)
    }

    pub fn unsubscribe_event(&self, handle: vise_handle_t) {
        if let Some(unsubscribe) = self.table.unsubscribe_event {
            // SAFETY: plain value arguments.
            unsafe { unsubscribe(self.table.ctx, handle) };
        }
    }

    /// Needs a host at ABI 1.4 or newer.
    pub fn register_hud(&self, callback: vise_hud_fn) -> Result<vise_handle_t, vise_status_t> {
        let Some(register) = self.table.register_hud else {
            return Err(VISE_ERR_NOT_SUPPORTED);
        };
        let mut handle = vise_handle_t::default();
        // SAFETY: `handle` outlives the call.
        let status =
            unsafe { register(self.table.ctx, callback, std::ptr::null_mut(), &mut handle) };
        status_to_result(status, handle)
    }

    pub fn unregister_hud(&self, handle: vise_handle_t) {
        if let Some(unregister) = self.table.unregister_hud {
            // SAFETY: plain value arguments.
            unsafe { unregister(self.table.ctx, handle) };
        }
    }
}

fn status_to_result<T>(status: vise_status_t, value: T) -> Result<T, vise_status_t> {
    if status == VISE_OK {
        Ok(value)
    } else {
        Err(status)
    }
}

/// `vise_status_name` from the header.
pub fn status_name(status: vise_status_t) -> &'static str {
    match status {
        0 => "ok",
        1 => "invalid_arg",
        2 => "abi_mismatch",
        3 => "not_supported",
        4 => "already_registered",
        5 => "out_of_memory",
        6 => "not_found",
        7 => "unavailable",
        8 => "internal",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected values are what gcc prints for the real vise.h (x86_64, LLP64 and LP64
    // agree: every field is fixed-width or pointer-sized).
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn layout_matches_the_c_header() {
        assert_eq!(size_of::<vise_str_view_t>(), 16);
        assert_eq!(size_of::<vise_handle_t>(), 8);
        assert_eq!(size_of::<vise_native_ctx_v1>(), 304);
        assert_eq!(offset_of!(vise_native_ctx_v1, args), 16);
        assert_eq!(offset_of!(vise_native_ctx_v1, returns), 272);
        assert_eq!(size_of::<vise_plugin_info_v1>(), 56);
        assert_eq!(offset_of!(vise_plugin_info_v1, name), 8);
        assert_eq!(offset_of!(vise_plugin_info_v1, author), 40);

        assert_eq!(size_of::<vise_draw_api_v1>(), 80);
        assert_eq!(offset_of!(vise_draw_api_v1, ctx), 8);
        assert_eq!(offset_of!(vise_draw_api_v1, viewport_width), 16);
        assert_eq!(offset_of!(vise_draw_api_v1, draw_rect), 24);
        assert_eq!(offset_of!(vise_draw_api_v1, draw_text), 48);
        assert_eq!(offset_of!(vise_draw_api_v1, measure_text), 56);
        assert_eq!(offset_of!(vise_draw_api_v1, draw_text_px), 64);

        assert_eq!(size_of::<vise_host_api_v1>(), 240);
        assert_eq!(offset_of!(vise_host_api_v1, ctx), 8);
        assert_eq!(offset_of!(vise_host_api_v1, log), 16);
        assert_eq!(offset_of!(vise_host_api_v1, register_tick), 24);
        assert_eq!(offset_of!(vise_host_api_v1, query_capability), 40);
        assert_eq!(offset_of!(vise_host_api_v1, invoke_native), 64);
        assert_eq!(offset_of!(vise_host_api_v1, resolve_native_name), 80);
        assert_eq!(offset_of!(vise_host_api_v1, is_menu_open), 88);
        assert_eq!(offset_of!(vise_host_api_v1, target_image), 96);
        assert_eq!(offset_of!(vise_host_api_v1, subscribe_event), 104);
        assert_eq!(offset_of!(vise_host_api_v1, emit_event), 120);
        assert_eq!(offset_of!(vise_host_api_v1, register_script), 128);
        assert_eq!(offset_of!(vise_host_api_v1, register_hud), 152);
        assert_eq!(offset_of!(vise_host_api_v1, unregister_hud), 160);
        assert_eq!(offset_of!(vise_host_api_v1, register_key), 168);
        assert_eq!(offset_of!(vise_host_api_v1, register_pause_entry), 184);
        assert_eq!(offset_of!(vise_host_api_v1, register_hook), 216);
        assert_eq!(offset_of!(vise_host_api_v1, read_log), 232);
        assert_eq!(MIN_HOST_TABLE_SIZE, 88);
    }

    #[test]
    fn a_null_or_short_table_is_refused() {
        assert_eq!(
            unsafe { HostApi::from_raw(std::ptr::null()) }.err(),
            Some(HostError::Null)
        );

        // SAFETY: all-zero is a valid table (see `HostApi::from_raw`).
        let mut table: vise_host_api_v1 = unsafe { MaybeUninit::zeroed().assume_init() };
        table.size = 40;
        table.abi_major = 1;
        table.abi_minor = 8;
        assert_eq!(
            unsafe { HostApi::from_raw(&table) }.err(),
            Some(HostError::TooSmall(40))
        );
    }

    #[test]
    fn a_wrong_abi_is_refused() {
        // SAFETY: all-zero is a valid table.
        let mut table: vise_host_api_v1 = unsafe { MaybeUninit::zeroed().assume_init() };
        table.size = size_of::<vise_host_api_v1>() as u32;
        table.abi_major = 2;
        table.abi_minor = 0;
        assert_eq!(
            unsafe { HostApi::from_raw(&table) }.err(),
            Some(HostError::AbiMajor(2))
        );

        table.abi_major = 1;
        table.abi_minor = 0;
        assert_eq!(
            unsafe { HostApi::from_raw(&table) }.err(),
            Some(HostError::AbiMinor(0))
        );

        table.abi_minor = 8;
        assert_eq!(
            unsafe { HostApi::from_raw(&table) }.err(),
            Some(HostError::MissingFunction("register_tick"))
        );
    }
}
