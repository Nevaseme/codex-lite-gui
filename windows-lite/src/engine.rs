//! Resolve the installed signed MSIX by its family instead of pinning an app version
//! or reading another process. An explicit nonstandard CODEX_BIN always wins.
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
    {
        return standalone;
    }
    bundled().map(Ok).unwrap_or(standalone)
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
