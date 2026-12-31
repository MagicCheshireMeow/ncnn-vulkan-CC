

use serde_json::{json, Value};
use std::sync::{mpsc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use ash::vk;

use crate::vulkan::VulkanDevice;


const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

const CACHE_TTL: Duration = Duration::from_secs(300);

const LOADER_NAME: &str = "vulkan-1.dll";


#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeVulkanProbe {
    pub devices: Vec<VulkanDevice>,
    pub loader_available: bool,
}

impl NativeVulkanProbe {


    pub fn to_value(&self) -> Value {
        let devices: Vec<Value> = self
            .devices
            .iter()
            .map(|d| {
                json!({
                    "index": d.index,
                    "name": d.name,
                    "kind": d.kind,
                })
            })
            .collect();
        json!({
            "ok": self.loader_available && !self.devices.is_empty(),
            "devices": devices,
            "native": true,
            "loaderAvailable": self.loader_available,
        })
    }
}


pub fn kind_from_device_type(device_type: vk::PhysicalDeviceType, name: &str) -> &'static str {
    match device_type {
        vk::PhysicalDeviceType::DISCRETE_GPU => "discrete",
        vk::PhysicalDeviceType::INTEGRATED_GPU => "integrated",
        vk::PhysicalDeviceType::CPU => "cpu",

        vk::PhysicalDeviceType::VIRTUAL_GPU | vk::PhysicalDeviceType::OTHER => {
            crate::vulkan::classify(name)
        }
        _ => crate::vulkan::classify(name),
    }
}


fn probe_in_thread(loader_path: Option<&str>) -> Result<NativeVulkanProbe, String> {


    let entry = unsafe {
        match loader_path {
            Some(path) => ash::Entry::load_from(path),
            None => ash::Entry::load(),
        }
    }
    .map_err(|err| format!("Vulkan loader 加载失败：{}", err))?;

    let app_info = vk::ApplicationInfo::default()
        .api_version(vk::make_api_version(0, 1, 0, 0));
    let create_info = vk::InstanceCreateInfo::default().application_info(&app_info);


    let instance = unsafe { entry.create_instance(&create_info, None) }
        .map_err(|err| format!("vkCreateInstance 失败：{:?}", err))?;


    let physical_devices = unsafe { instance.enumerate_physical_devices() }
        .map_err(|err| format!("vkEnumeratePhysicalDevices 失败：{:?}", err))?;


    let mut devices = Vec::with_capacity(physical_devices.len());
    for (index, physical) in physical_devices.iter().enumerate() {

        let props = unsafe { instance.get_physical_device_properties(*physical) };
        let name = props
            .device_name_as_c_str()
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "<unknown>".to_string());
        devices.push(VulkanDevice {
            index: index as u32,
            kind: kind_from_device_type(props.device_type, &name),
            name,
            r_score: None,
        });
    }


    unsafe { instance.destroy_instance(None) };

    Ok(NativeVulkanProbe {
        devices,
        loader_available: true,
    })
}


fn probe_bounded(loader_path: Option<&str>) -> NativeVulkanProbe {
    let loader_label = loader_path.unwrap_or(LOADER_NAME).to_string();
    let owned_path = loader_path.map(std::string::String::from);
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = probe_in_thread(owned_path.as_deref());
        let _ = tx.send(result);
    });
    match rx.recv_timeout(PROBE_TIMEOUT) {
        Ok(Ok(probe)) => probe,
        Ok(Err(reason)) => {
            crate::diagnostics::log(format!(
                "vulkan:native:probe ok=false loader={} reason={}",
                loader_label, reason
            ));
            NativeVulkanProbe::default()
        }
        Err(_) => {
            crate::diagnostics::log(format!(
                "vulkan:native:probe ok=false loader={} reason=timeout({}s)",
                loader_label,
                PROBE_TIMEOUT.as_secs()
            ));
            NativeVulkanProbe::default()
        }
    }
}


static CACHE: OnceLock<Mutex<Option<(Instant, NativeVulkanProbe)>>> = OnceLock::new();


fn cache_get() -> Option<NativeVulkanProbe> {
    let guard = CACHE.get_or_init(|| Mutex::new(None)).lock().ok()?;
    guard
        .as_ref()
        .and_then(|(at, probe)| (at.elapsed() < CACHE_TTL && probe.loader_available).then(|| probe.clone()))
}


fn cache_put(probe: &NativeVulkanProbe) {
    if let Ok(mut guard) = CACHE.get_or_init(|| Mutex::new(None)).lock() {
        if probe.loader_available {
            *guard = Some((Instant::now(), probe.clone()));
        }
    }
}


#[cfg(test)]
fn cache_clear() {
    if let Ok(mut guard) = CACHE.get_or_init(|| Mutex::new(None)).lock() {
        *guard = None;
    }
}


