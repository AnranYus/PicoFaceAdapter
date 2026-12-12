#[cfg(windows)]
pub mod win {
    use std::ffi::c_void;
    use std::ptr;

    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

    #[derive(Debug, Clone, Copy)]
    pub enum PipeAccessScope {
        CurrentUserOnly,
        InteractiveAndElevated,
    }

    impl PipeAccessScope {
        fn sddl(self) -> &'static str {
            match self {
                Self::CurrentUserOnly => "D:(A;;GRGW;;;OW)(A;;GRGW;;;BA)(A;;GRGW;;;SY)",
                Self::InteractiveAndElevated => {
                    "D:(A;;GRGW;;;OW)(A;;GRGW;;;IU)(A;;GRGW;;;BA)(A;;GRGW;;;SY)"
                }
            }
        }
    }

    struct OwnedSecurityDescriptor(*mut c_void);

    impl OwnedSecurityDescriptor {
        fn from_sddl(sddl: &str) -> std::io::Result<Self> {
            let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
            let mut sd: *mut c_void = ptr::null_mut();
            let ok = unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    wide.as_ptr(),
                    SDDL_REVISION_1,
                    &mut sd,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || sd.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self(sd))
        }
    }

    impl Drop for OwnedSecurityDescriptor {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    LocalFree(self.0);
                }
            }
        }
    }

    pub fn create_named_pipe_server(
        pipe_name: &str,
        first_instance: bool,
        in_buffer: u32,
        out_buffer: u32,
        scope: PipeAccessScope,
    ) -> std::io::Result<NamedPipeServer> {
        let sd = OwnedSecurityDescriptor::from_sddl(scope.sddl())?;
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: 0,
        };

        let mut opts = ServerOptions::new();
        opts.first_pipe_instance(first_instance)
            .in_buffer_size(in_buffer)
            .out_buffer_size(out_buffer)
            .reject_remote_clients(true);

        unsafe {
            opts.create_with_security_attributes_raw(
                pipe_name,
                (&mut sa as *mut SECURITY_ATTRIBUTES).cast(),
            )
        }
    }
}
