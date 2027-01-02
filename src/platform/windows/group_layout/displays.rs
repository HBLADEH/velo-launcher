//! Active display paths are reduced to local keys before joining with GDI.
use std::collections::BTreeMap;
use std::ptr::{null, null_mut};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Devices::Display::*;
use windows_sys::Win32::Foundation::{LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

use super::super::geometry;
use super::{Monitor, RectPx};

fn name(units: &[u16]) -> Option<String> {
    let end = units.iter().position(|&c| c == 0)?;
    String::from_utf16(&units[..end])
        .ok()
        .filter(|s| !s.is_empty())
}

fn device_key(path: &str) -> String {
    Sha256::digest(path.as_bytes())[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn active_keys() -> Option<BTreeMap<String, String>> {
    let (mut count, mut mode_count) = (0, 0);
    // SAFETY: both counters are writable; the following buffers use these exact capacities.
    if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut count, &mut mode_count) }
        != 0
    {
        return None;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    // SAFETY: the arrays and counts outlive the query. Active paths require a null topology ID.
    if unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            null_mut(),
        )
    } != 0
    {
        return None;
    }
    let mut keys = BTreeMap::<String, String>::new();
    for path in &paths[..count as usize] {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        source.header.size = size_of_val(&source) as u32;
        source.header.adapterId = path.sourceInfo.adapterId;
        source.header.id = path.sourceInfo.id;
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
        target.header.size = size_of_val(&target) as u32;
        target.header.adapterId = path.targetInfo.adapterId;
        target.header.id = path.targetInfo.id;
        // SAFETY: each request starts with its header and advertises the full output size.
        if unsafe { DisplayConfigGetDeviceInfo(&raw mut source.header) } != 0
            || unsafe { DisplayConfigGetDeviceInfo(&raw mut target.header) } != 0
        {
            return None;
        }
        let device = name(&source.viewGdiDeviceName)?;
        let key = device_key(&name(&target.monitorDevicePath)?);
        // Mirrored targets share one desktop surface. Ignore driver enumeration order.
        keys.entry(device)
            .and_modify(|old| {
                if key < *old {
                    old.clone_from(&key);
                }
            })
            .or_insert(key);
    }
    Some(keys)
}

pub(super) fn rect(r: RECT) -> Option<RectPx> {
    let px = RectPx(
        r.left,
        r.top,
        r.right.checked_sub(r.left)?,
        r.bottom.checked_sub(r.top)?,
    );
    px.valid().then_some(px)
}

unsafe extern "system" fn visit(handle: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    // SAFETY: EnumDisplayMonitors passes our exclusive stack vector synchronously.
    unsafe { &mut *(data as *mut Vec<HMONITOR>) }.push(handle);
    1
}

fn disambiguate(monitors: &mut [Monitor]) {
    monitors.sort_by_key(|m| (m.monitor_px.0, m.monitor_px.1));
    let mut counts = BTreeMap::new();
    for m in monitors.iter() {
        *counts.entry(m.monitor_key.clone()).or_insert(0) += 1;
    }
    let mut seen = BTreeMap::new();
    for m in monitors {
        if counts[&m.monitor_key] > 1 {
            let ordinal = seen.entry(m.monitor_key.clone()).or_insert(0);
            *ordinal += 1;
            m.monitor_key.push_str(&format!("#{ordinal}"));
        }
    }
}

fn collect() -> Option<Vec<Monitor>> {
    let keys = active_keys()?;
    let mut handles = Vec::<HMONITOR>::new();
    // SAFETY: no DC or clipping region. The vector remains alive during enumeration.
    if unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(visit),
            (&raw mut handles) as LPARAM,
        )
    } == 0
    {
        return None;
    }
    let mut monitors = Vec::new();
    for handle in handles {
        let info = geometry::monitor_info(handle)?;
        monitors.push(Monitor {
            monitor_key: keys.get(&name(&info.szDevice)?)?.clone(),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            monitor_px: rect(info.monitorInfo.rcMonitor)?,
            work_px: rect(info.monitorInfo.rcWork)?,
            dpi: geometry::effective_dpi(handle)?,
        });
    }
    if monitors.iter().filter(|m| m.primary).count() != 1 {
        return None;
    }
    disambiguate(&mut monitors);
    Some(monitors)
}

pub(super) fn monitors() -> Option<Vec<Monitor>> {
    // A hotplug can invalidate the counts or GDI mapping mid-query.
    collect().or_else(collect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collision_suffixes_follow_topology_across_driver_reordering() {
        assert_eq!(device_key("abc"), "ba7816bf8f01cfea");
        let screen = |x, y, key: &str| Monitor {
            monitor_key: device_key(key),
            primary: x == 0,
            monitor_px: RectPx(x, y, 1600, 900),
            work_px: RectPx(x, y, 1600, 860),
            dpi: 96,
        };
        let mut a = [
            screen(0, 0, "abc"),
            screen(-1600, 0, "abc"),
            screen(-1600, -900, "abc"),
            screen(1600, 0, "other"),
        ];
        let mut b = a.clone();
        b.reverse();
        disambiguate(&mut a);
        disambiguate(&mut b);
        assert_eq!(a, b);
        assert_eq!(a[0].monitor_key, "ba7816bf8f01cfea#1");
        assert_eq!(a[2].monitor_key, "ba7816bf8f01cfea#3");
        assert_eq!(a[3].monitor_key, device_key("other"));
    }
}
