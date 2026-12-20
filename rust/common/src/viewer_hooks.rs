use anyhow::{Result, ensure};
use std::{io::ErrorKind, path::Path};
use winreg::{RegKey, RegValue, enums::*};

const ID: &str = "StepThumbs.Viewer";
const NAME: &str = "StepThumbs Viewer";
const CLASS: &str = r"Software\Classes\StepThumbs.Viewer";
const CAPABILITIES: &str = r"Software\StepThumbs\Viewer\Capabilities";
const REGISTERED: &str = r"Software\RegisteredApplications";
const COMMAND: &str = r"Software\Classes\StepThumbs.Viewer\shell\open\command";

fn open_with(extension: &str) -> String {
    format!(r"Software\Classes\{extension}\OpenWithProgids")
}

fn command(launcher: &Path) -> String {
    format!("\"{}\" --view \"%1\"", launcher.display())
}

pub fn registered(extension: &str) -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(open_with(extension))
        .and_then(|key| key.get_raw_value(ID))
        .is_ok()
}

pub fn default_application(extension: &str) -> Option<String> {
    let id = default_progid(extension)?;
    if id.eq_ignore_ascii_case(ID) {
        Some(NAME.into())
    } else {
        association_string(
            extension,
            windows_sys::Win32::UI::Shell::ASSOCSTR_FRIENDLYAPPNAME,
            None,
        )
        .or(Some(id))
    }
}

fn default_progid(extension: &str) -> Option<String> {
    association_string(
        extension,
        windows_sys::Win32::UI::Shell::ASSOCSTR_PROGID,
        None,
    )
}

pub(crate) fn association_string(
    extension: &str,
    kind: windows_sys::Win32::UI::Shell::ASSOCSTR,
    extra: Option<&str>,
) -> Option<String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::Shell::{ASSOCF_NONE, AssocQueryStringW};

    let extension = crate::wide(extension);
    let extra = extra.map(crate::wide);
    let extra_ptr = extra.as_ref().map_or_else(null, |extra| extra.as_ptr());
    let mut length = 0;
    unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            kind,
            extension.as_ptr(),
            extra_ptr,
            null_mut(),
            &mut length,
        );
    }
    if length == 0 {
        return None;
    }
    let mut value = vec![0; length as usize];
    let result = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            kind,
            extension.as_ptr(),
            extra_ptr,
            value.as_mut_ptr(),
            &mut length,
        )
    };
    if result != 0 {
        return None;
    }
    let value = String::from_utf16_lossy(
        &value[..value.iter().position(|&n| n == 0).unwrap_or(value.len())],
    );
    (!value.is_empty()).then_some(value)
}

pub fn default_apps_uri() -> &'static str {
    let current_build = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"Software\Microsoft\Windows NT\CurrentVersion")
        .and_then(|key| key.get_value::<String, _>("CurrentBuildNumber"))
        .ok()
        .and_then(|build| build.parse::<u32>().ok());
    let viewer_available = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(REGISTERED)
        .and_then(|key| key.get_value::<String, _>(NAME))
        .is_ok();
    if viewer_available && current_build.is_some_and(|build| build >= 22000) {
        "ms-settings:defaultapps?registeredAppUser=StepThumbs%20Viewer"
    } else {
        "ms-settings:defaultapps"
    }
}

