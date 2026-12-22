//! What Windows has noted of the USB devices that are plugged in, for plugged.rs, which puts it
//! together. Nothing here goes to a device:
//!
//! - its device manager's entries (CM_Get_Device_ID_List, CM_Locate_DevNode, CM_Get_Parent,
//!   CM_Get_DevNode_Property) and a COM port's name (CM_Open_DevNode_Key) are the registry's and
//!   the Plug and Play manager's own, written as the device was plugged in;
//! - the hub's driver is asked for what it knows of the device in a port
//!   (IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX: the device descriptor "returned by the
//!   attached device during enumeration", the speed, the open pipes). The question goes to the
//!   hub, as nusb asks it whenever panels are looked for. What would make the hub's driver ask the
//!   device (IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION, for the other endpoints and the
//!   maker's name) is left out, and with it nusb's own list, which does that;
//! - the length of a HID device's reports is Windows' HID driver's own knowledge
//!   (win_hid::seen: a handle without the right to read or write, HidD_GetPreparsedData). It is
//!   asked only of a collection of the maker's own on a device that could be a panel, and only
//!   while the device is awake, so that opening the handle cannot wake it.

use std::ptr::{null, null_mut};

use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW,
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_Get_Parent,
    CM_Locate_DevNodeW, CM_Open_DevNode_Key, RegDisposition_OpenExisting,
    CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT,
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_LOCATE_DEVNODE_NORMAL, CM_REGISTRY_HARDWARE,
    CR_SUCCESS,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::HidD_GetHidGuid;
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_Address, DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_Class,
    DEVPKEY_Device_CompatibleIds, DEVPKEY_Device_HardwareIds, DEVPKEY_Device_InstanceId,
    DEVPKEY_Device_Manufacturer, DEVPKEY_Device_PowerData, DEVPKEY_Device_Service,
};
use windows_sys::Win32::Devices::Usb::{
    GUID_DEVINTERFACE_USB_HUB, IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, DEVPROPKEY, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Registry::{RegCloseKey, RegQueryValueExW, KEY_READ};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::plugged::{from_windows, Device, Lengths, Record};

/// more entries than a computer has: what is over is not looked at
const MAX_ENTRIES: usize = 1024;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// The texts of a list, each ended by a zero.
fn texts_of(list: &[u16]) -> Vec<String> {
    list.split(|unit| *unit == 0)
        .filter(|text| !text.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// The entries below one of the device manager's branches ("USB", "HID") that are there now.
fn entries(branch: &str) -> Vec<String> {
    let filter = wide(branch);
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut size = 0u32;
    // SAFETY: the list goes into a buffer of the size that is said (with room for a device that
    // comes in between)
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut size, filter.as_ptr(), flags) != CR_SUCCESS {
            return Vec::new();
        }
        let mut list = vec![0u16; size as usize + 1024];
        let room = list.len() as u32;
        if CM_Get_Device_ID_ListW(filter.as_ptr(), list.as_mut_ptr(), room, flags) != CR_SUCCESS {
            return Vec::new();
        }
        texts_of(&list)
    }
}

fn node_of(id: &str) -> Option<u32> {
    let (id, mut node) = (wide(id), 0);
    // SAFETY: a text ended by a zero, and a number of its own
    let done = unsafe { CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
    (done == CR_SUCCESS).then_some(node)
}

fn parent_of(node: u32) -> Option<u32> {
    let mut parent = 0;
    // SAFETY: a number of its own
    (unsafe { CM_Get_Parent(&mut parent, node, 0) } == CR_SUCCESS).then_some(parent)
}

/// A property of an entry, as its bytes.
fn property(node: u32, key: &DEVPROPKEY) -> Vec<u8> {
    let (mut kind, mut raw) = (0, vec![0u8; 8192]);
    let mut size = raw.len() as u32;
    // SAFETY: a buffer of the size that is said
    let done =
        unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, raw.as_mut_ptr(), &mut size, 0) };
    match done == CR_SUCCESS {
        true => raw.truncate(size as usize),
        false => raw.clear(),
    }
    raw
}

fn texts(node: u32, key: &DEVPROPKEY) -> Vec<String> {
    let units: Vec<u16> = property(node, key)
        .chunks_exact(2)
        .map(|two| u16::from_le_bytes([two[0], two[1]]))
        .collect();
    texts_of(&units)
}

fn text(node: u32, key: &DEVPROPKEY) -> String {
    texts(node, key).into_iter().next().unwrap_or_default()
}

fn number(node: u32, key: &DEVPROPKEY, at: usize) -> Option<u32> {
    let raw = property(node, key);
    Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?))
}

