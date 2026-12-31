

use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VulkanDevice {
    pub index: u32,
    pub name: String,
    pub kind: &'static str,
    pub r_score: Option<u32>,
}


#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VulkanProbe {
    pub devices: Vec<VulkanDevice>,
    pub cpu_available: bool,
}

impl VulkanProbe {

    pub fn to_value(&self) -> Value {
        let devices: Vec<Value> = self
            .devices
            .iter()
            .map(|d| {
                json!({
                    "index": d.index,
                    "name": d.name,
                    "kind": d.kind,
                    "rScore": d.r_score,
                })
            })
            .collect();
        json!({
            "devices": devices,
            "cpuAvailable": self.cpu_available,
        })
    }
}


pub fn classify(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.contains("basic render driver") || lower.contains("microsoft basic render") {
        return "cpu";
    }
    if lower.contains("arc(tm)")
        || lower.contains("nvidia")
        || lower.contains("amd radeon rx")
    {
        return "discrete";
    }
    if lower.contains("d3d12 (intel")
        || lower.contains("uhd graphics")
        || lower.contains("iris xe")
        || lower.contains("intel(r) graphics")
    {
        return "integrated";
    }
    "other"
}


pub fn parse_devices(text: &str) -> VulkanProbe {

    let compact = text.to_ascii_lowercase().replace(' ', "");
    let cpu_available = compact.contains("-1=cpu");
    let mut devices: Vec<VulkanDevice> = Vec::new();

    for raw in text.lines() {
        let line = raw.trim();

        if !line.starts_with('[') || !line.contains("r-score=") {
            continue;
        }
        let close = match line.find(']') {
            Some(pos) => pos,
            None => continue,
        };
        let inner = &line[1..close];
        let mut parts = inner.splitn(2, char::is_whitespace);
        let index_text = parts.next().unwrap_or("").trim();
        let name = parts.next().unwrap_or("").trim();
        if index_text.is_empty() || name.is_empty() {
            continue;
        }
        let index = match index_text.parse::<u32>() {
            Ok(value) => value,
            Err(_) => continue,
        };
        let r_score = line
            .find("r-score=")
            .and_then(|pos| line[pos + "r-score=".len()..].split_whitespace().next())
            .and_then(|value| value.parse::<u32>().ok());
        devices.push(VulkanDevice {
            index,
            name: name.to_string(),
            kind: classify(name),
            r_score,
        });
    }
    devices.sort_by_key(|device| device.index);
    VulkanProbe {
        devices,
        cpu_available,
    }
}


static CACHE: OnceLock<Mutex<HashMap<String, (Instant, VulkanProbe)>>> = OnceLock::new();
const CACHE_TTL: Duration = Duration::from_secs(300);


pub fn cache_get(key: &str) -> Option<VulkanProbe> {
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let guard = map.lock().ok()?;
    guard
        .get(key)
        .and_then(|(at, probe)| (at.elapsed() < CACHE_TTL).then(|| probe.clone()))
}


pub fn cache_put(key: &str, probe: VulkanProbe) {
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.lock() {
        guard.insert(key.to_string(), (Instant::now(), probe));
    }
}


pub fn probe_with_args(
    exe: &Path,
    cwd: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<String, String> {
    if !exe.is_file() {
        return Err(format!("找不到 CLI 可执行文件：{}", exe.display()));
    }

    let mut child = crate::process::hidden_command(exe)
        .args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("启动 CLI 失败：{}", err))?;

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => {
                let output = child
                    .wait_with_output()
                    .map_err(|err| format!("读取 CLI 输出失败：{}", err))?;
                let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&output.stderr));
                return Ok(text);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("CLI 探测超时（{} 秒）", timeout.as_secs()));
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("CLI 探测失败：{}", err));
            }
        }
    }
}


pub fn probe_device_args(engine: crate::engine::Engine) -> &'static [&'static str] {
    match engine {
        crate::engine::Engine::Video => &[
            "-p",
            "vulkan-probe",
            "-m",
            "__vulkan_probe_nonexistent__",
            "-s",
            "512,512",
            "-f",
            "22",
            "-l",
            "2",
        ],
        crate::engine::Engine::Image => &[
            "-p",
            "vulkan-probe",
            "-m",
            "__vulkan_probe_nonexistent__",
            "-s",
            "256,256",
            "-l",
            "1",
            "-b",
            "1",
        ],
    }
}


