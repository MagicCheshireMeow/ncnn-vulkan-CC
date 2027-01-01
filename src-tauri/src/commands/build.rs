

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::constants::app_dir;
use crate::engine::Engine;


fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(flag) => {
            if *flag {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Array(_) | Value::Object(_) => serde_json::to_string(value).unwrap_or_default(),
    }
}


fn clean_str(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(item) => py_str(item).trim().to_string(),
    }
}


fn py_bool(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|num| num != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}


fn bool_or(value: Option<&Value>, default: bool) -> bool {
    value.map_or(default, |item| py_bool(Some(item)))
}


fn as_list(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}


fn to_int(value: Option<&Value>, default: i64) -> Option<i64> {
    match value {
        None | Some(Value::Null) => Some(default),
        Some(Value::String(text)) if text.is_empty() => Some(default),
        Some(item) => py_str(item).trim().parse::<i64>().ok(),
    }
}


fn fl2va_segment_count(cfg: &Value) -> usize {
    let keyframes: Vec<&Value> = as_list(cfg.get("keyframes"))
        .iter()
        .filter(|item| !clean_str(Some(item)).is_empty())
        .collect();
    let has_last = !clean_str(cfg.get("lastImage")).is_empty();
    let count = keyframes.len();
    if count == 0 {
        return if has_last { 1 } else { 0 };
    }
    if count == 1 {
        return 1;
    }
    (count - 1) + if has_last { 1 } else { 0 }
}


