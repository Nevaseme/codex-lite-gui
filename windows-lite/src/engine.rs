//! Prefer a current stable CLI. Fall back to the desktop engine on old installs.
use crate::shared;
use std::{env, ffi::OsString, io, os::windows::ffi::OsStringExt, path::PathBuf};
use windows_sys::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};

pub fn choose() -> io::Result<PathBuf> {
    let standalone = shared::cli();
    let default = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join(r"Programs\OpenAI\Codex\bin\codex.exe"));
    if env::var_os("CODEX_LITE_STANDALONE").is_some()
        || env::var_os("CODEX_BIN").is_some_and(|p| Some(PathBuf::from(p)) != default)
        || (env::var_os("CODEX_LITE_BUNDLED").is_none()
            && standalone.as_deref().is_ok_and(current_package))
    {
        return standalone;
    }
    bundled().map(Ok).unwrap_or(standalone)
}

fn current_package(exe: &std::path::Path) -> bool {
    let Some(path) = exe
        .canonicalize()
        .ok()
        .and_then(|p| Some(p.parent()?.parent()?.join("codex-package.json")))
    else {
        return false;
    };
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let Ok(metadata) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    metadata["version"].as_str().is_some_and(compatible)
}

fn compatible(s: &str) -> bool {
    let mut numbers = s.split('.').map(|v| v.parse::<u32>());
    matches!((numbers.next(), numbers.next(), numbers.next(), numbers.next()),
        (Some(Ok(major)), Some(Ok(minor)), Some(Ok(_)), None) if (major,minor) >= (0,179))
}

#[test]
fn prefer_tested_stable_and_newer() {
    assert!(compatible("0.179.0") && compatible("1.0.1"));
    assert!(!compatible("0.146.0") && !compatible("0.179.0-alpha.5.1"));
    assert!(!compatible("0.179") && !compatible("garbage"));
}

fn bundled() -> Option<PathBuf> {
    let family: Vec<_> = "OpenAI.Codex_2p2nqsd0c76g0"
        .encode_utf16()
        .chain([0])
        .collect();
    let mut count = 0;
    let mut length = 0;
    // The second call fills both arrays, and all returned pointers borrow buffer.
    unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            std::ptr::null_mut(),
            &mut length,
            std::ptr::null_mut(),
        );
        if count == 0 || count > 128 || length > 65536 {
            return None;
        }
        let mut names = vec![std::ptr::null_mut(); count as usize];
        let mut buffer = vec![0u16; length as usize];
        if GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            names.as_mut_ptr(),
            &mut length,
            buffer.as_mut_ptr(),
        ) != 0
        {
            return None;
        }
        for name in names.into_iter().take(count as usize) {
            let mut dir = vec![0u16; 32768];
            let mut size = dir.len() as u32;
            if name.is_null()
                || GetPackagePathByFullName(name, &mut size, dir.as_mut_ptr()) != 0
                || size < 2
            {
                continue;
            }
            let file = PathBuf::from(OsString::from_wide(&dir[..size as usize - 1]))
                .join(r"app\resources\codex.exe");
            if file.is_file() {
                return Some(file);
            }
        }
    }
    None
}
