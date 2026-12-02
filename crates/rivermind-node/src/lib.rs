//! RiverMind Poker's Node addon (P9.3a): serving-bundle files mapped into the
//! web server instead of read into memory of its own.
//!
//! `map(path)` returns an `ArrayBuffer` over the file, mapped copy-on-write
//! (`MAP_PRIVATE`). Its pages are the page cache's, so the live server, a
//! release candidate beside it and the next restart share one copy, and the
//! kernel may drop them under memory pressure and read them back, as it cannot
//! with private memory. A write through the buffer would copy only the page it
//! touches and never reach the file; the bots never write. The caller hashes
//! every byte before trusting it (`loadBundle` in `web/src/lib/server/bots/bundle.ts`).
//!
//! The binding is Node-API's C interface, written out by hand: one function
//! needs no framework, and Node-API's ABI is stable across Node versions.

use std::fs::File;
use std::io;
use std::path::Path;

use memmap2::{MmapMut, MmapOptions};

/// Map a whole file copy-on-write. An empty file has no mapping (`None`).
pub fn map_file(path: &Path) -> io::Result<Option<MmapMut>> {
    let file = File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Ok(None);
    }
    // Never `populate` (MAP_POPULATE): on a private writable mapping Linux
    // pre-faults with writes, which copies every page and shares none.
    // SAFETY: the bundles are root-owned files nobody changes while they are
    // served; a truncated file would fault, never be read wrong. Every byte is
    // hashed against the manifest before it is used.
    let map = unsafe { MmapOptions::new().map_copy(&file)? };
    Ok(Some(map))
}

// The Node-API binding. Left out of the test build, which has no Node to link against.
#[cfg(not(test))]
mod node {
    use super::map_file;
    use memmap2::MmapMut;
    use std::ffi::{CString, c_char, c_void};
    use std::path::Path;
    use std::ptr;

    type Env = *mut c_void;
    type Value = *mut c_void;
    type CallbackInfo = *mut c_void;
    type Status = i32;
    type Finalize = unsafe extern "C" fn(env: Env, data: *mut c_void, hint: *mut c_void);
    type Callback = unsafe extern "C" fn(env: Env, info: CallbackInfo) -> Value;

    const OK: Status = 0;

    // Node's own symbols (node_api.h), resolved when Node loads the addon.
    unsafe extern "C" {
        fn napi_get_cb_info(
            env: Env,
            info: CallbackInfo,
            argc: *mut usize,
            argv: *mut Value,
            this: *mut Value,
            data: *mut *mut c_void,
        ) -> Status;
        fn napi_get_value_string_utf8(
            env: Env,
            value: Value,
            buf: *mut c_char,
            size: usize,
            result: *mut usize,
        ) -> Status;
        fn napi_create_external_arraybuffer(
            env: Env,
            data: *mut c_void,
            length: usize,
            finalize: Option<Finalize>,
            hint: *mut c_void,
            result: *mut Value,
        ) -> Status;
        fn napi_create_arraybuffer(env: Env, length: usize, data: *mut *mut c_void, result: *mut Value) -> Status;
        fn napi_create_function(
            env: Env,
            name: *const c_char,
            length: usize,
            callback: Callback,
            data: *mut c_void,
            result: *mut Value,
        ) -> Status;
        fn napi_set_named_property(env: Env, object: Value, name: *const c_char, value: Value) -> Status;
        fn napi_throw_error(env: Env, code: *const c_char, message: *const c_char) -> Status;
    }

    /// Throw a JavaScript `Error` and return no value.
    unsafe fn throw(env: Env, message: &str) -> Value {
        let message = CString::new(message.replace('\0', " ")).unwrap_or_default();
        // SAFETY: env is the live environment of this call; both strings are C strings.
        unsafe { napi_throw_error(env, ptr::null(), message.as_ptr()) };
        ptr::null_mut()
    }

