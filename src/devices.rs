//! COM port list with the details that the Windows Device Manager shows.

#[derive(Clone, Default, Debug)]
pub struct Device {
    pub port: String,
    pub friendly_name: String,
    pub instance_id: String,
    pub manufacturer: String,
    pub provider: String,
    pub driver_date: String,
    pub driver_version: String,
    pub class: String,
    /// Name and address of the remote Bluetooth device, if this is an outgoing SPP port.
    pub bluetooth_name: String,
    pub bluetooth_address: String,
    pub bluetooth_incoming: bool,
}

impl Device {
    pub fn is_bluetooth(&self) -> bool {
        self.instance_id.starts_with("BTHENUM")
    }

    /// Text for the port selector.
    pub fn label(&self) -> String {
        let detail = if !self.bluetooth_name.is_empty() {
            format!("Bluetooth: {}", self.bluetooth_name)
        } else if self.bluetooth_incoming {
            "Bluetooth (incoming)".into()
        } else if self.is_bluetooth() {
            format!("Bluetooth {}", self.bluetooth_address)
        } else {
            self.friendly_name.replace(&format!(" ({})", self.port), "")
        };
        if detail.is_empty() { self.port.clone() } else { format!("{}  {}", self.port, detail) }
    }

    pub fn details(&self) -> Vec<(&'static str, String)> {
        let mut v = vec![
            ("Device Friendly Name", self.friendly_name.clone()),
            ("Device Instance ID", self.instance_id.clone()),
            ("Device Manufacturer", self.manufacturer.clone()),
            ("Provider Name", self.provider.clone()),
            ("Driver Date", self.driver_date.clone()),
            ("Driver Version", self.driver_version.clone()),
            ("Class", self.class.clone()),
        ];
        if self.is_bluetooth() {
            v.push(("Bluetooth Device", self.bluetooth_name.clone()));
            v.push((
                "Bluetooth Address",
                if self.bluetooth_incoming { "(incoming port)".into() } else { self.bluetooth_address.clone() },
            ));
        }
        v
    }
}

/// "BTHENUM\{..}\7&..&0&5C013B72BA36_C00000000" -> "5C013B72BA36"
#[cfg(any(windows, test))]
fn bluetooth_address(instance_id: &str) -> Option<&str> {
    let tail = instance_id.rsplit('&').next()?;
    let addr = tail.split('_').next()?;
    (addr.len() == 12 && addr.bytes().all(|b| b.is_ascii_hexdigit())).then_some(addr)
}

fn port_number(name: &str) -> u32 {
    name.trim_start_matches("COM").parse().unwrap_or(u32::MAX)
}

pub fn list() -> Vec<Device> {
    #[cfg(windows)]
    let mut devices = win::list();
    #[cfg(not(windows))]
    let mut devices: Vec<Device> = Vec::new();
    // Ports that the OS knows but that have no Windows device node (virtual port drivers / POSIX).
    for p in serialport::available_ports().unwrap_or_default() {
        if !devices.iter().any(|d| d.port.eq_ignore_ascii_case(&p.port_name)) {
            devices.push(Device { port: p.port_name, ..Device::default() });
        }
    }
    devices.sort_by_key(|d| port_number(&d.port));
    devices
}

