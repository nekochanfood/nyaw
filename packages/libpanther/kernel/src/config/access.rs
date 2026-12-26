//! 同じディレクトリーでも、一時ファイルが元の設定と同じアクセス制御を継承するとは限らない。
use std::{fs::File, io};

pub(super) fn check(original: &File, staged: &File) -> io::Result<()> {
    if policy(original)? != policy(staged)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "atomic config replacement would change file ownership or access policy",
        ));
    }
    Ok(())
}

/// 同じ実体への名前が複数あるか。置換すると他の名前だけが旧内容を指し続ける。
pub(super) fn has_multiple_links(file: &File) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(file.metadata()?.nlink() > 1)
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        // SAFETY: BY_HANDLE_FILE_INFORMATION は POD で、全部で埋めてから渡す。
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.nNumberOfLinks > 1)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = file;
        Ok(false)
    }
}

#[cfg(target_os = "linux")]
type Attributes = std::collections::BTreeMap<Vec<u8>, Vec<u8>>;

#[cfg(target_os = "linux")]
fn policy(file: &File) -> io::Result<(u32, u32, Attributes)> {
    use rustix::fs::{fgetxattr, fgetxattr_query, flistxattr, flistxattr_query};
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

    let meta = file.metadata()?;
    let mut attrs = Attributes::new();
    let size = match flistxattr_query(file) {
        Ok(size) => size,
        Err(rustix::io::Errno::NOTSUP) => 0,
        Err(e) => return Err(e.into()),
    };
    let mut names = vec![0u8; size];
    if size > 0 {
        let len = flistxattr(file, &mut names)?;
        for name in names[..len].split(|b| *b == 0).filter(|n| !n.is_empty()) {
            let key = std::ffi::OsStr::from_bytes(name);
            let mut value = vec![0u8; fgetxattr_query(file, key)?];
            let len = fgetxattr(file, key, &mut value)?;
            value.truncate(len);
            attrs.insert(name.to_vec(), value);
        }
    }
    Ok((meta.uid(), meta.gid(), attrs))
}

#[cfg(windows)]
fn policy(file: &File) -> io::Result<Vec<u32>> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION, GetKernelObjectSecurity,
        LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    };

    let flags = OWNER_SECURITY_INFORMATION
        | GROUP_SECURITY_INFORMATION
        | DACL_SECURITY_INFORMATION
        | LABEL_SECURITY_INFORMATION;
    let mut bytes = 0;
    // SAFETY: file keeps the handle alive. The first call queries the required buffer size.
    unsafe {
        GetKernelObjectSecurity(
            file.as_raw_handle(),
            flags,
            std::ptr::null_mut(),
            0,
            &mut bytes,
        )
    };
    if bytes == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut descriptor = vec![0u32; (bytes as usize).div_ceil(4)];
    // SAFETY: the DWORD-aligned buffer has at least `bytes` writable bytes.
    if unsafe {
        GetKernelObjectSecurity(
            file.as_raw_handle(),
            flags,
            descriptor.as_mut_ptr().cast(),
            bytes,
            &mut bytes,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(descriptor)
}