    /// The path argument of a call, as UTF-8.
    unsafe fn path_argument(env: Env, info: CallbackInfo) -> Result<String, &'static str> {
        let mut argc = 1usize;
        let mut argv: Value = ptr::null_mut();
        // SAFETY: argv has room for argc values.
        let status = unsafe { napi_get_cb_info(env, info, &mut argc, &mut argv, ptr::null_mut(), ptr::null_mut()) };
        if status != OK || argc < 1 {
            return Err("map(path) needs a path");
        }
        let mut length = 0usize;
        // SAFETY: a null buffer asks only for the length.
        if unsafe { napi_get_value_string_utf8(env, argv, ptr::null_mut(), 0, &mut length) } != OK {
            return Err("map(path) needs a string");
        }
        let mut bytes = vec![0u8; length + 1];
        let mut written = 0usize;
        // SAFETY: bytes has length + 1 bytes, room for the string and its NUL.
        let status =
            unsafe { napi_get_value_string_utf8(env, argv, bytes.as_mut_ptr().cast(), bytes.len(), &mut written) };
        if status != OK {
            return Err("map(path) could not read its path");
        }
        bytes.truncate(written);
        String::from_utf8(bytes).map_err(|_| "map(path) needs UTF-8")
    }

    /// Unmap a file once JavaScript holds no view of its buffer.
    unsafe extern "C" fn release(_env: Env, _data: *mut c_void, hint: *mut c_void) {
        // SAFETY: hint is the Box made in `map` and is released once, here.
        drop(unsafe { Box::from_raw(hint.cast::<MmapMut>()) });
    }

    /// `map(path: string): ArrayBuffer`.
    unsafe extern "C" fn map(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let path = match unsafe { path_argument(env, info) } {
            Ok(path) => path,
            Err(message) => return unsafe { throw(env, message) },
        };
        let mut result: Value = ptr::null_mut();
        match map_file(Path::new(&path)) {
            Err(error) => unsafe { throw(env, &format!("cannot map {path}: {error}")) },
            Ok(None) => {
                let mut data: *mut c_void = ptr::null_mut();
                // SAFETY: a fresh, empty buffer.
                if unsafe { napi_create_arraybuffer(env, 0, &mut data, &mut result) } != OK {
                    return unsafe { throw(env, "cannot make an empty buffer") };
                }
                result
            }
            Ok(Some(mut map)) => {
                let data = map.as_mut_ptr().cast::<c_void>();
                let length = map.len();
                let hint = Box::into_raw(Box::new(map));
                // SAFETY: the mapping lives in the Box until `release` drops it, after
                // the buffer is collected; moving the Box does not move the pages.
                let status = unsafe {
                    napi_create_external_arraybuffer(env, data, length, Some(release), hint.cast(), &mut result)
                };
                if status != OK {
                    // SAFETY: Node did not take the Box, so it is still ours.
                    drop(unsafe { Box::from_raw(hint) });
                    return unsafe { throw(env, "this Node cannot hold an external buffer") };
                }
                result
            }
        }
    }

    /// Node-API's entry point: the module's exports get `map`.
    ///
    /// # Safety
    ///
    /// Called by Node alone, once per environment, with that environment and its
    /// exports object.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn napi_register_module_v1(env: Env, exports: Value) -> Value {
        let mut function: Value = ptr::null_mut();
        let name = c"map";
        // SAFETY: env and exports are Node's; the name is a C string of 3 bytes.
        unsafe {
            if napi_create_function(env, name.as_ptr(), 3, map, ptr::null_mut(), &mut function) != OK
                || napi_set_named_property(env, exports, name.as_ptr(), function) != OK
            {
                return throw(env, "cannot register map");
            }
        }
        exports
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_mapped_file_reads_as_its_bytes_and_writes_never_reach_it() {
        let dir = std::env::temp_dir().join(format!("rivermind-node-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("strategy.u8");
        let bytes: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
        fs::write(&path, &bytes).unwrap();
        let mut map = map_file(&path).unwrap().unwrap();
        assert_eq!(&map[..], &bytes[..]);
        map[0] ^= 0xff;
        map[99_999] ^= 0xff;
        drop(map);
        assert_eq!(fs::read(&path).unwrap(), bytes);

        let empty = dir.join("empty");
        fs::write(&empty, []).unwrap();
        assert!(map_file(&empty).unwrap().is_none());
        assert!(map_file(&dir.join("missing")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
