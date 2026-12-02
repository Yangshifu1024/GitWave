#![cfg(windows)]

use std::{ffi::OsStr, os::windows::ffi::OsStrExt, ptr};
use windows_sys::Win32::UI::Shell::ExtractIconExW;

#[test]
fn application_executable_has_an_icon() {
    let path: Vec<u16> = OsStr::new(env!("CARGO_BIN_EXE_gitwave-gpui"))
        .encode_wide()
        .chain([0])
        .collect();
    // SAFETY: The path is NUL-terminated and index -1 with null outputs only
    // counts icon groups. It does not allocate Windows icon handles.
    let count = unsafe { ExtractIconExW(path.as_ptr(), -1, ptr::null_mut(), ptr::null_mut(), 0) };
    assert_eq!(
        count, 1,
        "the Windows executable should contain one icon group"
    );
}
