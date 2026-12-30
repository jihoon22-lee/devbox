use crate::core::wsl::Distro;
pub fn command(distro: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(devbox_win::sysbin::wsl_exe());
    c.args(["-d", distro]).creation_flags(0x0800_0000);
    c
}
pub fn distros() -> std::io::Result<Vec<Distro>> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let key = match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Lxss")
    {
        Ok(k) => k,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let default: String = key.get_value("DefaultDistribution").unwrap_or_default();
    key.enum_keys()
        .map(|entry| {
            let guid = entry?;
            let k = key.open_subkey(&guid)?;
            Ok(Distro {
                name: k.get_value("DistributionName")?,
                version: k.get_value("Version")?,
                default: guid == default,
            })
        })
        .collect()
}
