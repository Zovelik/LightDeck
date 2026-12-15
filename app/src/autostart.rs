//! Start with the system: an entry in the user's `Run` key on Windows, a desktop file
//! in `~/.config/autostart` on Linux. Off unless the user turns it on.

use std::io;
use std::path::Path;

/// What LightDeck is started with at login: in the background, its window hidden
/// where there is a tray icon.
pub const ARG: &str = "--background";

/// The command line that starts this program at login.
fn command(exe: &Path) -> String {
    format!("\"{}\" {ARG}", exe.display())
}

#[cfg(windows)]
mod system {
    use std::io;

    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW,
    };
    use windows::core::{HSTRING, PCWSTR};

    pub const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

    fn open(key: &str) -> io::Result<HKEY> {
        let mut h = HKEY::default();
        // SAFETY: the strings live for the call; `h` is written by the call.
        let r = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                None,
                &mut h,
                None,
            )
        };
        if r.is_ok() {
            Ok(h)
        } else {
            Err(io::Error::from_raw_os_error(r.0 as i32))
        }
    }

    fn close(h: HKEY) {
        // SAFETY: `h` was opened by `open`.
        let _ = unsafe { RegCloseKey(h) };
    }

    pub fn set(key: &str, name: &str, command: Option<&str>) -> io::Result<()> {
        let h = open(key)?;
        let name = HSTRING::from(name);
        // SAFETY: `h` is open; the buffers live for the calls.
        let r = unsafe {
            match command {
                Some(c) => {
                    let wide: Vec<u16> = c.encode_utf16().chain(Some(0)).collect();
                    let bytes =
                        std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
                    RegSetValueExW(h, &name, None, REG_SZ, Some(bytes))
                }
                None => {
                    let r = RegDeleteValueW(h, &name);
                    // Already absent is fine.
                    if r.0 == 2 { Default::default() } else { r }
                }
            }
        };
        close(h);
        if r.is_ok() {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(r.0 as i32))
        }
    }

    #[cfg(test)]
    pub fn get(key: &str, name: &str) -> Option<String> {
        let h = open(key).ok()?;
        let name = HSTRING::from(name);
        let mut size = 0u32;
        // SAFETY: `h` is open; the size is asked first, then the value read into a
        // buffer of that size.
        let value = unsafe {
            use windows::Win32::System::Registry::RegQueryValueExW;
            if RegQueryValueExW(h, &name, None, None, None, Some(&mut size)).is_err() {
                None
            } else {
                let mut buf = vec![0u16; (size as usize).div_ceil(2)];
                let r = RegQueryValueExW(
                    h,
                    &name,
                    None,
                    None,
                    Some(buf.as_mut_ptr().cast::<u8>()),
                    Some(&mut size),
                );
                r.is_ok().then(|| {
                    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                    String::from_utf16_lossy(&buf[..end])
                })
            }
        };
        close(h);
        value
    }
}

/// Starts LightDeck at login, or no longer.
pub fn set(on: bool) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    #[cfg(windows)]
    {
        system::set(
            system::KEY,
            "LightDeck",
            on.then(|| command(&exe)).as_deref(),
        )
    }
    #[cfg(not(windows))]
    {
        let Some(dir) = dirs::config_dir().map(|d| d.join("autostart")) else {
            return Ok(());
        };
        set_desktop(&dir, on, &exe)
    }
}

/// The desktop file starting LightDeck at login, in `dir`, or none.
#[cfg_attr(windows, allow(dead_code))]
fn set_desktop(dir: &Path, on: bool, exe: &Path) -> io::Result<()> {
    let file = dir.join("lightdeck.desktop");
    if on {
        std::fs::create_dir_all(dir)?;
        std::fs::write(
            &file,
            format!(
                "[Desktop Entry]\nType=Application\nName=LightDeck\nExec={}\nIcon=lightdeck\nX-GNOME-Autostart-enabled=true\n",
                command(exe)
            ),
        )
    } else {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_starts_in_the_background() {
        assert_eq!(
            command(Path::new("C:/Program Files/LightDeck/lightdeck.exe")),
            "\"C:/Program Files/LightDeck/lightdeck.exe\" --background"
        );
    }

    #[test]
    fn the_desktop_file_comes_and_goes() {
        let dir = std::env::temp_dir().join(format!("lightdeck-autostart-{}", std::process::id()));
        set_desktop(&dir, true, Path::new("/usr/bin/lightdeck")).unwrap();
        let text = std::fs::read_to_string(dir.join("lightdeck.desktop")).unwrap();
        assert!(text.contains("Exec=\"/usr/bin/lightdeck\" --background"));
        set_desktop(&dir, false, Path::new("/usr/bin/lightdeck")).unwrap();
        assert!(!dir.join("lightdeck.desktop").exists());
        set_desktop(&dir, false, Path::new("/usr/bin/lightdeck")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// In a key of its own, never the real `Run` key.
    #[cfg(windows)]
    #[test]
    fn the_registry_value_comes_and_goes() {
        let key = format!(r"Software\LightDeckTest{}", std::process::id());
        system::set(&key, "LightDeck", Some("\"x.exe\" --background")).unwrap();
        assert_eq!(
            system::get(&key, "LightDeck").as_deref(),
            Some("\"x.exe\" --background")
        );
        system::set(&key, "LightDeck", None).unwrap();
        assert_eq!(system::get(&key, "LightDeck"), None);
        system::set(&key, "LightDeck", None).unwrap();
        // The test key itself goes too.
        let wide: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a null-terminated path under the user's own hive.
        unsafe {
            let _ = windows::Win32::System::Registry::RegDeleteKeyW(
                windows::Win32::System::Registry::HKEY_CURRENT_USER,
                windows::core::PCWSTR(wide.as_ptr()),
            );
        }
    }
}
