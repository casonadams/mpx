#[cfg(unix)]
pub(crate) fn username(uid: u32) -> Option<String> {
    field(uid, |entry| entry.pw_name)
}

pub(crate) fn login_shell() -> Option<String> {
    #[cfg(unix)]
    {
        // SAFETY: getuid takes no arguments and returns the real user ID.
        field(unsafe { libc::getuid() }, |entry| entry.pw_shell)
    }
    #[cfg(not(unix))]
    None
}

#[cfg(unix)]
fn field(uid: u32, select: impl FnOnce(&libc::passwd) -> *const libc::c_char) -> Option<String> {
    let mut buf = [0u8; 16384];
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut result = std::ptr::null_mut();
    // SAFETY: on success getpwuid_r either returns null or initializes entry and its strings in buf.
    unsafe {
        if libc::getpwuid_r(
            uid,
            entry.as_mut_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut result,
        ) != 0
            || result.is_null()
        {
            return None;
        }
        let value = select(&*result);
        if value.is_null() {
            return None;
        }
        Some(
            std::ffi::CStr::from_ptr(value)
                .to_string_lossy()
                .into_owned(),
        )
    }
}