#[cfg(windows)]
mod win {
    use super::{Device, bluetooth_address};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Registry::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn from_wide(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    fn reg_bytes(key: HKEY, value: &str) -> Option<Vec<u8>> {
        let name = wide(value);
        let mut buf = vec![0u8; 1024];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` is valid for `len` bytes and `name` is null terminated.
        let status =
            unsafe { RegQueryValueExW(key, name.as_ptr(), null(), null_mut(), buf.as_mut_ptr(), &mut len) };
        (status == 0).then(|| {
            buf.truncate(len as usize);
            buf
        })
    }

    fn reg_string(key: HKEY, value: &str) -> String {
        let bytes = reg_bytes(key, value).unwrap_or_default();
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        from_wide(&units)
    }

    /// The name of a paired Bluetooth device (stored as UTF-8 bytes).
    fn paired_name(address: &str) -> String {
        let path = wide(&format!(
            r"SYSTEM\CurrentControlSet\Services\BTHPORT\Parameters\Devices\{}",
            address.to_ascii_lowercase()
        ));
        let mut key: HKEY = null_mut();
        // SAFETY: `path` is null terminated; the key is closed below.
        if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, path.as_ptr(), 0, KEY_READ, &mut key) } != 0 {
            return String::new();
        }
        let bytes = reg_bytes(key, "Name").unwrap_or_default();
        // SAFETY: opened above.
        unsafe { RegCloseKey(key) };
        String::from_utf8_lossy(&bytes).trim_end_matches('\0').to_string()
    }

    fn property(set: HDEVINFO, info: &SP_DEVINFO_DATA, which: u32) -> String {
        let mut buf = [0u16; 512];
        // SAFETY: the buffer size is passed in bytes.
        let ok = unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                set,
                info,
                which,
                null_mut(),
                buf.as_mut_ptr().cast(),
                (buf.len() * 2) as u32,
                null_mut(),
            )
        };
        if ok == 0 { String::new() } else { from_wide(&buf) }
    }

    fn instance_id(set: HDEVINFO, info: &SP_DEVINFO_DATA) -> String {
        let mut buf = [0u16; 512];
        // SAFETY: the buffer size is passed in characters.
        let ok = unsafe { SetupDiGetDeviceInstanceIdW(set, info, buf.as_mut_ptr(), buf.len() as u32, null_mut()) };
        if ok == 0 { String::new() } else { from_wide(&buf) }
    }

    fn open_key(set: HDEVINFO, info: &SP_DEVINFO_DATA, kind: u32) -> Option<HKEY> {
        // SAFETY: `info` belongs to `set`.
        let key = unsafe { SetupDiOpenDevRegKey(set, info, DICS_FLAG_GLOBAL, 0, kind, KEY_READ) };
        (key as isize != INVALID_HANDLE_VALUE as isize).then_some(key)
    }

    pub fn list() -> Vec<Device> {
        let mut out = Vec::new();
        // SAFETY: the class GUID is a valid static; the set is destroyed below.
        let set = unsafe { SetupDiGetClassDevsW(&GUID_DEVCLASS_PORTS, null(), null_mut(), DIGCF_PRESENT) };
        if set as isize == INVALID_HANDLE_VALUE as isize {
            return out;
        }
        for index in 0.. {
            // SAFETY: plain data structure; cbSize is set as the API requires.
            let mut info: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
            info.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
            // SAFETY: `set` is valid and `info` is writable.
            if unsafe { SetupDiEnumDeviceInfo(set, index, &mut info) } == 0 {
                break;
            }
            let Some(key) = open_key(set, &info, DIREG_DEV) else { continue };
            let port = reg_string(key, "PortName");
            // SAFETY: opened above.
            unsafe { RegCloseKey(key) };
            if !port.starts_with("COM") {
                continue;
            }
            let mut d = Device {
                port,
                friendly_name: property(set, &info, SPDRP_FRIENDLYNAME),
                instance_id: instance_id(set, &info),
                manufacturer: property(set, &info, SPDRP_MFG),
                class: property(set, &info, SPDRP_CLASS),
                ..Device::default()
            };
            if let Some(key) = open_key(set, &info, DIREG_DRV) {
                d.provider = reg_string(key, "ProviderName");
                d.driver_date = reg_string(key, "DriverDate");
                d.driver_version = reg_string(key, "DriverVersion");
                // SAFETY: opened above.
                unsafe { RegCloseKey(key) };
            }
            if d.is_bluetooth()
                && let Some(address) = bluetooth_address(&d.instance_id) {
                    if address == "000000000000" {
                        d.bluetooth_incoming = true;
                    } else {
                        d.bluetooth_address = address.to_string();
                        d.bluetooth_name = paired_name(address);
                    }
                }
            out.push(d);
        }
        // SAFETY: created above.
        unsafe { SetupDiDestroyDeviceInfoList(set) };
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_from_instance_id() {
        let id = r"BTHENUM\{00001101-0000-1000-8000-00805F9B34FB}_LOCALMFG&0002\7&199C8A31&0&5C013B72BA36_C00000000";
        assert_eq!(bluetooth_address(id), Some("5C013B72BA36"));
    }
}