pub fn probe(exe: &Path, cwd: &Path, timeout: Duration) -> Result<String, String> {
    let help = probe_with_args(exe, cwd, &["-h"], timeout)?;
    let engine = crate::engine::engine_from_exe(exe);
    let devices = probe_with_args(exe, cwd, probe_device_args(engine), timeout).unwrap_or_default();
    Ok(format!("{}\n{}", help, devices))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;


    #[test]
    fn video_device_args_drop_b_and_add_f() {
        let args = probe_device_args(Engine::Video);
        assert!(!args.contains(&"-b"), "VIDEO CLI 无 -b，传入会 unknown option -b");
        assert!(args.contains(&"-f"), "VIDEO CLI 的 -f（帧数）为必填项");
        assert_eq!(
            args,
            &[
                "-p",
                "vulkan-probe",
                "-m",
                "__vulkan_probe_nonexistent__",
                "-s",
                "512,512",
                "-f",
                "22",
                "-l",
                "2",
            ],
            "VIDEO 参数组与真机实测一致"
        );
    }


    #[test]
    fn image_device_args_keep_b_without_f() {
        for engine in [Engine::Image] {
            let args = probe_device_args(engine);
            assert!(args.contains(&"-b"), "IMAGE 保持 -b");
            assert!(!args.contains(&"-f"), "IMAGE 不加 -f");
            assert_eq!(
                args,
                &[
                    "-p",
                    "vulkan-probe",
                    "-m",
                    "__vulkan_probe_nonexistent__",
                    "-s",
                    "256,256",
                    "-l",
                    "1",
                    "-b",
                    "1",
                ],
                "{:?} 参数组必须与 3.4.0 完全一致",
                engine
            );
        }
    }


    const REAL_HELP: &str = r#"
Usage: h3image-ncnn-vulkan [options]...
  -h                   show this help
  -g gpu-id            GPU device to use (-1=cpu, default=auto)
[0 Intel(R) Graphics]  queueC=1[4]  queueT=2[2]  prefer-slm=0  rebar=1  r-score=10
[0 Intel(R) Graphics]  fp16-p/s/u/a=1/1/1/1  int8-p/s/u/a=1/1/1/1  bf16-p/s=1/0
[0 Intel(R) Graphics]  subgroup=32(8~32)  ops=1/1/1/1/1/1/1/1/1/1/1
[0 Intel(R) Graphics]  fp16-cm=0  int8-cm=0  bf16-cm=0  fp8-cm=0  fp6-cm=0  fp4-cm=0
[1 Microsoft Direct3D12 (Intel(R) Graphics)]  queueC=1[8]  queueT=0[4]  prefer-slm=0  rebar=1  r-score=9
[1 Microsoft Direct3D12 (Intel(R) Graphics)]  subgroup=8(8~32)  ops=1/1/1/1/1/1/1/1/1/0/0
[2 Intel(R) Arc(TM) B580 Graphics]  queueC=1[4]  queueT=2[2]  prefer-slm=1  rebar=1  r-score=76
[2 Intel(R) Arc(TM) B580 Graphics]  fp16-cm=8x16x16  int8-cm=8x16x32  bf16-cm=0  fp8-cm=0
[3 Microsoft Direct3D12 (Intel(R) Arc(TM) B580 Graphics)]  queueC=1[8]  queueT=0[4]  prefer-slm=1  rebar=0  r-score=65
[4 Microsoft Direct3D12 (Microsoft Basic Render Driver)]  queueC=1[8]  queueT=0[4]  prefer-slm=0  rebar=0  r-score=4
"#;

    #[test]
    fn parses_real_device_enumeration_without_duplicates() {
        let probe = parse_devices(REAL_HELP);
        assert!(probe.cpu_available, "帮助含 -1=cpu → cpuAvailable=true");
        assert_eq!(probe.devices.len(), 5, "只取 r-score 行，重复 index 不重复计数");
        let expected = [
            (0u32, "Intel(R) Graphics", "integrated", Some(10u32)),
            (1, "Microsoft Direct3D12 (Intel(R) Graphics)", "integrated", Some(9)),
            (2, "Intel(R) Arc(TM) B580 Graphics", "discrete", Some(76)),
            (3, "Microsoft Direct3D12 (Intel(R) Arc(TM) B580 Graphics)", "discrete", Some(65)),
            (4, "Microsoft Direct3D12 (Microsoft Basic Render Driver)", "cpu", Some(4)),
        ];
        for (device, (index, name, kind, score)) in probe.devices.iter().zip(expected.iter()) {
            assert_eq!(device.index, *index, "index");
            assert_eq!(device.name, *name, "name");
            assert_eq!(device.kind, *kind, "kind of {}", device.name);
            assert_eq!(device.r_score, *score, "rScore");
        }

        assert!(probe.devices.iter().all(|d| d.index <= 4));
    }

    #[test]
    fn help_without_cpu_flag_reports_cpu_unavailable() {
        let probe = parse_devices("[0 NVIDIA GeForce RTX 4090]  queueC=1[4]  r-score=88\n");
        assert!(!probe.cpu_available, "帮助无 -1=cpu → cpuAvailable=false");
        assert_eq!(probe.devices.len(), 1);
        assert_eq!(probe.devices[0].kind, "discrete");
    }

    #[test]
    fn unrecognized_device_is_other_not_guessed() {
        assert_eq!(classify("Mystery Accelerator X9"), "other");
        assert_eq!(classify("Apple M3 Max"), "other");
        assert_eq!(classify("AMD Radeon RX 7900 XTX"), "discrete");
        assert_eq!(classify("Intel(R) UHD Graphics 770"), "integrated");
    }

    #[test]
    fn json_shape_is_camel_case_and_complete() {
        let value = parse_devices(REAL_HELP).to_value();
        let devices = value["devices"].as_array().expect("devices 数组");
        assert_eq!(devices.len(), 5);
        assert_eq!(devices[2]["index"], 2);
        assert_eq!(devices[2]["name"], "Intel(R) Arc(TM) B580 Graphics");
        assert_eq!(devices[2]["kind"], "discrete");
        assert_eq!(devices[2]["rScore"], 76);
        assert_eq!(value["cpuAvailable"], true);
    }

    #[test]
    fn empty_or_garbage_output_degrades_to_empty_devices() {
        let probe = parse_devices("no devices here\nrandom text\n");
        assert!(probe.devices.is_empty());
        assert!(!probe.cpu_available);
    }


    #[test]
    #[cfg(windows)]
    #[ignore = "需要真实 CLI 安装，手动用 --ignored 执行"]
    fn real_cli_help_parses_devices() {
        let exe = std::path::PathBuf::from(
            r"C:\ProtableApp\ncnn vulkan CC\h3image-ncnn-vulkan-20261118-windows\h3image-ncnn-vulkan.exe",
        );
        let cwd = std::path::PathBuf::from(r"C:\ProtableApp\ncnn vulkan CC");
        if !exe.is_file() {
            return;
        }
        let text = probe(&exe, &cwd, Duration::from_secs(5)).expect("真实 CLI 探测失败");
        let probe = parse_devices(&text);
        assert!(
            probe.devices.len() >= 3,
            "真实 CLI 应枚举出多个设备，实际: {:?}",
            probe.devices
        );
        assert!(probe.devices.iter().any(|d| d.kind == "integrated"));
        assert!(probe.devices.iter().any(|d| d.kind == "discrete"));
        assert!(probe.cpu_available, "IMAGE CLI 帮助应含 -1=cpu");
        assert!(probe.devices.iter().all(|d| d.r_score.is_some()));
    }


    #[test]
    #[cfg(windows)]
    #[ignore = "需要真实 video CLI 安装，手动用 --ignored 执行"]
    fn real_video_cli_probe_enumerates_five_devices() {
        let exe = std::path::PathBuf::from(
            r"C:\ProtableApp\ncnn vulkan CC\h3-ncnn-vulkan-20261205-windows\h3-ncnn-vulkan.exe",
        );
        let cwd = std::path::PathBuf::from(r"C:\ProtableApp\ncnn vulkan CC");
        if !exe.is_file() {
            return;
        }
        let started = std::time::Instant::now();
        let text = probe(&exe, &cwd, Duration::from_secs(5)).expect("真实 VIDEO CLI 探测失败");
        let found = parse_devices(&text);


        crate::diagnostics::log(format!(
            "ui:vulkan:probe engine=video ok=true devices={} cpuAvailable={} elapsed_ms={}",
            found.devices.len(),
            found.cpu_available,
            started.elapsed().as_millis()
        ));
        let baseline = [
            (0u32, "Intel(R) Graphics"),
            (1, "Microsoft Direct3D12 (Intel(R) Graphics)"),
            (2, "Intel(R) Arc(TM) B580 Graphics"),
            (3, "Microsoft Direct3D12 (Intel(R) Arc(TM) B580 Graphics)"),
            (4, "Microsoft Direct3D12 (Microsoft Basic Render Driver)"),
        ];
        assert_eq!(
            found.devices.len(),
            baseline.len(),
            "VIDEO CLI 应枚举出 5 设备，原始输出:\n{}",
            text
        );
        for (device, (index, name)) in found.devices.iter().zip(baseline.iter()) {
            assert_eq!(device.index, *index, "index 与 AB_EVIDENCE.txt 基准一致");
            assert_eq!(device.name, *name, "name 与 AB_EVIDENCE.txt 基准一致");
        }
        assert!(found.devices.iter().all(|d| d.r_score.is_some()));
    }
}
