//! Named pipes only their user may open. Made with no security of its own, a
//! pipe gets Windows' default: read access for Everyone and the anonymous
//! account besides its creator, so another user on the machine could open it.

#[cfg(windows)]
pub use windows::{current_user_sid, pipe_trustees, private_pipe};

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use core::ffi::c_void;
    use std::io;
    use std::os::windows::io::AsRawHandle;

    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    type Handle = *mut c_void;

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER: i32 = 1;
    const SDDL_REVISION_1: u32 = 1;
    const SE_KERNEL_OBJECT: i32 = 6;
    const DACL_SECURITY_INFORMATION: u32 = 0x4;

    #[repr(C)]
    struct SecurityAttributes {
        length: u32,
        descriptor: *mut c_void,
        inherit: i32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(token: Handle, class: i32, info: *mut c_void, length: u32, needed: *mut u32) -> i32;
        fn ConvertSidToStringSidW(sid: *mut c_void, text: *mut *mut u16) -> i32;
        fn ConvertStringSidToSidW(text: *const u16, sid: *mut *mut c_void) -> i32;
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text: *const u16,
            revision: u32,
            descriptor: *mut *mut c_void,
            size: *mut u32,
        ) -> i32;
        fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor: *mut c_void,
            revision: u32,
            information: u32,
            text: *mut *mut u16,
            length: *mut u32,
        ) -> i32;
        fn GetSecurityInfo(
            handle: Handle,
            kind: i32,
            information: u32,
            owner: *mut *mut c_void,
            group: *mut *mut c_void,
            dacl: *mut *mut c_void,
            sacl: *mut *mut c_void,
            descriptor: *mut *mut c_void,
        ) -> u32;
    }

    /// Memory Windows handed out with `LocalAlloc`, freed when dropped.
    struct Local(*mut c_void);

    impl Drop for Local {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the pointer came from a call that allocates with
                // `LocalAlloc` and is freed here once, nowhere else.
                unsafe {
                    LocalFree(self.0);
                }
            }
        }
    }

    /// A zero-ended UTF-16 text Windows wrote, as a `String`.
    ///
    /// # Safety
    /// `text` points to a readable UTF-16 text that ends in a zero.
    unsafe fn read_wide(text: *const u16) -> String {
        let mut len = 0;
        // SAFETY: the caller promises a zero ends the text, so every unit up
        // to it can be read.
        unsafe {
            while *text.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(core::slice::from_raw_parts(text, len))
        }
    }

    /// This process's user, as a SID text (`S-1-5-21-…`).
    pub fn current_user_sid() -> io::Result<String> {
        let mut token: Handle = core::ptr::null_mut();
        // SAFETY: the pseudo-handle of this process needs no closing, and
        // `token` is written only on success.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // TOKEN_USER holds a pointer into the same buffer; u64s keep it aligned.
        let mut buf = vec![0u64; 64];
        let mut needed = 0u32;
        let size = u32::try_from(buf.len() * 8).unwrap_or(u32::MAX);
        // SAFETY: `buf` is `size` bytes, writable and aligned for TOKEN_USER;
        // the token is open, and closed right after.
        let ok = unsafe {
            let ok = GetTokenInformation(token, TOKEN_USER, buf.as_mut_ptr().cast(), size, &mut needed);
            CloseHandle(token);
            ok
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: TOKEN_USER starts with SID_AND_ATTRIBUTES, which starts with
        // the SID's pointer; `buf` is aligned for it and Windows filled it.
        let sid = unsafe { buf.as_ptr().cast::<*mut c_void>().read() };
        let mut text: *mut u16 = core::ptr::null_mut();
        // SAFETY: `sid` points into `buf`, which lives past the call; Windows
        // allocates `text`, freed by `Local`.
        if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let text = Local(text.cast());
        // SAFETY: Windows wrote a zero-ended text there.
        Ok(unsafe { read_wide(text.0.cast()) })
    }

    /// Makes an instance of the pipe `name` that only this process's user and
    /// the system may open, whatever else `options` says.
    pub fn private_pipe(options: &ServerOptions, name: &str) -> io::Result<NamedPipeServer> {
        // Protected (`P`), so nothing is inherited: full access for the user
        // and the system, and nobody else is named, so nobody else gets any.
        let sddl = format!("D:P(A;;GA;;;{})(A;;GA;;;SY)", current_user_sid()?);
        let wide: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
        let mut descriptor: *mut c_void = core::ptr::null_mut();
        // SAFETY: `wide` ends in a zero and outlives the call; Windows
        // allocates the descriptor, freed by `Local`.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                core::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let descriptor = Local(descriptor);
        let mut attributes = SecurityAttributes {
            length: u32::try_from(size_of::<SecurityAttributes>()).unwrap_or(0),
            descriptor: descriptor.0,
            inherit: 0,
        };
        // SAFETY: `attributes` is a SECURITY_ATTRIBUTES whose descriptor is
        // valid; both outlive the call, and CreateNamedPipeW copies the
        // descriptor rather than keeping it.
        unsafe {
            options.create_with_security_attributes_raw(name, (&mut attributes as *mut SecurityAttributes).cast())
        }
    }

    /// A trustee as SDDL writes it, a short name or a SID text, as a SID text: SDDL
    /// writes some accounts by a short name (`SY` the system, `WD` Everyone), and
    /// some users so too (`LA`, when this process runs as the built-in Administrator).
    fn sid_text(trustee: &str) -> io::Result<String> {
        let wide: Vec<u16> = trustee.encode_utf16().chain([0]).collect();
        let mut sid: *mut c_void = core::ptr::null_mut();
        // SAFETY: `wide` ends in a zero and outlives the call; Windows
        // allocates the SID, freed by `Local`.
        if unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut sid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let sid = Local(sid);
        let mut text: *mut u16 = core::ptr::null_mut();
        // SAFETY: `sid` is a valid SID until `sid` drops, after this; Windows
        // allocates `text`, freed by `Local`.
        if unsafe { ConvertSidToStringSidW(sid.0, &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let text = Local(text.cast());
        // SAFETY: Windows wrote a zero-ended text there.
        Ok(unsafe { read_wide(text.0.cast()) })
    }

    /// Whom a pipe's access list names, as SID texts (`S-1-5-18` for the system,
    /// `S-1-1-0` for Everyone).
    pub fn pipe_trustees(pipe: &NamedPipeServer) -> io::Result<Vec<String>> {
        let mut dacl: *mut c_void = core::ptr::null_mut();
        let mut descriptor: *mut c_void = core::ptr::null_mut();
        // SAFETY: the handle is the pipe's own, open while `pipe` is borrowed;
        // Windows allocates the descriptor, freed by `Local`, and `dacl`
        // points into it.
        let r = unsafe {
            GetSecurityInfo(
                pipe.as_raw_handle().cast(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                &mut dacl,
                core::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if r != 0 {
            return Err(io::Error::from_raw_os_error(i32::try_from(r).unwrap_or(i32::MAX)));
        }
        let descriptor = Local(descriptor);
        let mut text: *mut u16 = core::ptr::null_mut();
        // SAFETY: the descriptor is valid until `descriptor` drops, after
        // this; Windows allocates `text`, freed by `Local`.
        let ok = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor.0,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                core::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let text = Local(text.cast());
        // SAFETY: Windows wrote a zero-ended text there.
        let sddl = unsafe { read_wide(text.0.cast()) };
        // `D:P(A;;FA;;;S-1-5-…)(A;;FA;;;SY)`: each entry's last field names whom.
        sddl.split('(').skip(1).filter_map(|ace| ace.split(')').next()?.rsplit(';').next()).map(sid_text).collect()
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    mod tests {
        use super::*;

        fn name(what: &str) -> String {
            format!(r"\\.\pipe\rehearse-test-{what}-{}", std::process::id())
        }

        #[tokio::test]
        async fn a_private_pipe_names_only_its_user_and_the_system() {
            let me = current_user_sid().unwrap();
            assert!(me.starts_with("S-1-"), "{me}");
            let pipe = private_pipe(ServerOptions::new().first_pipe_instance(true), &name("private")).unwrap();
            let mut whom = pipe_trustees(&pipe).unwrap();
            whom.sort();
            let mut want = vec![me, "S-1-5-18".to_string()];
            want.sort();
            assert_eq!(whom, want);
        }

        #[tokio::test]
        async fn a_pipe_made_plainly_lets_others_read() {
            // Why `private_pipe` exists: Windows' default names Everyone.
            let pipe = ServerOptions::new().first_pipe_instance(true).create(name("plain")).unwrap();
            let whom = pipe_trustees(&pipe).unwrap();
            assert!(whom.iter().any(|w| w == "S-1-1-0"), "Everyone: {whom:?}");
        }
    }
}
