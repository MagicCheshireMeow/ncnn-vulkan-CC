

use std::time::{Duration, Instant};

use serde::Serialize;

const GPU_CACHE_TTL: Duration = Duration::from_millis(700);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HwGpu {
    pub ok: bool,
    pub device: u32,
    pub name: String,
    pub util: Option<f64>,
    pub mem_used_gb: Option<f64>,
    pub mem_total_gb: Option<f64>,
}

impl HwGpu {
    fn unavailable(device: u32) -> Self {
        Self {
            ok: false,
            device,
            name: String::new(),
            util: None,
            mem_used_gb: None,
            mem_total_gb: None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HwCpu {
    pub pct: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HwRam {
    pub used_gb: f64,
    pub total_gb: f64,
    pub pct: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HwSnapshot {
    pub ok: bool,
    pub gpu: HwGpu,
    pub cpu: HwCpu,
    pub ram: HwRam,
}

static GPU_CACHE: std::sync::Mutex<Option<(Instant, u32, HwGpu)>> = std::sync::Mutex::new(None);
#[cfg(windows)]
static CPU_LAST: std::sync::Mutex<Option<(u64, u64, u64)>> = std::sync::Mutex::new(None);
#[cfg(windows)]
static NATIVE_GPU: std::sync::Mutex<Option<win::NativeGpu>> = std::sync::Mutex::new(None);

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}


pub fn cpu_pct_from_times(prev: (u64, u64, u64), cur: (u64, u64, u64)) -> Option<f64> {
    let idle_d = cur.0.saturating_sub(prev.0);
    let kern_d = cur.1.saturating_sub(prev.1);
    let user_d = cur.2.saturating_sub(prev.2);
    let total = kern_d.saturating_add(user_d);
    if total == 0 {
        return Some(0.0);
    }
    let busy = total.saturating_sub(idle_d);
    Some(round1((busy as f64 * 100.0 / total as f64).clamp(0.0, 100.0)))
}


pub fn ram_from_bytes(total_bytes: u64, avail_bytes: u64) -> HwRam {
    if total_bytes == 0 {
        return HwRam {
            used_gb: 0.0,
            total_gb: 0.0,
            pct: 0.0,
        };
    }
    let total_gb = round1(total_bytes as f64 / 1024.0 / 1024.0 / 1024.0);
    let avail_gb = round1(avail_bytes.min(total_bytes) as f64 / 1024.0 / 1024.0 / 1024.0);
    let used_gb = round1((total_gb - avail_gb).max(0.0));
    let pct = round1((used_gb * 100.0 / total_gb).clamp(0.0, 100.0));
    HwRam {
        used_gb,
        total_gb,
        pct,
    }
}


pub fn aggregate_gpu_util(items: &[(String, f64)], luid_tag: &str) -> Option<f64> {
    let needle = format!("{}_", luid_tag.to_ascii_lowercase());
    let mut by_engine: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    let mut any = false;
    for (name, value) in items {
        let lower = name.to_ascii_lowercase();
        if !lower.contains(&needle) || !value.is_finite() {
            continue;
        }
        any = true;
        let key = match lower.find("_phys_") {
            Some(pos) => lower[pos..].to_string(),
            None => lower.clone(),
        };
        *by_engine.entry(key).or_insert(0.0) += value.max(0.0);
    }
    if !any {
        return None;
    }
    let max_v = by_engine
        .values()
        .cloned()
        .fold(0.0_f64, f64::max)
        .clamp(0.0, 100.0);
    Some(round1(max_v))
}


pub fn adapter_dedicated_usage_bytes(items: &[(String, f64)], luid_tag: &str) -> Option<u64> {
    let needle = format!("{}_", luid_tag.to_ascii_lowercase());
    for (name, value) in items {
        if name.to_ascii_lowercase().contains(&needle) && value.is_finite() && *value >= 0.0 {
            return Some(*value as u64);
        }
    }
    None
}

#[cfg(windows)]
mod win {
    use std::mem::size_of;

    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W,
        PDH_FMT_DOUBLE, PDH_MORE_DATA,
    };
    use windows_sys::Win32::System::SystemInformation::{
        GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    use windows_sys::Win32::System::Threading::GetSystemTimes;

    use super::HwGpu;

    const GPU_UTIL_COUNTER: &str = "\\GPU Engine(*)\\Utilization Percentage";
    const GPU_MEM_COUNTER: &str = "\\GPU Adapter Memory(*)\\Dedicated Usage";

    fn filetime_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    pub fn system_times() -> Option<(u64, u64, u64)> {
        let mut idle = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut kernel = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut user = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
        if ok == 0 {
            return None;
        }
        Some((
            filetime_to_u64(idle),
            filetime_to_u64(kernel),
            filetime_to_u64(user),
        ))
    }

    pub fn memory_status() -> Option<(u64, u64)> {
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
        if ok == 0 {
            return None;
        }
        Some((status.ullTotalPhys, status.ullAvailPhys))
    }

    #[derive(Clone, Debug)]
    pub struct AdapterInfo {
        pub name: String,
        pub vram_bytes: u64,
        pub luid_tag: String,
    }

    pub struct PdhGpu {
        query: isize,
        util_counter: isize,
        mem_counter: isize,
    }

    impl Drop for PdhGpu {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }

    pub struct NativeGpu {
        pub adapters: Vec<AdapterInfo>,
        pub pdh: Option<PdhGpu>,
        pub primed: bool,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn pdh_open_counter(query: isize, path: &str) -> Option<isize> {
        let w = wide(path);
        let mut counter: isize = 0;
        let status = PdhAddEnglishCounterW(query, w.as_ptr(), 0, &mut counter);
        if status == 0 && counter != 0 {
            Some(counter)
        } else {
            None
        }
    }

    unsafe fn pdh_read_array(counter: isize) -> Vec<(String, f64)> {
        if counter == 0 {
            return Vec::new();
        }
        for _attempt in 0..2 {
            let mut size: u32 = 0;
            let mut count: u32 = 0;
            let status = PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut size,
                &mut count,
                std::ptr::null_mut(),
            );
            if status != PDH_MORE_DATA && status != 0 {
                return Vec::new();
            }
            if size == 0 || count == 0 {
                return Vec::new();
            }
            let words = (size as usize).div_ceil(8).max(1);
            let mut buf: Vec<u64> = vec![0; words];
            let mut size2 = size;
            let mut count2 = count;
            let status2 = PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut size2,
                &mut count2,
                buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W,
            );
            if status2 == PDH_MORE_DATA {
                continue;
            }
            if status2 != 0 {
                return Vec::new();
            }
            let mut out = Vec::with_capacity(count2 as usize);
            let items = buf.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W;
            for i in 0..count2 as usize {
                let item = &*items.add(i);
                if item.FmtValue.CStatus != PDH_CSTATUS_VALID_DATA
                    && item.FmtValue.CStatus != PDH_CSTATUS_NEW_DATA
                {
                    continue;
                }
                let value = item.FmtValue.Anonymous.doubleValue;
                if !value.is_finite() {
                    continue;
                }
                let mut len = 0usize;
                if !item.szName.is_null() {
                    while len < 1024 && *item.szName.add(len) != 0 {
                        len += 1;
                    }
                    let name = String::from_utf16_lossy(std::slice::from_raw_parts(
                        item.szName,
                        len,
                    ));
                    out.push((name, value));
                }
            }
            return out;
        }
        Vec::new()
    }

    fn utf16_z(bytes: &[u16]) -> String {
        let len = bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len());
        String::from_utf16_lossy(&bytes[..len])
    }

    unsafe fn enumerate_adapters() -> Vec<AdapterInfo> {
        let factory: IDXGIFactory1 = match CreateDXGIFactory1() {
            Ok(f) => f,
            Err(_) => return Vec::new(),
        };
        let mut out = Vec::new();
        let mut index = 0u32;
        loop {
            let adapter = match factory.EnumAdapters1(index) {
                Ok(a) => a,
                Err(_) => break,
            };
            index += 1;
            if index > 64 {
                break;
            }
            let desc = match adapter.GetDesc1() {
                Ok(d) => d,
                Err(_) => continue,
            };
            if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let luid_tag = format!(
                "luid_0x{:08x}_0x{:08x}",
                desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart
            );
            out.push(AdapterInfo {
                name: utf16_z(&desc.Description),
                vram_bytes: desc.DedicatedVideoMemory as u64,
                luid_tag,
            });
        }

        out.sort_by(|a, b| b.vram_bytes.cmp(&a.vram_bytes));
        out
    }

    pub fn init_native_gpu() -> Option<NativeGpu> {
        let adapters = unsafe { enumerate_adapters() };
        if adapters.is_empty() {
            return None;
        }
        let pdh = unsafe {
            let mut query: isize = 0;
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 || query == 0 {
                None
            } else {
                let util = pdh_open_counter(query, GPU_UTIL_COUNTER);
                let mem = pdh_open_counter(query, GPU_MEM_COUNTER);
                match (util, mem) {
                    (Some(util_counter), Some(mem_counter)) => Some(PdhGpu {
                        query,
                        util_counter,
                        mem_counter,
                    }),
                    _ => {
                        PdhCloseQuery(query);
                        None
                    }
                }
            }
        };
        Some(NativeGpu {
            adapters,
            pdh,
            primed: false,
        })
    }

    fn round_gb(bytes: u64) -> f64 {
        (bytes as f64 / 1024.0 / 1024.0 / 1024.0 * 10.0).round() / 10.0
    }

    fn mem_gb(bytes: u64) -> f64 {
        (bytes as f64 / 1024.0 / 1024.0 / 1024.0 * 100.0).round() / 100.0
    }


    pub fn sample_native_gpu(device: Option<u32>) -> Option<HwGpu> {
        let mut guard = super::NATIVE_GPU
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.is_none() {
            *guard = init_native_gpu();
        }
        let state = guard.as_mut()?;
        let dev_index = device.unwrap_or(0);
        let adapter = state
            .adapters
            .get(dev_index as usize)
            .or_else(|| state.adapters.first())?
            .clone();

        let mut util = None;
        let mut mem_used_bytes = None;
        if let Some(pdh) = &state.pdh {
            unsafe {
                if !state.primed {
                    PdhCollectQueryData(pdh.query);
                    std::thread::sleep(Duration::from_millis(120));
                    PdhCollectQueryData(pdh.query);
                    state.primed = true;
                } else {
                    PdhCollectQueryData(pdh.query);
                }
                let util_items = pdh_read_array(pdh.util_counter);
                if let Some(v) = super::aggregate_gpu_util(&util_items, &adapter.luid_tag) {
                    util = Some(v);
                }
                let mem_items = pdh_read_array(pdh.mem_counter);
                if let Some(bytes) =
                    super::adapter_dedicated_usage_bytes(&mem_items, &adapter.luid_tag)
                {
                    mem_used_bytes = Some(bytes);
                }
            }
        }
        let total_gb = round_gb(adapter.vram_bytes);
        Some(HwGpu {
            ok: true,
            device: dev_index,
            name: adapter.name,
            util,
            mem_used_gb: mem_used_bytes.map(mem_gb),
            mem_total_gb: if total_gb > 0.0 { Some(total_gb) } else { None },
        })
    }

    use std::time::Duration;
}

#[cfg(windows)]
fn cpu_percent() -> Option<f64> {
    let first = win::system_times()?;
    let prev_opt = {
        let mut guard = CPU_LAST
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let prev = *guard;
        *guard = Some(first);
        prev
    };
    let cur = if prev_opt.is_some() {
        first
    } else {

        std::thread::sleep(Duration::from_millis(80));
        let second = win::system_times()?;
        let mut guard = CPU_LAST
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(second);
        second
    };
    cpu_pct_from_times(prev_opt.unwrap_or(first), cur)
}

#[cfg(not(windows))]
fn cpu_percent() -> Option<f64> {
    None
}

fn ram_usage() -> HwRam {
    #[cfg(windows)]
    {
        if let Some((total, avail)) = win::memory_status() {
            return ram_from_bytes(total, avail);
        }
    }
    ram_from_bytes(0, 0)
}

fn gpu_native_blocking(device: u32) -> Option<HwGpu> {
    #[cfg(windows)]
    {
        win::sample_native_gpu(Some(device))
    }
    #[cfg(not(windows))]
    {
        let _ = device;
        None
    }
}

async fn gpu_live(device: Option<u32>) -> HwGpu {
    let dev = device.unwrap_or(0);
    {
        let guard = GPU_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((at, cached_dev, ref cached)) = *guard {
            if cached_dev == dev && at.elapsed() < GPU_CACHE_TTL {
                return cached.clone();
            }
        }
    }
    let native = tokio::task::spawn_blocking(move || gpu_native_blocking(dev))
        .await
        .ok()
        .flatten();
    let gpu = native.unwrap_or_else(|| HwGpu::unavailable(dev));
    {
        let mut guard = GPU_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some((Instant::now(), dev, gpu.clone()));
    }
    gpu
}


pub async fn snapshot(device: Option<u32>) -> HwSnapshot {
    let gpu_fut = gpu_live(device);
    let cpu_fut = tokio::task::spawn_blocking(cpu_percent);
    let (gpu, cpu_res) = tokio::join!(gpu_fut, cpu_fut);
    let cpu_pct = cpu_res.ok().flatten();
    let ram = ram_usage();
    HwSnapshot {
        ok: true,
        gpu,
        cpu: HwCpu { pct: cpu_pct },
        ram,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_pct_from_times_handles_deltas_and_zero() {
        assert_eq!(cpu_pct_from_times((0, 0, 0), (0, 0, 0)), Some(0.0));

        assert_eq!(cpu_pct_from_times((100, 100, 100), (400, 500, 700)), Some(70.0));
        assert_eq!(cpu_pct_from_times((100, 100, 100), (100, 100, 100)), Some(0.0));
    }

    #[test]
    fn ram_from_bytes_rounds_and_handles_zero() {
        let zero = ram_from_bytes(0, 0);
        assert_eq!((zero.used_gb, zero.total_gb, zero.pct), (0.0, 0.0, 0.0));
        let gb = 1024u64 * 1024 * 1024;
        let r = ram_from_bytes(16 * gb, 7 * gb);
        assert_eq!(r.total_gb, 16.0);
        assert_eq!(r.used_gb, 9.0);
        assert_eq!(r.pct, 56.3);
    }

    #[test]
    fn aggregate_gpu_util_sums_per_engine_and_takes_max() {
        let tag = "luid_0x00000000_0x00012345";
        let items = vec![
            ("pid_1_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D".to_string(), 12.0),
            ("pid_2_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D".to_string(), 18.0),
            ("pid_3_luid_0x00000000_0x00012345_phys_0_eng_1_engtype_Compute".to_string(), 40.0),
            ("pid_4_luid_0x00000000_0x00099999_phys_0_eng_0_engtype_3D".to_string(), 90.0),
        ];
        assert_eq!(aggregate_gpu_util(&items, tag), Some(40.0));
        assert_eq!(aggregate_gpu_util(&items, "luid_none"), None);
    }

    #[test]
    fn adapter_dedicated_usage_matches_luid() {
        let tag = "luid_0x00000000_0x00012345";
        let items = vec![
            ("luid_0x00000000_0x00012345_phys_0".to_string(), 2.5e9),
            ("luid_0x00000000_0x00099999_phys_0".to_string(), 9.0e9),
        ];
        assert_eq!(adapter_dedicated_usage_bytes(&items, tag), Some(2_500_000_000));
        assert_eq!(adapter_dedicated_usage_bytes(&[], tag), None);
    }


    #[test]
    #[ignore]
    fn real_hardware_snapshot_smoke() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let snap = rt.block_on(snapshot(None));
        println!("{}", serde_json::to_string(&snap).unwrap());
        assert!(snap.ok);
        assert!(snap.ram.total_gb > 0.0);
    }
}