pub fn install(selected: &[String], launcher: &Path) -> Result<()> {
    ensure!(
        selected
            .iter()
            .all(|ext| crate::hooks::EXTENSIONS.contains(&ext.as_str())),
        "Unsupported viewer file type."
    );
    write_registration(&RegKey::predef(HKEY_CURRENT_USER), selected, launcher)?;
    unsafe {
        use windows_sys::Win32::UI::Shell::*;
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
    Ok(())
}

fn write_registration(root: &RegKey, selected: &[String], launcher: &Path) -> Result<()> {
    if !selected.is_empty() {
        let (class, _) = root.create_subkey(CLASS)?;
        class.set_value("", &"StepThumbs 3D model")?;
        class
            .create_subkey("DefaultIcon")?
            .0
            .set_value("", &format!("\"{}\",0", launcher.display()))?;
        root.create_subkey(COMMAND)?
            .0
            .set_value("", &command(launcher))?;
        let (app, _) = root.create_subkey(CAPABILITIES)?;
        app.set_value("ApplicationName", &NAME)?;
        app.set_value(
            "ApplicationDescription",
            &"Inspect STEP, STL, GLB and 3MF models.",
        )?;
        root.create_subkey(REGISTERED)?
            .0
            .set_value(NAME, &CAPABILITIES)?;
    }
    for extension in crate::hooks::EXTENSIONS {
        let key = open_with(extension);
        let capabilities = format!(r"{CAPABILITIES}\FileAssociations");
        if selected.iter().any(|chosen| chosen == extension) {
            let value = RegValue {
                bytes: Vec::new(),
                vtype: REG_NONE,
            };
            root.create_subkey(&key)?.0.set_raw_value(ID, &value)?;
            root.create_subkey(&capabilities)?
                .0
                .set_value(extension, &ID)?;
        } else {
            remove_value(root, &key, ID)?;
            remove_value(root, &capabilities, extension)?;
        }
    }
    if selected.is_empty() {
        remove_value(root, REGISTERED, NAME)?;
        for key in [CLASS, CAPABILITIES] {
            if let Err(error) = root.delete_subkey_all(key)
                && error.kind() != ErrorKind::NotFound
            {
                return Err(error.into());
            }
        }
    }
    Ok(())
}

pub fn remove_for(launcher: &Path) -> Result<()> {
    let active = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(COMMAND)
        .and_then(|key| key.get_value::<String, _>(""));
    if active.is_ok_and(|value| value.eq_ignore_ascii_case(&command(launcher))) {
        install(&[], launcher)?;
    }
    Ok(())
}

fn remove_value(root: &RegKey, path: &str, name: &str) -> Result<()> {
    match root
        .open_subkey_with_flags(path, KEY_SET_VALUE)
        .and_then(|key| key.delete_value(name))
    {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registering_and_removing_a_viewer_preserves_other_handlers() -> Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let path = format!(
            r"Software\StepThumbs\ViewerRegistrationTest-{}",
            std::process::id()
        );
        let result = (|| -> Result<()> {
            let (root, _) = hkcu.create_subkey(&path)?;
            let extension = open_with(".step");
            let (existing, _) = root.create_subkey(&extension)?;
            existing.set_value("Example.Cad", &"")?;
            let launcher = Path::new(r"C:\Example Folder\StepThumbs.exe");
            write_registration(&root, &[".step".into(), ".3mf".into()], launcher)?;
            assert!(existing.get_raw_value(ID).is_ok());
            let three_mf = root.open_subkey(open_with(".3mf"))?;
            assert!(three_mf.get_raw_value(ID).is_ok());
            assert_eq!(
                root.open_subkey(format!(r"{CAPABILITIES}\FileAssociations"))?
                    .get_value::<String, _>(".3mf")?,
                ID,
            );
            assert_eq!(
                root.open_subkey(COMMAND)?.get_value::<String, _>("")?,
                r#""C:\Example Folder\StepThumbs.exe" --view "%1""#
            );
            write_registration(&root, &[".3mf".into()], launcher)?;
            assert!(existing.get_raw_value(ID).is_err());
            assert!(existing.get_raw_value("Example.Cad").is_ok());
            write_registration(&root, &[], launcher)?;
            assert!(root.open_subkey(COMMAND).is_err());
            assert!(three_mf.get_raw_value(ID).is_err());
            Ok(())
        })();
        let cleanup = hkcu.delete_subkey_all(&path);
        result?;
        cleanup?;
        Ok(())
    }
}
