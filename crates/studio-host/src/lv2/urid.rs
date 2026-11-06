//! The URID map every LV2 instance shares: URIs to small integers and back. Ids start at 1 and
//! are never freed, so an unmapped string lives as long as the process.

use super::ffi::{LV2_URID_Map, LV2_URID_Unmap, LV2_URID};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::{Mutex, OnceLock};

#[derive(Default)]
struct Map {
    ids: HashMap<CString, LV2_URID>,
    /// By id - 1; the strings' heap buffers do not move when the map grows.
    uris: Vec<*const c_char>,
}

// SAFETY: the pointers are to the map's own never-freed strings.
unsafe impl Send for Map {}

fn map() -> &'static Mutex<Map> {
    static MAP: OnceLock<Mutex<Map>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

/// The id of `uri`, mapping it if new.
pub fn urid(uri: &CStr) -> LV2_URID {
    let mut m = map().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(id) = m.ids.get(uri) {
        return *id;
    }
    let owned = uri.to_owned();
    let ptr = owned.as_ptr();
    m.uris.push(ptr);
    let id = m.uris.len() as LV2_URID;
    m.ids.insert(owned, id);
    id
}

pub fn urid_str(uri: &str) -> LV2_URID {
    match CString::new(uri) {
        Ok(c) => urid(&c),
        Err(_) => 0,
    }
}

/// The URI of an id, if it was mapped.
pub fn uri(id: LV2_URID) -> Option<&'static CStr> {
    let m = map().lock().unwrap_or_else(|e| e.into_inner());
    let p = *m.uris.get((id as usize).checked_sub(1)?)?;
    // SAFETY: the string is owned by the map and never freed.
    Some(unsafe { CStr::from_ptr(p) })
}

unsafe extern "C" fn map_fn(_: *mut c_void, uri: *const c_char) -> LV2_URID {
    if uri.is_null() {
        return 0;
    }
    urid(CStr::from_ptr(uri))
}

unsafe extern "C" fn unmap_fn(_: *mut c_void, id: LV2_URID) -> *const c_char {
    uri(id).map_or(std::ptr::null(), |c| c.as_ptr())
}

pub struct Features {
    pub map: LV2_URID_Map,
    pub unmap: LV2_URID_Unmap,
}

// SAFETY: handles are null; the functions are thread-safe.
unsafe impl Sync for Features {}

pub static FEATURES: Features = Features {
    map: LV2_URID_Map {
        handle: std::ptr::null_mut(),
        map: Some(map_fn),
    },
    unmap: LV2_URID_Unmap {
        handle: std::ptr::null_mut(),
        unmap: Some(unmap_fn),
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_both_ways_and_keeps_ids() {
        let a = urid(c"http://example.org/a");
        let b = urid(c"http://example.org/b");
        assert!(a > 0 && b > 0 && a != b);
        assert_eq!(urid(c"http://example.org/a"), a);
        assert_eq!(uri(a), Some(c"http://example.org/a"));
        assert_eq!(uri(0), None);
        unsafe {
            let m = FEATURES.map.map.unwrap();
            assert_eq!(m(std::ptr::null_mut(), c"http://example.org/b".as_ptr()), b);
            let u = FEATURES.unmap.unmap.unwrap();
            assert_eq!(
                CStr::from_ptr(u(std::ptr::null_mut(), b)),
                c"http://example.org/b"
            );
        }
    }
}