/// The name of the COM port an entry is, if it is one.
fn port_of(node: u32) -> String {
    let (mut key, mut name) = (null_mut(), [0u16; 64]);
    let mut size = std::mem::size_of_val(&name) as u32;
    // SAFETY: the key is closed here; the name goes into a buffer of the size that is said
    unsafe {
        let opened = CM_Open_DevNode_Key(
            node,
            KEY_READ,
            0,
            RegDisposition_OpenExisting,
            &mut key,
            CM_REGISTRY_HARDWARE,
        );
        if opened != CR_SUCCESS {
            return String::new();
        }
        let read = RegQueryValueExW(
            key,
            wide("PortName").as_ptr(),
            null(),
            null_mut(),
            name.as_mut_ptr().cast(),
            &mut size,
        );
        RegCloseKey(key);
        if read != 0 {
            return String::new();
        }
    }
    texts_of(&name).into_iter().next().unwrap_or_default()
}

/// The path an entry is opened by, of the kind `kind`.
fn path_of(id: &str, kind: &GUID) -> Option<Vec<u16>> {
    let (id, mut size) = (wide(id), 0u32);
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    // SAFETY: the list goes into a buffer of the size that is said
    let list = unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut size, kind, id.as_ptr(), flags) != CR_SUCCESS {
            return None;
        }
        let mut list = vec![0u16; size as usize];
        let done = CM_Get_Device_Interface_ListW(kind, id.as_ptr(), list.as_mut_ptr(), size, flags);
        if done != CR_SUCCESS {
            return None;
        }
        list
    };
    Some(wide(texts_of(&list).first()?))
}

/// What the driver of the hub a device is in has noted of it (USB_NODE_CONNECTION_INFORMATION_EX
/// with room for the 30 pipes a device can have).
fn hub_of(node: u32) -> Option<Vec<u8>> {
    let port = number(node, &DEVPKEY_Device_Address, 0)?;
    let hub = text(parent_of(node)?, &DEVPKEY_Device_InstanceId);
    let path = path_of(&hub, &GUID_DEVINTERFACE_USB_HUB)?;
    let mut raw = vec![0u8; 35 + 30 * 11];
    raw[..4].copy_from_slice(&port.to_le_bytes());
    let (size, mut got) = (raw.len() as u32, 0u32);
    // SAFETY: a path ended by a zero; the question and the answer in the same buffer, of the size
    // that is said, as the hub's driver has it; the handle is closed here
    unsafe {
        let handle = CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let done = DeviceIoControl(
            handle,
            IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX,
            raw.as_ptr().cast(),
            size,
            raw.as_mut_ptr().cast(),
            size,
            &mut got,
            null_mut(),
        );
        CloseHandle(handle);
        if done == 0 {
            return None;
        }
    }
    raw.truncate(got as usize);
    Some(raw)
}

fn record_of(id: String) -> Option<Record> {
    let node = node_of(&id)?;
    let parent =
        parent_of(node).map_or(String::new(), |node| text(node, &DEVPKEY_Device_InstanceId));
    // (a whole device: no interface of one, nothing of another branch)
    let whole = id.to_ascii_uppercase().starts_with("USB\\VID_") && !id.contains("&MI_");
    let setup = text(node, &DEVPKEY_Device_Class);
    Some(Record {
        parent,
        hardware: texts(node, &DEVPKEY_Device_HardwareIds),
        compatible: texts(node, &DEVPKEY_Device_CompatibleIds),
        name: text(node, &DEVPKEY_Device_BusReportedDeviceDesc),
        maker: text(node, &DEVPKEY_Device_Manufacturer),
        port: match setup.as_str() {
            "Ports" => port_of(node),
            _ => String::new(),
        },
        setup,
        service: text(node, &DEVPKEY_Device_Service),
        hub: whole.then(|| hub_of(node)).flatten().unwrap_or_default(),
        id,
    })
}

/// The lengths of a HID entry's reports, where its device is awake.
fn lengths_of(record: &Record) -> Option<Lengths> {
    // (CM_POWER_DATA: its size, then the state: 1 is awake)
    let above = node_of(&record.parent)?;
    if number(above, &DEVPKEY_Device_PowerData, 4) != Some(1) {
        return None;
    }
    let mut hid = GUID::from_u128(0);
    // SAFETY: the kind's id goes into one of its own
    unsafe { HidD_GetHidGuid(&mut hid) };
    let seen = crate::win_hid::seen(&path_of(&record.id, &hid)?)?;
    let length = |length: usize| u16::try_from(length).unwrap_or(u16::MAX);
    Some([
        length(seen.in_len),
        length(seen.out_len),
        length(seen.feature_len),
    ])
}

/// The USB devices that are plugged in; None where Windows lists none (there are always its own
/// hubs).
pub fn devices() -> Option<Vec<Device>> {
    // (FTDIBUS: the serial ports of FTDI's bridge chips are entries of a branch of their own)
    let ids = ["USB", "HID", "FTDIBUS"].into_iter().flat_map(entries);
    let records: Vec<Record> = ids.take(MAX_ENTRIES).filter_map(record_of).collect();
    (!records.is_empty()).then(|| from_windows(&records, &lengths_of))
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_this_computer_has_is_listed_without_a_fault() {
        // (whatever is plugged in: read, and put into words)
        if let Some(found) = super::devices() {
            let told = crate::plugged::block(&found, true);
            assert!(told.text.ends_with('\n'));
        }
    }
}
