use std::path::PathBuf;

/// Sanitizes a user-provided project/file name by replacing invalid Windows filename characters.
pub fn sanitize_filename(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return "Untitled".to_string();
    }
    let out: String = trimmed
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let out = out.trim_matches(|c| c == '.' || c == ' ').to_string();
    if out.is_empty() {
        "Untitled".to_string()
    } else {
        out
    }
}

/// Ensures `path` has `ext` (without leading dot) if it currently has no extension.
pub fn ensure_extension(path: PathBuf, ext: &str) -> PathBuf {
    if path.extension().is_some() {
        path
    } else {
        let clean_ext = ext.trim_start_matches('.');
        if clean_ext.is_empty() {
            path
        } else {
            let s = path.to_string_lossy();
            PathBuf::from(format!("{s}.{clean_ext}"))
        }
    }
}

#[cfg(windows)]
mod win32 {
    use super::ensure_extension;
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    const OFN_EXPLORER: u32 = 0x0008_0000;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

    const BIF_RETURNONLYFSDIRS: u32 = 0x0000_0001;
    const BIF_NEWDIALOGSTYLE: u32 = 0x0000_0040;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct OPENFILENAMEW {
        lStructSize: u32,
        hwndOwner: *mut core::ffi::c_void,
        hInstance: *mut core::ffi::c_void,
        lpstrFilter: *const u16,
        lpstrCustomFilter: *mut u16,
        nMaxCustFilter: u32,
        nFilterIndex: u32,
        lpstrFile: *mut u16,
        nMaxFile: u32,
        lpstrFileTitle: *mut u16,
        nMaxFileTitle: u32,
        lpstrInitialDir: *const u16,
        lpstrTitle: *const u16,
        Flags: u32,
        nFileOffset: u16,
        nFileExtension: u16,
        lpstrDefExt: *const u16,
        lCustData: usize,
        lpfnHook: *const core::ffi::c_void,
        lpTemplateName: *const u16,
        pvReserved: *mut core::ffi::c_void,
        dwReserved: u32,
        FlagsEx: u32,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct BROWSEINFOW {
        hwndOwner: *mut core::ffi::c_void,
        pidlRoot: *const core::ffi::c_void,
        pszDisplayName: *mut u16,
        lpszTitle: *const u16,
        ulFlags: u32,
        lpfn: *const core::ffi::c_void,
        lParam: usize,
        iImage: i32,
    }

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetSaveFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
        fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHBrowseForFolderW(lpbi: *mut BROWSEINFOW) -> *mut core::ffi::c_void;
        fn SHGetPathFromIDListW(pidl: *const core::ffi::c_void, pszPath: *mut u16) -> i32;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pvReserved: *mut core::ffi::c_void, dwCoInit: u32) -> i32;
        fn CoTaskMemFree(pv: *mut core::ffi::c_void);
    }

    fn to_wide_z(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn build_filter_wide(filters: &[(&str, &str)]) -> Vec<u16> {
        let mut out = Vec::new();
        for (label, pattern) in filters {
            out.extend(std::ffi::OsStr::new(label).encode_wide());
            out.push(0);
            out.extend(std::ffi::OsStr::new(pattern).encode_wide());
            out.push(0);
        }
        out.push(0);
        out
    }

    fn wide_buf_to_path(buf: &[u16]) -> Option<PathBuf> {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        if len == 0 {
            None
        } else {
            Some(PathBuf::from(OsString::from_wide(&buf[..len])))
        }
    }

    pub fn pick_save_file(
        title: &str,
        initial_dir: Option<&Path>,
        default_name: &str,
        filters: &[(&str, &str)],
    ) -> Option<PathBuf> {
        let mut file_buf = vec![0u16; 4096];
        let def_wide: Vec<u16> = std::ffi::OsStr::new(default_name).encode_wide().collect();
        let copy_len = def_wide.len().min(file_buf.len() - 1);
        file_buf[..copy_len].copy_from_slice(&def_wide[..copy_len]);

        let filter_wide = build_filter_wide(filters);
        let title_wide = to_wide_z(title);
        let dir_wide = initial_dir.map(|d| to_wide_z(&d.to_string_lossy()));

        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: std::ptr::null_mut(),
            hInstance: std::ptr::null_mut(),
            lpstrFilter: if filters.is_empty() {
                std::ptr::null()
            } else {
                filter_wide.as_ptr()
            },
            lpstrCustomFilter: std::ptr::null_mut(),
            nMaxCustFilter: 0,
            nFilterIndex: 1,
            lpstrFile: file_buf.as_mut_ptr(),
            nMaxFile: file_buf.len() as u32,
            lpstrFileTitle: std::ptr::null_mut(),
            nMaxFileTitle: 0,
            lpstrInitialDir: dir_wide
                .as_ref()
                .map_or(std::ptr::null(), |v| v.as_ptr()),
            lpstrTitle: title_wide.as_ptr(),
            Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR,
            nFileOffset: 0,
            nFileExtension: 0,
            lpstrDefExt: std::ptr::null(),
            lCustData: 0,
            lpfnHook: std::ptr::null(),
            lpTemplateName: std::ptr::null(),
            pvReserved: std::ptr::null_mut(),
            dwReserved: 0,
            FlagsEx: 0,
        };

        let ok = unsafe { GetSaveFileNameW(&mut ofn) };
        if ok == 0 {
            return None;
        }
        let chosen = wide_buf_to_path(&file_buf)?;
        let filter_idx = (ofn.nFilterIndex as usize).saturating_sub(1);
        if let Some((_, pat)) = filters.get(filter_idx) {
            if let Some(ext) = pat.strip_prefix("*.") {
                return Some(ensure_extension(chosen, ext));
            }
        }
        Some(chosen)
    }

    pub fn pick_open_file(
        title: &str,
        initial_dir: Option<&Path>,
        filters: &[(&str, &str)],
    ) -> Option<PathBuf> {
        let mut file_buf = vec![0u16; 4096];
        let filter_wide = build_filter_wide(filters);
        let title_wide = to_wide_z(title);
        let dir_wide = initial_dir.map(|d| to_wide_z(&d.to_string_lossy()));

        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: std::ptr::null_mut(),
            hInstance: std::ptr::null_mut(),
            lpstrFilter: if filters.is_empty() {
                std::ptr::null()
            } else {
                filter_wide.as_ptr()
            },
            lpstrCustomFilter: std::ptr::null_mut(),
            nMaxCustFilter: 0,
            nFilterIndex: 1,
            lpstrFile: file_buf.as_mut_ptr(),
            nMaxFile: file_buf.len() as u32,
            lpstrFileTitle: std::ptr::null_mut(),
            nMaxFileTitle: 0,
            lpstrInitialDir: dir_wide
                .as_ref()
                .map_or(std::ptr::null(), |v| v.as_ptr()),
            lpstrTitle: title_wide.as_ptr(),
            Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            nFileOffset: 0,
            nFileExtension: 0,
            lpstrDefExt: std::ptr::null(),
            lCustData: 0,
            lpfnHook: std::ptr::null(),
            lpTemplateName: std::ptr::null(),
            pvReserved: std::ptr::null_mut(),
            dwReserved: 0,
            FlagsEx: 0,
        };

        let ok = unsafe { GetOpenFileNameW(&mut ofn) };
        if ok == 0 {
            return None;
        }
        wide_buf_to_path(&file_buf)
    }

    pub fn pick_folder(title: &str, _initial_dir: Option<&Path>) -> Option<PathBuf> {
        unsafe {
            let _ = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
        }
        let mut display_buf = vec![0u16; 1024];
        let title_wide = to_wide_z(title);
        let mut bi = BROWSEINFOW {
            hwndOwner: std::ptr::null_mut(),
            pidlRoot: std::ptr::null(),
            pszDisplayName: display_buf.as_mut_ptr(),
            lpszTitle: title_wide.as_ptr(),
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
            lpfn: std::ptr::null(),
            lParam: 0,
            iImage: 0,
        };
        let pidl = unsafe { SHBrowseForFolderW(&mut bi) };
        if pidl.is_null() {
            return None;
        }
        let mut path_buf = vec![0u16; 4096];
        let ok = unsafe { SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr()) };
        unsafe {
            CoTaskMemFree(pidl);
        }
        if ok == 0 {
            return None;
        }
        wide_buf_to_path(&path_buf)
    }
}

#[cfg(windows)]
pub use win32::{pick_folder, pick_open_file, pick_save_file};

#[cfg(not(windows))]
pub fn pick_save_file(
    _title: &str,
    _initial_dir: Option<&Path>,
    _default_name: &str,
    _filters: &[(&str, &str)],
) -> Option<PathBuf> {
    None
}

#[cfg(not(windows))]
pub fn pick_open_file(
    _title: &str,
    _initial_dir: Option<&Path>,
    _filters: &[(&str, &str)],
) -> Option<PathBuf> {
    None
}

#[cfg(not(windows))]
pub fn pick_folder(_title: &str, _initial_dir: Option<&Path>) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_and_extension_helpers() {
        assert_eq!(sanitize_filename("  My:Film*01?  "), "My_Film_01_");
        assert_eq!(sanitize_filename("   "), "Untitled");
        assert_eq!(
            ensure_extension(PathBuf::from("C:/proj/Demo"), "nle.proj"),
            PathBuf::from("C:/proj/Demo.nle.proj")
        );
        assert_eq!(
            ensure_extension(PathBuf::from("C:/proj/Demo.psd"), "png"),
            PathBuf::from("C:/proj/Demo.psd")
        );
    }
}
