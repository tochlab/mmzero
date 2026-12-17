use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use image::ImageEncoder as _;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegSetValueExW,
};

use crate::icon_shape;

pub(crate) const APP_USER_MODEL_ID: &str = "dev.tochlab.mmzero";
const APP_USER_MODEL_KEY: &str = r"Software\Classes\AppUserModelId\dev.tochlab.mmzero";
const DISPLAY_NAME: &str = "mmzero";
const NOTIFICATION_ICON_NAME: &str = "notification-icon.png";
const NOTIFICATION_ICON_SIZE: usize = 128;

pub(crate) fn register_app_identity() {
    if let Err(error) = try_register_app_identity() {
        eprintln!("mmzero warning: failed to register the Windows app identity: {error}");
    }
}

fn try_register_app_identity() -> Result<(), String> {
    let icon = notification_icon_path().and_then(|path| match write_notification_icon(&path) {
        Ok(()) => Some(path),
        Err(error) => {
            eprintln!("mmzero warning: failed to write the Windows notification icon: {error}");
            None
        }
    });
    let key = RegistryKey::create(APP_USER_MODEL_KEY)?;
    key.set_string("DisplayName", OsStr::new(DISPLAY_NAME))?;
    if let Some(path) = icon {
        key.set_string("IconUri", path.as_os_str())?;
    }
    Ok(())
}

struct RegistryKey(HKEY);

impl RegistryKey {
    fn create(path: &str) -> Result<Self, String> {
        let mut key: HKEY = std::ptr::null_mut();
        let path = wide(path);
        // SAFETY: path is a NUL-terminated UTF-16 string; key and disposition pointers are valid.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!(
                "failed to create the AppUserModelId registry key: {status}"
            ));
        }
        Ok(Self(key))
    }

    fn set_string(&self, name: &str, value: &OsStr) -> Result<(), String> {
        let wide_name = wide(name);
        let value: Vec<u16> = value.encode_wide().chain(std::iter::once(0)).collect();
        let bytes =
            u32::try_from(value.len() * 2).map_err(|_| "registry value is too large".to_owned())?;
        // SAFETY: self.0 is an open key; wide_name is a NUL-terminated UTF-16 string; value is
        // valid for the given byte length.
        let status = unsafe {
            RegSetValueExW(
                self.0,
                wide_name.as_ptr(),
                0,
                REG_SZ,
                value.as_ptr().cast(),
                bytes,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!("failed to set the {name} registry value: {status}"));
        }
        Ok(())
    }
}

impl Drop for RegistryKey {
    fn drop(&mut self) {
        // SAFETY: self.0 is an open registry key returned by RegCreateKeyExW and closed once.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn notification_icon_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA").filter(|value| !value.is_empty())?;
    Some(
        PathBuf::from(appdata)
            .join("mmzero")
            .join(NOTIFICATION_ICON_NAME),
    )
}

fn write_notification_icon(path: &Path) -> Result<(), String> {
    let rgba = icon_shape::app_icon_rgba(NOTIFICATION_ICON_SIZE);
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &rgba,
            NOTIFICATION_ICON_SIZE as u32,
            NOTIFICATION_ICON_SIZE as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| error.to_string())?;
    if fs::read(path).ok().as_deref() == Some(png.as_slice()) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(path, png).map_err(|error| error.to_string())
}