fn quote_arg(arg: &str) -> String {
    if arg.chars().any(char::is_whitespace) || arg.contains('"') {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}


fn preview_of(args: &[String]) -> String {
    args.iter()
        .map(|arg| quote_arg(arg))
        .collect::<Vec<_>>()
        .join(" ")
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandResult {

    pub args: Vec<String>,

    pub preview: String,

    pub errors: Vec<String>,

    pub warnings: Vec<String>,
}

impl CommandResult {

    pub fn to_value(&self) -> Value {
        json!({
            "args": self.args,
            "preview": self.preview,
            "errors": self.errors,
            "warnings": self.warnings,
        })
    }
}


pub fn resolve_exe(engine: Engine, cli_dir: Option<&str>) -> String {
    resolve_exe_in(&app_dir(), engine, cli_dir)
}


fn resolve_exe_in(root: &Path, engine: Engine, cli_dir: Option<&str>) -> String {
    let exe_name = spec_exe(engine);

    if let Some(dir) = cli_dir {
        if !dir.is_empty() {
            let candidate = Path::new(dir).join(exe_name);
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
        }
    }

    let app_exe = root.join(exe_name);
    if app_exe.is_file() {
        return app_exe.to_string_lossy().into_owned();
    }

    if let Some(exe) = env_cli_exe(engine) {
        return exe.to_string_lossy().into_owned();
    }

    if let Some(exe) = find_exe_in_subdirs(root, engine) {
        return exe.to_string_lossy().into_owned();
    }

    app_exe.to_string_lossy().into_owned()
}


fn env_cli_exe(engine: Engine) -> Option<PathBuf> {
    let raw = std::env::var_os("H3_CLI_DIR")?;
    let dir = PathBuf::from(raw);
    if dir.as_os_str().is_empty() {
        return None;
    }
    let candidate = dir.join(spec_exe(engine));
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}


pub(crate) fn find_exe_in_subdirs(root: &Path, engine: Engine) -> Option<PathBuf> {
    let exe_name = spec_exe(engine);
    let entries = std::fs::read_dir(root).ok()?;
    let mut candidates: Vec<(Option<String>, String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let direct = dir.join(exe_name);
        let found = if direct.is_file() {
            Some(direct)
        } else {


            #[cfg(not(windows))]
            {
                std::fs::read_dir(&dir).ok().and_then(|files| {
                    files.flatten().find(|f| {
                        f.file_type().map(|t| t.is_file()).unwrap_or(false)
                            && f.file_name().to_string_lossy().eq_ignore_ascii_case(exe_name)
                    }).map(|f| f.path())
                })
            }
            #[cfg(windows)]
            {
                None
            }
        };
        if let Some(exe) = found {
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let tag = engine.parse_tag(&name);
            candidates.push((tag, name, exe));
        }
    }

    candidates.sort_by(|a, b| {
        a.0.is_some()
            .cmp(&b.0.is_some())
            .reverse()
            .then_with(|| b.0.as_deref().unwrap_or("").cmp(a.0.as_deref().unwrap_or("")))
            .then_with(|| b.1.cmp(&a.1))
    });
    candidates.into_iter().next().map(|(_, _, exe)| exe)
}


fn spec_exe(engine: Engine) -> &'static str {
    engine.spec().exe
}


pub fn build_command(engine: Engine, cfg: &Value, exe: &str) -> CommandResult {
    match engine {
        Engine::Video => build_video_command(cfg, exe),
        Engine::Image => build_image_command(cfg, exe),
    }
}


pub fn build_video_command(cfg: &Value, exe: &str) -> CommandResult {
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    let mut mode = clean_str(cfg.get("mode"));
    if mode.is_empty() {
        mode = "t2va".to_string();
    }
    if !matches!(mode.as_str(), "t2va" | "fl2va" | "ref2va") {
        errors.push("未知的工作流类型，请重新选择".to_string());
        mode = "t2va".to_string();
    }

    let mut args: Vec<String> = vec![exe.to_string(), "-t".to_string(), mode.clone()];


    let prompts: Vec<String> = as_list(cfg.get("prompts"))
        .iter()
        .map(|item| clean_str(Some(item)))
        .filter(|text| !text.is_empty())
        .collect();
    let shared = bool_or(cfg.get("sharedPrompt"), true);
    if mode == "fl2va" {
        let segment_count = fl2va_segment_count(cfg);
        if segment_count == 0 {
            errors.push("FL2VA 至少需要一张关键帧或一张最终帧（--last-image）".to_string());
        }
        if shared {
            if prompts.len() != 1 {
                errors.push("共享提示词模式下必须填写恰好 1 条提示词".to_string());
            }
        } else if prompts.len() != segment_count {
            errors.push(format!(
                "提示词数量（{}）必须等于分段数量（{}），或改用共享提示词",
                prompts.len(),
                segment_count
            ));
        }
    } else if prompts.is_empty() {
        errors.push("请输入提示词（-p）".to_string());
    }
    for prompt in &prompts {
        args.push("-p".to_string());
        args.push(prompt.clone());
    }


    let mut output = clean_str(cfg.get("output"));
    if output.is_empty() {
        output = "output.webm".to_string();
    }
    let lower = output.to_lowercase();
    if !(lower.ends_with(".webm") || lower.ends_with(".mkv")) {
        errors.push("输出文件必须以 .webm 或 .mkv 结尾".to_string());
    }
    args.push("-o".to_string());
    args.push(output.clone());


    let size = clean_str(cfg.get("size"));
    let parts: Vec<&str> = size.split(',').map(str::trim).collect();
    let mut width_ok = false;
    let mut height_ok = false;
    if parts.len() != 2 {
        errors.push("尺寸格式应为 宽,高，例如 832,480".to_string());
    } else {
        let width = to_int(Some(&Value::String(parts[0].to_string())), -1);
        let height = to_int(Some(&Value::String(parts[1].to_string())), -1);
        if width.is_none() || height.is_none() {
            errors.push("尺寸的宽和高必须是整数".to_string());
        } else {
            let width = width.unwrap();
            let height = height.unwrap();
            for (label, value) in [("宽", width), ("高", height)] {
                if value < 32 || value > 4096 || value % 32 != 0 {
                    errors.push(format!(
                        "输出{} {} 不合法：需在 32~4096 之间且为 32 的倍数",
                        label, value
                    ));
                }
            }
            width_ok = (32..=4096).contains(&width) && width % 32 == 0;
            height_ok = (32..=4096).contains(&height) && height % 32 == 0;
            if width_ok && height_ok {
                args.push("-s".to_string());
                args.push(format!("{},{}", width, height));
            }
        }
    }
    let _ = (width_ok, height_ok);


    fn add_frames(
        value: Option<&Value>,
        label: &str,
        args: &mut Vec<String>,
        errors: &mut Vec<String>,
    ) {
        match to_int(value, -1) {
            Some(frames) if (22..=345).contains(&frames) => {
                args.push("-f".to_string());
                args.push(frames.to_string());
            }
            _ => {
                let shown = value.map(py_str).unwrap_or_default();
                errors.push(format!(
                    "{}帧数 {} 不合法：每段需在 22~345 之间（24 fps，向上取整到 17*n+5）",
                    label, shown
                ));
            }
        }
    }
    if mode == "fl2va" {
        let segment_count = fl2va_segment_count(cfg);
        let frames_list = as_list(cfg.get("segmentFrames"));
        if frames_list.len() != segment_count {
            errors.push(format!(
                "分段帧数数量（{}）必须等于分段数量（{}）",
                frames_list.len(),
                segment_count
            ));
        }
        for index in 0..segment_count {
            let value = frames_list.get(index).map_or(&Value::Null, |item| item);
            add_frames(
                Some(value),
                &format!("第 {} 段", index + 1),
                &mut args,
                &mut errors,
            );
        }
    } else {

        let default_frames = Value::from(56);
        add_frames(Some(cfg.get("frames").unwrap_or(&default_frames)), "输出", &mut args, &mut errors);
    }


    let scheduler = to_int(cfg.get("scheduler"), 50);
    match scheduler {
        Some(value) if (1..=1000).contains(&value) => {
            args.push("-l".to_string());
            args.push(value.to_string());
        }
        _ => errors.push("调度点数（-l）需在 1~1000 之间".to_string()),
    }
    let seed = to_int(cfg.get("seed"), 42);
    match seed {
        Some(value) if value >= 0 => {
            args.push("-r".to_string());
            args.push(value.to_string());
        }
        _ => errors.push("采样种子（-r）必须是不小于 0 的整数".to_string()),
    }
    let model_dir = clean_str(cfg.get("modelDir"));
    if !model_dir.is_empty() {
        args.push("-m".to_string());
        args.push(model_dir);
    }
    let gpu = clean_str(cfg.get("gpu"));
    if !gpu.is_empty() {
        let gpu_index = to_int(Some(&Value::String(gpu)), -1);
        match gpu_index {
            Some(value) if value >= 0 => {
                args.push("-g".to_string());
                args.push(value.to_string());
            }
            _ => errors.push("Vulkan 设备索引（-g）必须是不小于 0 的整数".to_string()),
        }
    }


    if mode == "fl2va" {
        for keyframe in as_list(cfg.get("keyframes")) {
            let keyframe = clean_str(Some(keyframe));
            if !keyframe.is_empty() {
                args.push("-i".to_string());
                args.push(keyframe);
            }
        }
        let last_image = clean_str(cfg.get("lastImage"));
        if !last_image.is_empty() {
            args.push("--last-image".to_string());
            args.push(last_image);
        }
        let common_audio = clean_str(cfg.get("commonRefAudio"));
        if !common_audio.is_empty() {
            args.push("--reference-audio".to_string());
            args.push(common_audio);
        }
    } else if mode == "ref2va" {
        let images: Vec<String> = as_list(cfg.get("refImages"))
            .iter()
            .map(|item| clean_str(Some(item)))
            .filter(|text| !text.is_empty())
            .collect();
        let videos: Vec<String> = as_list(cfg.get("refVideos"))
            .iter()
            .map(|item| clean_str(Some(item)))
            .filter(|text| !text.is_empty())
            .collect();
        let audios: Vec<String> = as_list(cfg.get("refAudios"))
            .iter()
            .map(|item| clean_str(Some(item)))
            .filter(|text| !text.is_empty())
            .collect();
        if images.len() > 9 {
            errors.push("Ref2VA 图片参考最多 9 张".to_string());
        }
        if videos.len() > 3 {
            errors.push("Ref2VA 视频参考最多 3 个".to_string());
        }
        if audios.len() > 3 {
            errors.push("Ref2VA 音频参考最多 3 个".to_string());
        }
        if images.is_empty() && videos.is_empty() && audios.is_empty() {
            warnings.push(
                "Ref2VA 未添加任何参考，等同于文生视频；建议至少添加一张图片或一段参考"
                    .to_string(),
            );
        }
        for image in images {
            args.push("-i".to_string());
            args.push(image);
        }
        for video in videos {
            args.push("--reference-video".to_string());
            args.push(video);
        }
        for audio in audios {
            args.push("--reference-audio".to_string());
            args.push(audio);
        }


        let image_edge = to_int(cfg.get("referenceShortEdge"), 512);
        match image_edge {
            Some(value) if value >= 1 => {
                args.push("--reference-short-edge".to_string());
                args.push(value.to_string());
                if value > 1024 {
                    warnings.push(
                        "图片参考短边较大，可能超出显卡显存上限（maxStorageBufferRange）；建议调至 512"
                            .to_string(),
                    );
                }
            }
            _ => errors.push("图片参考短边必须为正整数".to_string()),
        }
        let video_edge = to_int(cfg.get("referenceVideoShortEdge"), 768);
        match video_edge {
            Some(value) if value >= 1 => {
                args.push("--reference-video-short-edge".to_string());
                args.push(value.to_string());
            }
            _ => errors.push("视频参考短边必须为正整数".to_string()),
        }
    }


    let mut valid_loras: Vec<(String, String)> = Vec::new();
    for item in as_list(cfg.get("loras")) {
        if !item.is_object() {
            continue;
        }
        let path = clean_str(item.get("path"));
        if path.is_empty() {
            continue;
        }
        let mut scale = clean_str(item.get("scale"));
        if scale.is_empty() {
            scale = "1".to_string();
        }
        let scale_value = match scale.parse::<f64>() {
            Ok(value) if value.is_finite() => value,
            _ => {
                errors.push(format!("LoRA 强度 {} 不是有效数字", scale));
                1.0
            }
        };
        if scale_value <= 0.0 {
            errors.push(format!("LoRA 强度 {} 必须大于 0", scale));
        }
        valid_loras.push((path, scale));
    }
    for (path, _) in &valid_loras {
        args.push("--lora".to_string());
        args.push(path.clone());
    }
    for (_, scale) in &valid_loras {
        args.push("--lora-scale".to_string());
        args.push(scale.clone());
    }


    let bake_enabled = bool_or(cfg.get("bakeEnabled"), false);
    let mut bake_type = clean_str(cfg.get("bakeModulations"));
    if bake_type.is_empty() {
        bake_type = "video".to_string();
    }
    let estimate = bool_or(cfg.get("estimateMemory"), false);
    if bake_enabled {
        if !matches!(bake_type.as_str(), "none" | "video" | "audio" | "both") {
            errors.push("烘焙调制类型必须是 none / video / audio / both".to_string());
        } else {
            args.push("--bake-modulations".to_string());
            args.push(bake_type);
        }
    }
    if bake_enabled && estimate {
        errors.push("“估算内存”与“烘焙调制”不能同时启用".to_string());
    }
    let rough = to_int(cfg.get("roughMode"), 0);
    match rough {
        Some(value) if matches!(value, 0 | 1 | 2 | 3) => {
            args.push("--rough-mode".to_string());
            args.push(value.to_string());
        }
        _ => errors.push("rough-mode 必须是 0、1、2 或 3".to_string()),
    }
    let kv_cache = to_int(cfg.get("kvCacheMib"), 6144);
    match kv_cache {
        Some(value) if value >= 0 => {
            args.push("--kv-cache-mib".to_string());
            args.push(value.to_string());
        }
        _ => errors.push("K/V 缓存上限必须是不小于 0 的整数".to_string()),
    }
    let ram_budget = to_int(cfg.get("ramBudget"), 0);
    match ram_budget {
        Some(value) if value >= 0 => {
            args.push("--ram-budget".to_string());
            args.push(value.to_string());
        }
        _ => errors.push("RAM 预算必须是不小于 0 的整数（0=自动）".to_string()),
    }
    let vram_budget = to_int(cfg.get("vramBudget"), 0);
    match vram_budget {
        Some(value) if value >= 0 => {
            args.push("--vram-budget".to_string());
            args.push(value.to_string());
        }
        _ => errors.push("VRAM 预算必须是不小于 0 的整数（0=自动）".to_string()),
    }
    if estimate {
        args.push("--estimate-memory".to_string());
    }

    let preview = preview_of(&args);
    CommandResult {
        args,
        preview,
        errors,
        warnings,
    }
}


fn image_size_explicit(cfg: &Value, size: &str) -> bool {
    if bool_or(cfg.get("sizeExplicit"), false) {
        return true;
    }
    !size.is_empty() && size != "1024,1024"
}


pub fn build_image_command(cfg: &Value, exe: &str) -> CommandResult {
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut args: Vec<String> = vec![exe.to_string()];

    let mut mode = clean_str(cfg.get("mode"));
    if mode.is_empty() {
        mode = "t2i".to_string();
    }
    if !matches!(mode.as_str(), "t2i" | "edit") {
        errors.push("[MiniMax H3 Image] 未知的工作方式，请重新选择".to_string());
        mode = "t2i".to_string();
    }

    let prompt = clean_str(cfg.get("prompt"));
    if prompt.is_empty() {
        errors.push("[MiniMax H3 Image] 请输入提示词（-p）".to_string());
    } else {
        args.push("-p".to_string());
        args.push(prompt);
    }

    let mut output = clean_str(cfg.get("output"));
    if output.is_empty() {
        output = "out.png".to_string();
    }
    let lower = output.to_lowercase();
    if !(lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".png")
        || lower.ends_with(".webp"))
    {
        errors.push("[MiniMax H3 Image] 输出文件必须以 .jpg/.jpeg/.png/.webp 结尾".to_string());
    }
    args.push("-o".to_string());
    args.push(output);

    let mut images: Vec<String> = as_list(cfg.get("images"))
        .iter()
        .map(|item| clean_str(Some(item)))
        .filter(|text| !text.is_empty())
        .collect();
    if images.len() > 10 {
        errors.push("[MiniMax H3 Image] 参考图最多 10 张".to_string());
    }
    if mode == "edit" && images.is_empty() {
        errors.push("[MiniMax H3 Image] 图像编辑模式至少需要 1 张参考图".to_string());
    }
    let image_count = images.len();
    let raw_size = clean_str(cfg.get("size"));
    let size_explicit = image_size_explicit(cfg, &raw_size);

    let follow_reference = mode == "edit" && image_count > 0 && !size_explicit;
    if image_count > 0 {
        if follow_reference {
            warnings.push("编辑模式输出尺寸跟随参考图原始分辨率（未传 -s）".to_string());
        } else {
            warnings.push("编辑输出尺寸宜与参考图一致".to_string());
        }
    }
    images.truncate(10);
    for image in images {
        args.push("-i".to_string());
        args.push(image);
    }

    let mut has_s_flag = false;
    if follow_reference {

    } else {
        let mut size = raw_size.clone();
        if size.is_empty() {
            size = "1024,1024".to_string();
        }
        let parts: Vec<&str> = size.split(',').map(str::trim).collect();
        if parts.len() != 2 {
            errors.push("[MiniMax H3 Image] 尺寸格式应为 宽,高，例如 1024,1024".to_string());
        } else {
            let width = to_int(Some(&Value::String(parts[0].to_string())), -1);
            let height = to_int(Some(&Value::String(parts[1].to_string())), -1);
            if width.is_none() || height.is_none() {
                errors.push("[MiniMax H3 Image] 尺寸的宽和高必须是整数".to_string());
            } else {
                let width = width.unwrap();
                let height = height.unwrap();
                let valid_w = (32..=4096).contains(&width) && width % 32 == 0;
                let valid_h = (32..=4096).contains(&height) && height % 32 == 0;
                if !valid_w {
                    errors.push(format!(
                        "[MiniMax H3 Image] 输出宽 {} 不合法：需在 32~4096 之间且为 32 的倍数",
                        width
                    ));
                }
                if !valid_h {
                    errors.push(format!(
                        "[MiniMax H3 Image] 输出高 {} 不合法：需在 32~4096 之间且为 32 的倍数",
                        height
                    ));
                }
                if valid_w && valid_h {
                    args.push("-s".to_string());
                    args.push(format!("{},{}", width, height));
                    has_s_flag = true;
                }
            }
        }
    }

    crate::diagnostics::log(format!(
        "build:image mode={} images={} size={} has_s_flag={} size_explicit={} follow_reference={}",
        mode,
        image_count,
        if raw_size.is_empty() { "(empty)" } else { raw_size.as_str() },
        has_s_flag,
        size_explicit,
        follow_reference
    ));

    let seed = to_int(cfg.get("seed"), 42);
    match seed {
        Some(value) if value >= 0 => {
            args.push("-r".to_string());
            args.push(value.to_string());
        }
        _ => errors.push("[MiniMax H3 Image] 采样种子（-r）必须是不小于 0 的整数".to_string()),
    }
    let model_dir = clean_str(cfg.get("modelDir"));
    if !model_dir.is_empty() {
        args.push("-m".to_string());
        args.push(model_dir);
    }
    let gpu = clean_str(cfg.get("gpu"));
    if !gpu.is_empty() {
        let gpu_index = to_int(Some(&Value::String(gpu)), -1);
        match gpu_index {
            Some(-1) => {
                args.push("-g".to_string());
                args.push("-1".to_string());
            }
            Some(value) if value >= 0 => {
                args.push("-g".to_string());
                args.push(value.to_string());
            }
            Some(_) => errors.push(
                "[MiniMax H3 Image] Vulkan 设备索引（-g）必须是 -1 或不小于 0 的整数".to_string(),
            ),
            None => errors.push(
                "[MiniMax H3 Image] Vulkan 设备索引（-g）必须是整数（-1=CPU）".to_string(),
            ),
        }
    }

    let batch = to_int(cfg.get("batch"), 1);
    match batch {
        Some(value) if value >= 1 => {
            args.push("-b".to_string());
            args.push(value.to_string());
            if value > 1 {
                warnings.push("批量输出按 -0/-1/… 自动编号".to_string());
            }
        }
        _ => errors.push("[MiniMax H3 Image] 批量（-b）必须是不小于 1 的整数".to_string()),
    }
    let steps = to_int(cfg.get("steps"), 6);
    match steps {
        Some(value) if (1..=256).contains(&value) => {
            args.push("-l".to_string());
            args.push(value.to_string());
        }
        _ => errors.push("[MiniMax H3 Image] 去噪步数（-l）需在 1~256 之间".to_string()),
    }
    let rough = to_int(cfg.get("roughMode"), 0);
    match rough {
        Some(value) if matches!(value, 0 | 1 | 2 | 3) => {
            args.push("--rough-mode".to_string());
            args.push(value.to_string());
        }
        _ => errors.push("[MiniMax H3 Image] rough-mode 必须是 0、1、2 或 3".to_string()),
    }
    let fixed = to_int(cfg.get("fixedModulations"), 1);
    match fixed {
        Some(value) if matches!(value, 0 | 1) => {
            args.push("--fixed-modulations".to_string());
            args.push(value.to_string());
            if value == 0 {
                warnings.push("fixed-modulations 0 需要 fixed-build 模型文件（约 +26 GiB）".to_string());
            }
        }
        _ => errors.push("[MiniMax H3 Image] fixed-modulations 必须是 0 或 1".to_string()),
    }
    let cache_dir = clean_str(cfg.get("cacheDir"));
    if !cache_dir.is_empty() {
        args.push("--cache-dir".to_string());
        args.push(cache_dir);
    }
    let cache_size = to_int(cfg.get("cacheSize"), 512);
    match cache_size {
        Some(value) if value >= 0 => {
            args.push("--cache-size".to_string());
            args.push(value.to_string());
        }
        _ => errors.push(
            "[MiniMax H3 Image] 缓存上限（--cache-size）必须是不小于 0 的整数（0=禁用）"
                .to_string(),
        ),
    }
    for (key, flag) in [("ramBudget", "--ram-budget"), ("vramBudget", "--vram-budget")] {
        let budget = to_int(cfg.get(key), 0);
        match budget {
            Some(value) if value >= 0 => {
                args.push(flag.to_string());
                args.push(value.to_string());
            }
            _ => errors.push(format!(
                "[MiniMax H3 Image] {} 必须是不小于 0 的整数（0=自动）",
                flag
            )),
        }
    }


    let preview = preview_of(&args);
    CommandResult {
        args,
        preview,
        errors,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;


    fn base() -> Value {
        json!({
            "mode": "t2va",
            "prompts": ["A red teapot slowly rotates."],
            "sharedPrompt": true,
            "output": "output.webm",
            "size": "832,480",
            "frames": 56,
            "segmentFrames": [],
            "scheduler": 50,
            "seed": 42,
            "modelDir": "",
            "gpu": "",
            "keyframes": [],
            "lastImage": "",
            "commonRefAudio": "",
            "refImages": [],
            "refVideos": [],
            "refAudios": [],
            "referenceShortEdge": 2048,
            "referenceVideoShortEdge": 768,
            "loras": [],
            "bakeEnabled": false,
            "bakeModulations": "video",
            "roughMode": 0,
            "kvCacheMib": 6144,
            "ramBudget": 0,
            "vramBudget": 0,
            "estimateMemory": false,
        })
    }


    fn with(overrides: &[(&str, Value)]) -> Value {
        let mut cfg = base();
        let map = cfg.as_object_mut().expect("base 是对象");
        for (key, value) in overrides {
            map.insert((*key).to_string(), value.clone());
        }
        cfg
    }

    const EXE: &str = r"C:\ProtableApp\h3-ncnn-vulkan-20261127-windows\h3-ncnn-vulkan.exe";

    fn flags_of(args: &[String]) -> Vec<String> {
        args.iter()
            .filter(|arg| arg.starts_with('-'))
            .cloned()
            .collect()
    }

    fn count_flag(args: &[String], flag: &str) -> usize {
        args.iter().filter(|arg| arg.as_str() == flag).count()
    }

    fn values_after(args: &[String], flag: &str) -> Vec<String> {
        let mut out = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            if arg == flag && index + 1 < args.len() {
                out.push(args[index + 1].clone());
            }
        }
        out
    }


    const EXPECTED_CLI: [&str; 24] = [
        "-h", "-p", "-o", "-i", "-s", "-f", "-l", "-r", "-m", "-g", "-t",
        "--last-image", "--reference-video", "--reference-audio",
        "--reference-short-edge", "--reference-video-short-edge",
        "--lora", "--lora-scale", "--bake-modulations", "--rough-mode",
        "--kv-cache-mib", "--ram-budget", "--vram-budget", "--estimate-memory",
    ];


    #[test]
    fn b0_cli_flag_set_matches_spec() {
        assert_eq!(EXPECTED_CLI.len(), 24);
        let scenarios = [
            base(),
            with(&[
                ("mode", json!("fl2va")),
                ("keyframes", json!(["a.png", "b.png"])),
                ("segmentFrames", json!(["56"])),
                ("prompts", json!(["p"])),
            ]),
            with(&[
                ("mode", json!("ref2va")),
                ("refImages", json!(["a.png"])),
                ("refVideos", json!(["v.webm"])),
                ("refAudios", json!(["a.wav"])),
                ("loras", json!([{"path": "x.safetensors", "scale": "1"}])),
            ]),
            with(&[("bakeEnabled", json!(true)), ("bakeModulations", json!("audio"))]),
            with(&[("estimateMemory", json!(true))]),
        ];
        for cfg in &scenarios {
            let r = build_video_command(cfg, EXE);
            let unknown: Vec<String> = flags_of(&r.args)
                .into_iter()
                .filter(|flag| !EXPECTED_CLI.contains(&flag.as_str()))
                .collect();
            assert!(unknown.is_empty(), "出现未登记 flag: {:?}", unknown);
        }
    }


    #[test]
    fn b1_t2va_args_exact_and_no_errors() {
        let cfg = with(&[
            ("prompts", json!(["A red ceramic teapot slowly rotates."])),
            ("size", json!("832,480")),
            ("frames", json!(56)),
            ("output", json!("teapot.webm")),
            ("scheduler", json!(50)),
            ("seed", json!(42)),
            ("gpu", json!("0")),
            ("modelDir", json!("models/h3")),
        ]);
        let r = build_video_command(&cfg, EXE);
        let expected = vec![
            EXE, "-t", "t2va", "-p", "A red ceramic teapot slowly rotates.",
            "-o", "teapot.webm", "-s", "832,480", "-f", "56", "-l", "50", "-r", "42",
            "-m", "models/h3", "-g", "0", "--rough-mode", "0", "--kv-cache-mib", "6144",
            "--ram-budget", "0", "--vram-budget", "0",
        ];
        assert_eq!(r.args, expected, "B1 t2va args exact");
        assert!(r.errors.is_empty(), "B1 no errors: {:?}", r.errors);
    }


    #[test]
    fn b2_fl2va_segments_four_keyframes() {
        let cfg = with(&[
            ("mode", json!("fl2va")),
            ("sharedPrompt", json!(false)),
            ("prompts", json!(["turn left", "move closer", "close-up turn"])),
            ("keyframes", json!(["A.png", "B.png", "C.png", "D.png"])),
            ("segmentFrames", json!(["73", "90", "107"])),
            ("output", json!("joined.webm")),
        ]);
        let r = build_video_command(&cfg, EXE);
        assert_eq!(count_flag(&r.args, "-i"), 4, "B2 -i count 4");
        assert_eq!(count_flag(&r.args, "-p"), 3, "B2 -p count 3");
        assert_eq!(count_flag(&r.args, "-f"), 3, "B2 -f count 3");
        assert_eq!(values_after(&r.args, "-i"), ["A.png", "B.png", "C.png", "D.png"], "B2 -i values");
        assert_eq!(values_after(&r.args, "-p"), ["turn left", "move closer", "close-up turn"], "B2 -p values");
        assert_eq!(values_after(&r.args, "-f"), ["73", "90", "107"], "B2 -f values");
        assert!(r.errors.is_empty(), "B2 no errors: {:?}", r.errors);
    }


    #[test]
    fn b2b_three_keyframes_plus_last_image() {
        let cfg = with(&[
            ("mode", json!("fl2va")),
            ("sharedPrompt", json!(false)),
            ("prompts", json!(["s1", "s2", "s3"])),
            ("keyframes", json!(["A.png", "B.png", "C.png"])),
            ("lastImage", json!("Z.png")),
            ("segmentFrames", json!(["56", "56", "56"])),
        ]);
        let r = build_video_command(&cfg, EXE);
        assert_eq!(count_flag(&r.args, "-f"), 3, "B2b seg count 3");
        assert_eq!(values_after(&r.args, "--last-image"), ["Z.png"], "B2b --last-image");
        assert_eq!(count_flag(&r.args, "-p"), 3, "B2b -p count 3");
        assert!(r.errors.is_empty(), "B2b no errors: {:?}", r.errors);
    }


    #[test]
    fn b3_only_last_image() {
        let cfg = with(&[
            ("mode", json!("fl2va")),
            ("sharedPrompt", json!(true)),
            ("keyframes", json!([])),
            ("lastImage", json!("only-last.png")),
            ("prompts", json!(["from text to last"])),
            ("segmentFrames", json!(["56"])),
        ]);
        let r = build_video_command(&cfg, EXE);
        assert_eq!(count_flag(&r.args, "-f"), 1, "B3 seg count 1");
        assert_eq!(values_after(&r.args, "--last-image"), ["only-last.png"], "B3 --last-image");
        assert_eq!(count_flag(&r.args, "-i"), 0, "B3 no -i");
        assert!(r.errors.is_empty(), "B3 no errors: {:?}", r.errors);
    }


    #[test]
    fn b4_ref2va_with_lora_pairing() {
        let cfg = with(&[
            ("mode", json!("ref2va")),
            ("prompts", json!(["Use <Picture 1> and <Video 1> and <Audio 1>."])),
            ("refImages", json!(["pic1.png", "pic2.jpg"])),
            ("refVideos", json!(["motion.webm"])),
            ("refAudios", json!(["tone.wav"])),
            ("referenceShortEdge", json!(512)),
            ("referenceVideoShortEdge", json!(416)),
            ("loras", json!([
                {"path": "lora_a.safetensors", "scale": "0.7"},
                {"path": "lora_b.safetensors", "scale": "1.2"}
            ])),
        ]);
        let r = build_video_command(&cfg, EXE);
        assert_eq!(values_after(&r.args, "-i"), ["pic1.png", "pic2.jpg"], "B4 -i=2");
        assert_eq!(values_after(&r.args, "--reference-video"), ["motion.webm"], "B4 --reference-video");
        assert_eq!(values_after(&r.args, "--reference-audio"), ["tone.wav"], "B4 --reference-audio");
        assert_eq!(values_after(&r.args, "--reference-short-edge"), ["512"], "B4 --reference-short-edge");
        assert_eq!(values_after(&r.args, "--reference-video-short-edge"), ["416"], "B4 --reference-video-short-edge");
        assert_eq!(values_after(&r.args, "--lora"), ["lora_a.safetensors", "lora_b.safetensors"], "B4 --lora order");
        assert_eq!(values_after(&r.args, "--lora-scale"), ["0.7", "1.2"], "B4 --lora-scale order");
        assert!(r.errors.is_empty(), "B4 no errors: {:?}", r.errors);
    }


    #[test]
    fn b5_estimate_and_bake() {
        let r = build_video_command(
            &with(&[
                ("estimateMemory", json!(true)),
                ("ramBudget", json!(16384)),
                ("vramBudget", json!(32768)),
            ]),
            EXE,
        );
        assert!(r.args.iter().any(|a| a == "--estimate-memory"), "B5a --estimate-memory present");
        assert_eq!(values_after(&r.args, "--ram-budget"), ["16384"], "B5a ram budget");
        assert_eq!(values_after(&r.args, "--vram-budget"), ["32768"], "B5a vram budget");

        let r = build_video_command(
            &with(&[("bakeEnabled", json!(true)), ("bakeModulations", json!("both"))]),
            EXE,
        );
        assert_eq!(values_after(&r.args, "--bake-modulations"), ["both"], "B5b --bake-modulations both");
        assert!(!r.args.iter().any(|a| a == "--estimate-memory"), "B5b no estimate");

        let r = build_video_command(
            &with(&[
                ("bakeEnabled", json!(true)),
                ("bakeModulations", json!("both")),
                ("estimateMemory", json!(true)),
            ]),
            EXE,
        );
        assert!(r.errors.iter().any(|e| e.contains("不能同时")), "B5c mutual exclusion error: {:?}", r.errors);
    }


    #[test]
    fn lora_scale_rejects_non_finite_values() {
        for bad in ["NaN", "inf", "-inf", "Infinity"] {
            let r = build_video_command(
                &with(&[("loras", json!([{"path": "a.safetensors", "scale": bad}]))]),
                EXE,
            );
            assert!(
                r.errors.iter().any(|e| e.contains("LoRA 强度")),
                "LoRA 强度 {} 应被拒绝: {:?}",
                bad, r.errors
            );
        }
    }


    #[test]
    fn b6_invalid_inputs_all_report_errors() {
        let cases: Vec<(&str, Value)> = vec![
            ("size not multiple of 32", with(&[("size", json!("833,480"))])),
            ("size out of range", with(&[("size", json!("4128,480"))])),
            ("frames too small", with(&[("frames", json!(21))])),
            ("frames too large", with(&[("frames", json!(346))])),
            ("bad output ext", with(&[("output", json!("out.mp4"))])),
            ("bad seed", with(&[("seed", json!(-1))])),
            ("bad gpu", with(&[("gpu", json!("-1"))])),
            ("bad scheduler", with(&[("scheduler", json!(0))])),
            ("bad rough", with(&[("roughMode", json!(4))])),
            ("bad kv", with(&[("kvCacheMib", json!(-1))])),
            ("bad lora scale", with(&[("loras", json!([{"path": "a.safetensors", "scale": "0"}]))])),
            ("seg prompt mismatch", with(&[
                ("mode", json!("fl2va")), ("sharedPrompt", json!(false)),
                ("keyframes", json!(["A.png", "B.png", "C.png"])),
                ("prompts", json!(["p1", "p2", "p3"])), ("segmentFrames", json!(["56", "56"])),
            ])),
            ("seg frames mismatch", with(&[
                ("mode", json!("fl2va")), ("sharedPrompt", json!(true)),
                ("keyframes", json!(["A.png", "B.png", "C.png"])),
                ("prompts", json!(["p"])), ("segmentFrames", json!(["56", "56", "56", "56"])),
            ])),
            ("fl2va no keyframes", with(&[
                ("mode", json!("fl2va")), ("keyframes", json!([])), ("lastImage", json!("")),
                ("prompts", json!(["p"])), ("segmentFrames", json!([])),
            ])),
            ("too many ref images", with(&[
                ("mode", json!("ref2va")), ("refImages", json!(["1.png", "1.png", "1.png", "1.png", "1.png", "1.png", "1.png", "1.png", "1.png", "1.png"])),
            ])),
        ];
        assert_eq!(cases.len(), 15, "B6 15 cases");
        for (name, cfg) in &cases {
            let r = build_video_command(cfg, EXE);
            assert!(!r.errors.is_empty(), "B6 {}: errors 为空", name);
        }
    }


    #[test]
    fn b7_spaces_in_paths_verbatim_and_preview_quoted() {
        let cfg = with(&[
            ("prompts", json!(["a prompt with spaces  and  tabs"])),
            ("output", json!("C:\\My Videos\\out file.webm")),
            ("modelDir", json!("C:\\models dir\\h3")),
            ("mode", json!("fl2va")),
            ("keyframes", json!(["C:\\img dir\\first frame.png"])),
            ("lastImage", json!("C:\\img dir\\last frame.png")),
            ("segmentFrames", json!(["56"])),
            ("loras", json!([{"path": "C:\\lora dir\\my lora.safetensors", "scale": "0.8"}])),
        ]);
        let r = build_video_command(&cfg, EXE);
        assert!(r.args.iter().any(|a| a == "C:\\My Videos\\out file.webm"), "B7 -o verbatim");
        assert!(r.args.iter().any(|a| a == "C:\\img dir\\first frame.png"), "B7 -i verbatim");
        assert!(r.args.iter().any(|a| a == "C:\\lora dir\\my lora.safetensors"), "B7 lora verbatim");
        assert!(r.preview.contains("\"C:\\My Videos\\out file.webm\""), "B7 preview quotes spaced args");
    }


    #[test]
    fn aa_no_fabricated_flags_and_correct_spelling() {
        let r = build_video_command(&with(&[("ramBudget", json!(1024))]), EXE);
        assert!(r.args.iter().any(|a| a == "--ram-budget"), "--ram-budget 拼写正确");
        assert!(!r.args.iter().any(|a| a == "-ram-budget"), "无 -ram-budget 错误拼写");
        for flag in flags_of(&r.args) {
            assert!(EXPECTED_CLI.contains(&flag.as_str()), "无杜撰 flag: {}", flag);
        }
    }


    #[test]
    fn image_command_hard_rules() {
        let cfg = json!({
            "prompt": "a cat", "output": "out.png", "size": "1024,1024",
            "images": ["ref1.png", "ref2.png"], "batch": 1, "steps": 6,
            "roughMode": 0, "fixedModulations": 1, "cacheSize": 512,
            "gpu": "0", "ramBudget": 0, "vramBudget": 0,
        });
        let r = build_image_command(&cfg, "h3image-ncnn-vulkan.exe");
        assert_eq!(values_after(&r.args, "-i"), ["ref1.png", "ref2.png"], "IMAGE -i per reference");
        assert_eq!(values_after(&r.args, "-s"), ["1024,1024"], "IMAGE -s 32 对齐");
        assert_eq!(values_after(&r.args, "-b"), ["1"], "IMAGE -b 默认 1");
        assert_eq!(values_after(&r.args, "-l"), ["6"], "IMAGE -l steps");
        assert!(!r.args.iter().any(|a| a == "-w" || a == "-n"), "IMAGE 绝不产出 -w/-n");
        assert!(r.errors.is_empty(), "IMAGE no errors: {:?}", r.errors);


        let r = build_image_command(&json!({"prompt": "p", "gpu": "-1"}), "img.exe");
        assert_eq!(values_after(&r.args, "-g"), ["-1"], "IMAGE 允许 -g -1");
        let r = build_image_command(
            &json!({"prompt": "p", "images": ["1.png","2.png","3.png","4.png","5.png","6.png","7.png","8.png","9.png","10.png","11.png"]}),
            "img.exe",
        );
        assert!(r.errors.iter().any(|e| e.contains("最多 10")), "IMAGE 参考图上限");
        let r = build_image_command(&json!({"prompt": "p", "mode": "edit"}), "img.exe");
        assert!(r.errors.iter().any(|e| e.contains("至少需要 1 张")), "IMAGE edit 需参考图");
    }


    #[test]
    fn image_edit_default_size_never_emits_s_flag() {

        let cfg = json!({
            "prompt": "a cat", "mode": "edit", "output": "out.png",
            "size": "1024,1024", "images": ["C:/refs/cat.png"],
        });
        let r = build_image_command(&cfg, "h3image-ncnn-vulkan.exe");
        assert!(r.errors.is_empty(), "隐式尺寸不产生校验错误: {:?}", r.errors);
        assert!(values_after(&r.args, "-s").is_empty(), "编辑模式默认尺寸不得产出 -s: {:?}", r.args);
        assert_eq!(values_after(&r.args, "-i"), ["C:/refs/cat.png"], "参考图仍在");
        assert!(
            r.warnings.iter().any(|w| w.contains("跟随参考图原始分辨率")),
            "给出跟随参考图提示: {:?}", r.warnings
        );


        let cfg_empty = json!({
            "prompt": "a cat", "mode": "edit", "size": "", "images": ["ref.png"],
            "sizeExplicit": false,
        });
        let r = build_image_command(&cfg_empty, "img.exe");
        assert!(values_after(&r.args, "-s").is_empty(), "空 size + edit 无 -s");
        assert!(r.errors.is_empty(), "空 size + edit 不报错: {:?}", r.errors);
    }

    #[test]
    fn image_t2i_default_size_still_emits_s_flag() {

        let cfg = json!({"prompt": "a cat", "mode": "t2i", "size": "1024,1024"});
        let r = build_image_command(&cfg, "h3image-ncnn-vulkan.exe");
        assert_eq!(values_after(&r.args, "-s"), ["1024,1024"], "t2i 默认尺寸仍产出 -s");
        assert!(r.errors.is_empty(), "t2i 无错误: {:?}", r.errors);


        let r = build_image_command(&json!({"prompt": "a cat"}), "img.exe");
        assert_eq!(values_after(&r.args, "-s"), ["1024,1024"], "老调用方默认 t2i 仍产出 -s");
    }

    #[test]
    fn image_edit_explicit_size_emits_s_flag() {

        let cfg = json!({
            "prompt": "a cat", "mode": "edit", "size": "1824,1024",
            "images": ["ref.png"],
        });
        let r = build_image_command(&cfg, "img.exe");
        assert_eq!(values_after(&r.args, "-s"), ["1824,1024"], "显式尺寸仍产出 -s");
        assert!(r.errors.is_empty(), "显式合法尺寸无错误: {:?}", r.errors);


        let cfg_flag = json!({
            "prompt": "a cat", "mode": "edit", "size": "1024,1024",
            "images": ["ref.png"], "sizeExplicit": true,
        });
        let r = build_image_command(&cfg_flag, "img.exe");
        assert_eq!(values_after(&r.args, "-s"), ["1024,1024"], "sizeExplicit 强制产出 -s");


        let cfg_bad = json!({
            "prompt": "a cat", "mode": "edit", "size": "1000,1000", "images": ["ref.png"],
        });
        let r = build_image_command(&cfg_bad, "img.exe");
        assert!(r.errors.iter().any(|e| e.contains("32")), "显式非法尺寸仍被拦截");
    }

    #[test]
    fn result_to_value_matches_python_shape() {
        let r = build_video_command(&base(), EXE);
        let v = r.to_value();
        assert!(v.get("args").is_some_and(Value::is_array));
        assert!(v.get("preview").is_some_and(Value::is_string));
        assert!(v.get("errors").is_some_and(Value::is_array));
        assert!(v.get("warnings").is_some_and(Value::is_array));
        assert_eq!(v.as_object().unwrap().len(), 4);
    }

    #[test]
    fn resolve_exe_uses_app_dir_fallback() {
        let exe = resolve_exe(Engine::Image, None);
        assert!(exe.ends_with("h3image-ncnn-vulkan.exe"));
    }


    #[test]
    fn v358_resolve_exe_in_one_level_subdir_for_all_engines() {
        for engine in crate::engine::ENGINE_ORDER {
            let root = std::env::temp_dir().join(format!(
                "v358-subdir-{}-{}",
                engine.key(),
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let folder = root.join(engine.dir_name("20261127"));
            std::fs::create_dir_all(&folder).expect("创建一级子目录失败");
            let exe = folder.join(engine.spec().exe);
            std::fs::write(&exe, b"MZ").expect("写入模拟 exe 失败");
            let resolved = resolve_exe_in(&root, engine, Some(""));
            assert_eq!(resolved, exe.to_string_lossy(), "{} 一级子目录 exe 未解析", engine.key());
            let _ = std::fs::remove_dir_all(&root);
        }
    }


    #[test]
    fn v358_find_exe_in_subdirs_picks_newest_tag() {
        let root = std::env::temp_dir().join(format!("v358-newest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for tag in ["20260101", "20261210", "20260606"] {
            let folder = root.join(Engine::Video.dir_name(tag));
            std::fs::create_dir_all(&folder).expect("创建版本目录失败");
            std::fs::write(folder.join(Engine::Video.spec().exe), b"MZ").expect("写 exe 失败");
        }
        let found = find_exe_in_subdirs(&root, Engine::Video).expect("应找到一级子目录 exe");
        assert_eq!(
            found,
            root.join(Engine::Video.dir_name("20261210")).join(Engine::Video.spec().exe)
        );
        let _ = std::fs::remove_dir_all(&root);
    }


    #[test]
    fn v358_find_exe_in_subdirs_skips_files_and_nested_only() {
        let root = std::env::temp_dir().join(format!("v358-skip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("创建根失败");

        std::fs::write(root.join("fake-dir"), b"x").expect("写文件失败");

        let nested = root.join("outer").join("inner");
        std::fs::create_dir_all(&nested).expect("创建二级目录失败");
        std::fs::write(nested.join(Engine::Image.spec().exe), b"MZ").expect("写 exe 失败");
        assert!(find_exe_in_subdirs(&root, Engine::Image).is_none(), "不得递归到二级目录");

        let direct = root.join("plain-folder");
        std::fs::create_dir_all(&direct).expect("创建一级目录失败");
        let exe = direct.join(Engine::Image.spec().exe);
        std::fs::write(&exe, b"MZ").expect("写 exe 失败");
        assert_eq!(find_exe_in_subdirs(&root, Engine::Image), Some(exe.clone()));

        let configured = root.join("configured");
        std::fs::create_dir_all(&configured).expect("创建配置目录失败");
        let configured_exe = configured.join(Engine::Image.spec().exe);
        std::fs::write(&configured_exe, b"MZ").expect("写 exe 失败");
        assert_eq!(
            resolve_exe_in(&root, Engine::Image, Some(configured.to_str().unwrap())),
            configured_exe.to_string_lossy()
        );

        let root_exe = root.join(Engine::Image.spec().exe);
        std::fs::write(&root_exe, b"MZ").expect("写 exe 失败");
        assert_eq!(
            resolve_exe_in(&root, Engine::Image, Some("")),
            root_exe.to_string_lossy()
        );
        let _ = std::fs::remove_dir_all(&root);
    }


    #[test]
    fn v358_find_exe_in_subdirs_missing_is_none() {
        let root = std::env::temp_dir().join(format!("v358-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert!(find_exe_in_subdirs(&root, Engine::Image).is_none(), "不存在的根目录应返回 None");
        std::fs::create_dir_all(&root).expect("创建根失败");
        assert!(find_exe_in_subdirs(&root, Engine::Image).is_none(), "空目录不应识别到 exe");
        let expected = root.join(Engine::Image.spec().exe).to_string_lossy().into_owned();
        assert_eq!(resolve_exe_in(&root, Engine::Image, Some("")), expected);
        let _ = std::fs::remove_dir_all(&root);
    }


    #[test]
    fn v358_find_exe_in_subdirs_is_case_insensitive() {
        let root = std::env::temp_dir().join(format!("v358-case-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join(Engine::Video.dir_name("20261118"));
        std::fs::create_dir_all(&folder).expect("创建目录失败");
        let upper = folder.join("H3-NCNN-VULKAN.EXE");
        std::fs::write(&upper, b"MZ").expect("写 exe 失败");
        let found = find_exe_in_subdirs(&root, Engine::Video).expect("大小写不同也应识别");
        assert!(found.to_string_lossy().to_lowercase().ends_with("h3-ncnn-vulkan.exe"));
        let _ = std::fs::remove_dir_all(&root);
    }


    #[test]
    fn magi_key_falls_back_to_video_command() {
        let cfg = base();
        let r = build_command(Engine::from_key("magi"), &cfg, "video.exe");
        assert_eq!(r.args.first().map(String::as_str), Some("video.exe"));
        assert!(r.errors.is_empty(), "回退 VIDEO 后应可构建: {:?}", r.errors);
        assert!(r.args.iter().any(|arg| arg == "-p"), "VIDEO 构建应含 -p");
        assert!(!r.preview.contains("magi2"), "预览不得出现 MAGI 资产名");
        assert!(!r.args.iter().any(|arg| arg.contains("magi2")), "参数不得出现 MAGI 资产名");
    }


    #[test]
    fn v361_ref2va_default_short_edge_512_and_large_edge_warns() {
        let mut cfg = with(&[
            ("mode", json!("ref2va")),
            ("refImages", json!(["sheet.png"])),
        ]);
        cfg.as_object_mut().expect("base 是对象").remove("referenceShortEdge");
        let r = build_video_command(&cfg, EXE);
        assert_eq!(values_after(&r.args, "--reference-short-edge"), ["512"]);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(!r.warnings.iter().any(|w| w.contains("参考短边")), "{:?}", r.warnings);

        let explicit = with(&[
            ("mode", json!("ref2va")),
            ("refImages", json!(["sheet.png"])),
            ("referenceShortEdge", json!(2048)),
        ]);
        let r2 = build_video_command(&explicit, EXE);
        assert_eq!(values_after(&r2.args, "--reference-short-edge"), ["2048"]);
        assert!(r2.warnings.iter().any(|w| w.contains("参考短边") && w.contains("显存")),
            "显式大短边应给出显存告警: {:?}", r2.warnings);

        let t2va = with(&[("mode", json!("t2va")), ("referenceShortEdge", json!(2048))]);
        let r3 = build_video_command(&t2va, EXE);
        assert!(!r3.warnings.iter().any(|w| w.contains("参考短边")), "t2va 不应提示参考短边");
    }
}
