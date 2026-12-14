use crate::common;
use std::{
    ffi::OsStr,
    fs, io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_DELETE},
    System::RestartManager::*,
};

const BINARIES: [&str; 4] = [
    "StepThumbs.exe",
    "StepThumbsEngine.exe",
    "StepThumbsShell.dll",
    "unins000.exe",
];

pub fn run() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
        .join("StepThumbnail")
        .join("app-rust");
    if !root.is_absolute() {
        return Ok(());
    }
    let Some(installed) = common::hooks::installed_executable() else {
        return Ok(());
    };
    if installed
        .with_file_name("StepThumbsEngine.exe")
        .canonicalize()?
        == exe.canonicalize()?
    {
        prune(&root, exe.parent().unwrap())?;
    }
    Ok(())
}

fn version(name: &OsStr) -> Option<[u32; 3]> {
    let (version, build) = name.to_str()?.split_once('-')?;
    if build.len() != 12
        || !build
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut parts = version.split('.');
    let mut version = [0; 3];
    for number in &mut version {
        let part = parts.next()?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *number = part.parse().ok()?;
    }
    parts.next().is_none().then_some(version)
}

fn plain(path: &Path) -> Option<fs::Metadata> {
    fs::symlink_metadata(path)
        .ok()
        .filter(|metadata| metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
}

fn package_files(path: &Path) -> Option<Vec<PathBuf>> {
    if !plain(path)?.is_dir() || !plain(&path.join("unins000.dat"))?.is_file() {
        return None;
    }
    for entry in fs::read_dir(path).ok()? {
        let name = entry.ok()?.file_name();
        let metadata = plain(&path.join(&name))?;
        match name.to_str()? {
            "licenses" if metadata.is_dir() => {}
            "LICENSE" | "unins000.dat" if metadata.is_file() => {}
            binary if BINARIES.contains(&binary) && metadata.is_file() => {}
            _ => return None,
        }
    }
    BINARIES
        .map(|name| path.join(name))
        .into_iter()
        .map(|file| plain(&file)?.is_file().then_some(file))
        .collect()
}

fn released(files: &[PathBuf]) -> bool {
    let names = files.iter().map(common::wide).collect::<Vec<_>>();
    let pointers = names.iter().map(|name| name.as_ptr()).collect::<Vec<_>>();
    let mut session = 0;
    let mut key = [0; CCH_RM_SESSION_KEY as usize + 1];
    unsafe {
        if RmStartSession(&mut session, 0, key.as_mut_ptr()) != ERROR_SUCCESS {
            return false;
        }
        let mut needed = 0;
        let mut supplied = 0;
        let mut reboot = 0;
        let idle = RmRegisterResources(
            session,
            pointers.len() as u32,
            pointers.as_ptr(),
            0,
            null(),
            0,
            null(),
        ) == ERROR_SUCCESS
            && RmGetList(session, &mut needed, &mut supplied, null_mut(), &mut reboot)
                == ERROR_SUCCESS
            && needed == 0
            && supplied == 0
            && reboot == 0;
        RmEndSession(session);
        idle
    }
}

fn prune(root: &Path, current: &Path) -> io::Result<()> {
    let Some(current_version) = current.file_name().and_then(version) else {
        return Ok(());
    };
    if !plain(root).is_some_and(|metadata| metadata.is_dir())
        || !plain(current).is_some_and(|metadata| metadata.is_dir())
    {
        return Ok(());
    }
    let resolved_root = root.canonicalize()?;
    let current = current.canonicalize()?;
    if current.parent() != Some(&resolved_root) {
        return Ok(());
    }
    for entry in fs::read_dir(root)?.flatten() {
        let path = entry.path();
        if path.file_name() == current.file_name()
            || !version(&entry.file_name()).is_some_and(|version| version <= current_version)
        {
            continue;
        }
        if let Some(files) = package_files(&path)
            && released(&files)
            && path.canonicalize().is_ok_and(|resolved| {
                resolved != current && resolved.parent() == Some(&resolved_root)
            })
            && let Ok(_locks) = files
                .iter()
                .map(|file| {
                    fs::OpenOptions::new()
                        .read(true)
                        .share_mode(FILE_SHARE_DELETE)
                        .open(file)
                })
                .collect::<io::Result<Vec<_>>>()
        {
            // Windows can still refuse removal if a process opened a file in the meantime.
            let _ = fs::remove_dir_all(&path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_released_stepthumbs_packages() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!("StepThumbs-packages-{}", std::process::id()));
        fs::create_dir(&root)?;
        let result = (|| -> anyhow::Result<()> {
            let package = |name| -> io::Result<PathBuf> {
                let folder = root.join(name);
                fs::create_dir(&folder)?;
                for file in BINARIES.into_iter().chain(["unins000.dat"]) {
                    fs::write(folder.join(file), b"fixture")?;
                }
                Ok(folder)
            };
            let old = package("1.0.0-123456abcdef")?;
            let busy = package("1.0.0-345678abcdef")?;
            let current = package("1.0.1-123456abcdef")?;
            let unrelated = package("userdata")?;
            let newer = package("1.0.2-123456abcdef")?;
            let customized = package("1.0.0-456789abcdef")?;
            fs::write(customized.join("user-model.step"), b"keep")?;
            let incomplete = root.join("1.0.0-234567abcdef");
            fs::create_dir(&incomplete)?;
            let lock = fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(busy.join("StepThumbsShell.dll"))?;
            prune(&root, &current)?;
            assert!(!old.exists());
            assert!(busy.join("unins000.dat").exists());
            assert!(current.exists() && unrelated.exists() && incomplete.exists());
            assert!(newer.exists() && customized.exists());
            drop(lock);
            prune(&root, &current)?;
            assert!(!busy.exists());
            Ok(())
        })();
        let resolved = root.canonicalize()?;
        if resolved.parent() == Some(std::env::temp_dir().canonicalize()?.as_path()) {
            fs::remove_dir_all(root)?;
        }
        result
    }
}