pub fn list_native_devices() -> Value {
    let started = Instant::now();
    let probe = if let Some(cached) = cache_get() {
        cached
    } else {
        let fresh = probe_bounded(None);
        cache_put(&fresh);
        fresh
    };
    crate::diagnostics::log(format!(
        "vulkan:native:probe ok={} devices={} loader={} elapsed_ms={}",
        probe.loader_available && !probe.devices.is_empty(),
        probe.devices.len(),
        if probe.loader_available { LOADER_NAME } else { "none" },
        started.elapsed().as_millis()
    ));
    probe.to_value()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_type_maps_to_kind_and_falls_back_to_name() {
        assert_eq!(kind_from_device_type(vk::PhysicalDeviceType::DISCRETE_GPU, "任意"), "discrete");
        assert_eq!(kind_from_device_type(vk::PhysicalDeviceType::INTEGRATED_GPU, "任意"), "integrated");
        assert_eq!(kind_from_device_type(vk::PhysicalDeviceType::CPU, "任意"), "cpu");

        assert_eq!(
            kind_from_device_type(vk::PhysicalDeviceType::OTHER, "Intel(R) Arc(TM) B580 Graphics"),
            "discrete"
        );
        assert_eq!(
            kind_from_device_type(vk::PhysicalDeviceType::VIRTUAL_GPU, "Microsoft Basic Render Driver"),
            "cpu"
        );
    }

    #[test]
    fn native_probe_json_shape_is_camel_case_and_never_touches_cli_fields() {
        let probe = NativeVulkanProbe {
            devices: vec![VulkanDevice {
                index: 2,
                name: "Intel(R) Arc(TM) B580 Graphics".to_string(),
                kind: "discrete",
                r_score: None,
            }],
            loader_available: true,
        };
        let value = probe.to_value();
        assert_eq!(value["ok"], true);
        assert_eq!(value["native"], true);
        assert_eq!(value["loaderAvailable"], true);
        assert_eq!(value["devices"][0]["index"], 2);
        assert_eq!(value["devices"][0]["name"], "Intel(R) Arc(TM) B580 Graphics");
        assert_eq!(value["devices"][0]["kind"], "discrete");

        assert!(value.get("cpuAvailable").is_none());
        assert!(value.get("cached").is_none());
        assert!(value.get("engine").is_none());
    }

    #[test]
    fn loader_missing_degrades_to_ok_false_without_panic() {

        let probe = probe_bounded(Some("__h3_nonexistent_vulkan_loader__.dll"));
        assert!(!probe.loader_available, "无 loader 必须降级");
        assert!(probe.devices.is_empty(), "降级时设备列表为空");
        let value = probe.to_value();
        assert_eq!(value["ok"], false);
        assert_eq!(value["native"], true);
        assert_eq!(value["loaderAvailable"], false);
    }


    #[test]
    #[cfg(windows)]
    #[ignore = "需要真实 CLI 与 Vulkan loader，手动用 --ignored 执行"]
    fn ab_ash_vs_cli_index_consistency() {
        let native_probe = probe_bounded(None);
        assert!(native_probe.loader_available, "本机应有 vulkan-1.dll");
        let native = native_probe
            .devices
            .iter()
            .map(|d| (d.index, d.name.clone()))
            .collect::<Vec<_>>();

        let exe = std::path::PathBuf::from(
            r"C:\ProtableApp\ncnn vulkan CC\h3image-ncnn-vulkan-20261118-windows\h3image-ncnn-vulkan.exe",
        );
        let cwd = std::path::PathBuf::from(r"C:\ProtableApp\ncnn vulkan CC");
        if !exe.is_file() {
            return;
        }
        let text = crate::vulkan::probe(&exe, &cwd, Duration::from_secs(5)).expect("真实 CLI 探测失败");
        let cli_probe = crate::vulkan::parse_devices(&text);
        let cli = cli_probe
            .devices
            .iter()
            .map(|d| (d.index, d.name.clone()))
            .collect::<Vec<_>>();

        println!("=== A/B 并排比对 (index, name) ===");
        for i in 0..native.len().max(cli.len()) {
            let n = native.get(i).map(|d| format!("[{}, {}]", d.0, d.1)).unwrap_or_default();
            let c = cli.get(i).map(|d| format!("[{}, {}]", d.0, d.1)).unwrap_or_default();
            println!("{:>2}  ash={:<60} cli={}", i, n, c);
        }
        assert_eq!(native, cli, "ash 与 CLI 的 (index, name) 必须逐项一致");
    }

    #[test]
    fn cache_round_trip_and_failure_not_cached() {
        cache_clear();
        let probe = NativeVulkanProbe {
            devices: Vec::new(),
            loader_available: false,
        };
        cache_put(&probe);
        assert!(cache_get().is_none());
        let ok = NativeVulkanProbe {
            devices: vec![VulkanDevice {
                index: 0,
                name: "Intel(R) Graphics".to_string(),
                kind: "integrated",
                r_score: None,
            }],
            loader_available: true,
        };
        cache_put(&ok);
        assert_eq!(cache_get(), Some(ok));
        cache_clear();
    }
}
