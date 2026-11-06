//! The parts of the LV2 C API the host uses (lv2core, urid, atom, options, worker, state), as
//! `repr(C)` types. Field order and types follow the LV2 headers.

#![allow(non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_void};

pub type LV2_Handle = *mut c_void;
pub type LV2_URID = u32;

#[repr(C)]
pub struct LV2_Feature {
    pub uri: *const c_char,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct LV2_Descriptor {
    pub uri: *const c_char,
    pub instantiate: Option<
        unsafe extern "C" fn(
            descriptor: *const LV2_Descriptor,
            sample_rate: f64,
            bundle_path: *const c_char,
            features: *const *const LV2_Feature,
        ) -> LV2_Handle,
    >,
    pub connect_port:
        Option<unsafe extern "C" fn(instance: LV2_Handle, port: u32, data: *mut c_void)>,
    pub activate: Option<unsafe extern "C" fn(instance: LV2_Handle)>,
    pub run: Option<unsafe extern "C" fn(instance: LV2_Handle, sample_count: u32)>,
    pub deactivate: Option<unsafe extern "C" fn(instance: LV2_Handle)>,
    pub cleanup: Option<unsafe extern "C" fn(instance: LV2_Handle)>,
    pub extension_data: Option<unsafe extern "C" fn(uri: *const c_char) -> *const c_void>,
}

pub type DescriptorFn = unsafe extern "C" fn(index: u32) -> *const LV2_Descriptor;

#[repr(C)]
pub struct LV2_URID_Map {
    pub handle: *mut c_void,
    pub map: Option<unsafe extern "C" fn(handle: *mut c_void, uri: *const c_char) -> LV2_URID>,
}

#[repr(C)]
pub struct LV2_URID_Unmap {
    pub handle: *mut c_void,
    pub unmap: Option<unsafe extern "C" fn(handle: *mut c_void, urid: LV2_URID) -> *const c_char>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LV2_Atom {
    pub size: u32,
    pub type_: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LV2_Atom_Sequence_Body {
    pub unit: u32,
    pub pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LV2_Atom_Sequence {
    pub atom: LV2_Atom,
    pub body: LV2_Atom_Sequence_Body,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LV2_Atom_Event {
    pub frames: i64,
    pub body: LV2_Atom,
}

pub const LV2_OPTIONS_INSTANCE: u32 = 0;

#[repr(C)]
pub struct LV2_Options_Option {
    pub context: u32,
    pub subject: u32,
    pub key: LV2_URID,
    pub size: u32,
    pub type_: LV2_URID,
    pub value: *const c_void,
}

pub type LV2_Worker_Status = u32;
pub const LV2_WORKER_SUCCESS: LV2_Worker_Status = 0;
pub const LV2_WORKER_ERR_UNKNOWN: LV2_Worker_Status = 1;
pub const LV2_WORKER_ERR_NO_SPACE: LV2_Worker_Status = 2;

pub type LV2_Worker_Respond_Function =
    unsafe extern "C" fn(handle: *mut c_void, size: u32, data: *const c_void) -> LV2_Worker_Status;

#[repr(C)]
pub struct LV2_Worker_Interface {
    pub work: Option<
        unsafe extern "C" fn(
            instance: LV2_Handle,
            respond: LV2_Worker_Respond_Function,
            handle: *mut c_void,
            size: u32,
            data: *const c_void,
        ) -> LV2_Worker_Status,
    >,
    pub work_response: Option<
        unsafe extern "C" fn(
            instance: LV2_Handle,
            size: u32,
            body: *const c_void,
        ) -> LV2_Worker_Status,
    >,
    pub end_run: Option<unsafe extern "C" fn(instance: LV2_Handle) -> LV2_Worker_Status>,
}

#[repr(C)]
pub struct LV2_Worker_Schedule {
    pub handle: *mut c_void,
    pub schedule_work: Option<
        unsafe extern "C" fn(
            handle: *mut c_void,
            size: u32,
            data: *const c_void,
        ) -> LV2_Worker_Status,
    >,
}

pub type LV2_State_Status = u32;
pub const LV2_STATE_SUCCESS: LV2_State_Status = 0;
pub const LV2_STATE_ERR_UNKNOWN: LV2_State_Status = 1;
pub const LV2_STATE_ERR_NO_PROPERTY: LV2_State_Status = 5;
pub const LV2_STATE_IS_POD: u32 = 1;
pub const LV2_STATE_IS_PORTABLE: u32 = 2;

pub type LV2_State_Store_Function = unsafe extern "C" fn(
    handle: *mut c_void,
    key: u32,
    value: *const c_void,
    size: usize,
    type_: u32,
    flags: u32,
) -> LV2_State_Status;

pub type LV2_State_Retrieve_Function = unsafe extern "C" fn(
    handle: *mut c_void,
    key: u32,
    size: *mut usize,
    type_: *mut u32,
    flags: *mut u32,
) -> *const c_void;

#[repr(C)]
pub struct LV2_State_Interface {
    pub save: Option<
        unsafe extern "C" fn(
            instance: LV2_Handle,
            store: LV2_State_Store_Function,
            handle: *mut c_void,
            flags: u32,
            features: *const *const LV2_Feature,
        ) -> LV2_State_Status,
    >,
    pub restore: Option<
        unsafe extern "C" fn(
            instance: LV2_Handle,
            retrieve: LV2_State_Retrieve_Function,
            handle: *mut c_void,
            flags: u32,
            features: *const *const LV2_Feature,
        ) -> LV2_State_Status,
    >,
}

pub const URID_MAP: &std::ffi::CStr = c"http://lv2plug.in/ns/ext/urid#map";
pub const URID_UNMAP: &std::ffi::CStr = c"http://lv2plug.in/ns/ext/urid#unmap";
pub const OPTIONS: &std::ffi::CStr = c"http://lv2plug.in/ns/ext/options#options";
pub const BOUNDED_BLOCK: &std::ffi::CStr = c"http://lv2plug.in/ns/ext/buf-size#boundedBlockLength";
pub const WORKER_SCHEDULE: &std::ffi::CStr = c"http://lv2plug.in/ns/ext/worker#schedule";
pub const WORKER_INTERFACE: &std::ffi::CStr = c"http://lv2plug.in/ns/ext/worker#interface";
pub const STATE_INTERFACE: &std::ffi::CStr = c"http://lv2plug.in/ns/ext/state#interface";
