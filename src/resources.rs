use log::{debug, warn};
use openvr as vr;
use std::ffi::{CStr, c_char};
use std::path::{Path, PathBuf};

#[derive(Default, macros::InterfaceImpl)]
#[interface = "IVRResources"]
#[versions(001)]
pub struct Resources {
    vtables: Vtables,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn steamvr_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(compat) = std::env::var("STEAM_COMPAT_CLIENT_INSTALL_PATH") {
        candidates.push(PathBuf::from(compat).join("steamapps/common/SteamVR"));
    }
    if let Some(home) = home_dir() {
        candidates.extend([
            home.join(".local/share/Steam/steamapps/common/SteamVR"),
            home.join(".steam/steam/steamapps/common/SteamVR"),
            home.join(".steam/root/steamapps/common/SteamVR"),
        ]);
    }
    candidates.into_iter().find(|p| p.is_dir())
}

fn driver_resources(driver: &str) -> Option<PathBuf> {
    let steamvr = steamvr_root()?;
    let path = match driver {
        "runtime" => steamvr.join("resources"),
        other => steamvr.join("drivers").join(other).join("resources"),
    };
    path.is_dir().then_some(path)
}

/// Expand `{driver}/rest` plus an optional resource type directory into a real path.
fn resolve_resource(name: &str, type_dir: &str) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }

    let (driver, rest) = if let Some(inner) = name.strip_prefix('{') {
        let (drv, rest) = inner.split_once('}')?;
        (Some(drv), rest.trim_start_matches('/').to_string())
    } else {
        (None, name.to_string())
    };

    let base = match driver {
        Some(drv) => driver_resources(drv)?,
        None => steamvr_root()?.join("resources"),
    };

    let mut path = base;
    if !type_dir.is_empty() && !rest.starts_with(type_dir) {
        path.push(type_dir);
    }
    if !rest.is_empty() {
        path.push(rest);
    }
    debug!("resolved resource {name:?} (type={type_dir:?}) → {path:?}");
    path.exists().then_some(path)
}

fn path_for_game(path: &Path) -> String {
    let unix = path.to_string_lossy();
    if std::env::var_os("WINEPREFIX").is_some()
        || std::env::var_os("STEAM_COMPAT_DATA_PATH").is_some()
    {
        format!("Z:{}", unix.replace('/', "\\"))
    } else {
        unix.into_owned()
    }
}

fn write_cstr(dst: &mut [u8], s: &str) -> u32 {
    let bytes = s.as_bytes();
    let needed = bytes.len() + 1;
    if dst.len() >= needed {
        dst[..bytes.len()].copy_from_slice(bytes);
        dst[bytes.len()] = 0;
    }
    needed as u32
}

impl vr::IVRResources001_Interface for Resources {
    fn LoadSharedResource(
        &self,
        resource_name: *const c_char,
        buffer: *mut c_char,
        buffer_len: u32,
    ) -> u32 {
        let name = unsafe { CStr::from_ptr(resource_name) }.to_string_lossy();
        let Some(path) = resolve_resource(&name, "") else {
            warn!("LoadSharedResource: could not resolve {name:?}");
            return 0;
        };
        let Ok(data) = std::fs::read(&path) else {
            warn!("LoadSharedResource: failed to read {path:?}");
            return 0;
        };
        if !buffer.is_null() && buffer_len as usize >= data.len() {
            unsafe {
                std::ptr::copy_nonoverlapping(data.as_ptr(), buffer as *mut u8, data.len());
            }
        }
        debug!(
            "LoadSharedResource: {name} → {} bytes from {path:?}",
            data.len()
        );
        data.len() as u32
    }

    fn GetResourceFullPath(
        &self,
        resource_name: *const c_char,
        resource_type_directory: *const c_char,
        path_buffer: *mut c_char,
        buffer_len: u32,
    ) -> u32 {
        let name = unsafe { CStr::from_ptr(resource_name) }.to_string_lossy();
        let type_dir = if resource_type_directory.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(resource_type_directory) }
                .to_string_lossy()
                .into_owned()
        };
        let Some(path) = resolve_resource(&name, &type_dir) else {
            warn!("GetResourceFullPath: could not resolve {name:?} type={type_dir:?}");
            return 0;
        };
        let rendered = path_for_game(&path);
        debug!("GetResourceFullPath: {name} → {rendered}");
        let buf = if path_buffer.is_null() || buffer_len == 0 {
            &mut []
        } else {
            unsafe { std::slice::from_raw_parts_mut(path_buffer as *mut u8, buffer_len as usize) }
        };
        write_cstr(buf, &rendered)
    }
}
