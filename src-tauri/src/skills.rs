

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};


pub fn skills_dir() -> PathBuf {
    crate::constants::app_dir().join("skills")
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SkillInfo {
    pub id: String,
    pub name: String,
    pub title: String,
    pub description: String,
    pub version: String,
    pub author: String,
    pub tags: Vec<String>,
    pub dir: String,

    pub source: String,
    pub has_recipe: bool,
    pub recipe: Option<Value>,
    pub body: String,
    pub updated_ms: i64,
    pub error: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SkillCreatePayload {
    pub id: String,
    pub name: String,
    pub title: String,
    pub description: String,
    pub version: String,
    pub author: String,
    pub tags: Vec<String>,
    pub body: String,
    pub recipe: Option<Value>,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub imported: Vec<String>,
    pub skipped: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct ExportBundle {
    kind: String,
    format_version: u32,
    skill_md: String,
    recipe: Option<Value>,
}

const EXPORT_KIND: &str = "ncnn-vulkan-cc-skill";


pub fn parse_skill_md(text: &str) -> (HashMap<String, String>, String) {
    let mut map = HashMap::new();
    let normalized = text.replace("\r\n", "\n");
    let trimmed = normalized.trim_start_matches('\u{feff}');
    if let Some(rest) = trimmed.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---") {
            let fm = &rest[..end];
            for line in fm.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim().to_lowercase();
                    let mut val = v.trim().to_string();
                    if val.len() >= 2
                        && ((val.starts_with('"') && val.ends_with('"'))
                            || (val.starts_with('\'') && val.ends_with('\'')))
                    {
                        val = val[1..val.len() - 1].to_string();
                    }
                    map.insert(key, val);
                }
            }
            let after = &rest[end + 4..];
            let body = after
                .trim_start_matches('-')
                .trim_start_matches('\n')
                .trim()
                .to_string();
            return (map, body);
        }
    }
    (map, trimmed.trim().to_string())
}

fn yaml_scalar(v: &str) -> String {
    let needs_quote = v.contains(':') || v.contains('#') || v.starts_with(' ') || v.ends_with(' ');
    if needs_quote {
        format!("\"{}\"", v.replace('"', "'"))
    } else {
        v.to_string()
    }
}


pub fn render_skill_md(
    name: &str,
    title: &str,
    description: &str,
    version: &str,
    author: &str,
    tags: &[String],
    body: &str,
) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("name: {}\n", yaml_scalar(name)));
    if !title.trim().is_empty() {
        out.push_str(&format!("title: {}\n", yaml_scalar(title.trim())));
    }
    out.push_str(&format!("description: {}\n", yaml_scalar(description.trim())));
    if !version.trim().is_empty() {
        out.push_str(&format!("version: {}\n", yaml_scalar(version.trim())));
    }
    if !author.trim().is_empty() {
        out.push_str(&format!("author: {}\n", yaml_scalar(author.trim())));
    }
    if !tags.is_empty() {
        out.push_str(&format!(
            "tags: {}\n",
            tags.iter()
                .map(|t| t.trim())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    out.push_str("---\n\n");
    out.push_str(body.trim());
    out.push('\n');
    out
}

fn split_tags(raw: &str) -> Vec<String> {
    let mut r = raw.trim();
    if r.starts_with('[') && r.ends_with(']') {
        r = &r[1..r.len() - 1];
    }
    r.split(|c| c == ',' || c == '，' || c == ';' || c == '；')
        .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}


pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    for ch in input.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == '-' || ch == '_' || ch == ' ' || ch == '·')
            && !out.is_empty()
            && !out.ends_with('-')
        {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

pub fn valid_skill_id(id: &str) -> bool {
    let len = id.len();
    if !(2..=48).contains(&len) {
        return false;
    }
    id.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn dir_mtime_ms(dir: &Path) -> i64 {
    fs::metadata(dir)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_skill_dir(dir: &Path, source: &str) -> Option<SkillInfo> {
    let md_path = dir.join("SKILL.md");
    if !md_path.is_file() {
        return None;
    }
    let id = dir.file_name()?.to_string_lossy().to_string();
    let text = fs::read_to_string(&md_path).unwrap_or_default();
    let (fm, body) = parse_skill_md(&text);
    let mut info = SkillInfo::default();
    info.id = id;
    info.name = fm.get("name").cloned().unwrap_or_default();
    info.title = fm
        .get("title")
        .cloned()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| {
            if info.name.is_empty() {
                info.id.clone()
            } else {
                info.name.clone()
            }
        });
    info.description = fm.get("description").cloned().unwrap_or_default();
    info.version = fm.get("version").cloned().unwrap_or_default();
    info.author = fm.get("author").cloned().unwrap_or_default();
    info.tags = split_tags(fm.get("tags").map(|s| s.as_str()).unwrap_or(""));
    info.dir = dir.to_string_lossy().to_string();
    info.source = source.to_string();
    info.body = body;
    info.updated_ms = dir_mtime_ms(dir);
    let recipe_path = dir.join("skill.json");
    if recipe_path.is_file() {
        match fs::read_to_string(&recipe_path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()))
        {
            Ok(mut r) => {
                if r.is_object() {
                    if let Some(obj) = r.as_object_mut() {
                        obj.remove("$schema");
                    }
                    info.has_recipe = true;
                    info.recipe = Some(r);
                } else {
                    info.error = "skill.json 必须是 JSON 对象".to_string();
                }
            }
            Err(err) => {
                info.error = format!("skill.json 解析失败：{}", err);
            }
        }
    }
    Some(info)
}

fn scan_root(root: &Path, out: &mut Vec<SkillInfo>) {
    let Ok(rd) = fs::read_dir(root) else { return };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if let Some(info) = read_skill_dir(&entry.path(), "user") {
            out.push(info);
        }
    }
}


fn builtin_skills() -> Vec<SkillCreatePayload> {
    let body_common = "## 使用方式\n\n1. 在「技能」页点击「套用到生成页」，配方会自动填入引擎、工作流、提示词与生成参数。\n2. 回到创作台补充模型目录 / 参考素材（如需要），检查命令预览后点击运行。\n3. 想微调可直接改表单，不影响技能本身；满意后可点「新建技能」把当前参数另存为新技能。\n";
    vec![
        SkillCreatePayload {
            id: "h3-t2va-cinematic".into(),
            name: "h3-t2va-cinematic".into(),
            title: "电影感 · 文生视频（T2VA）".into(),
            description: "MiniMax H3 Video 文生视频：832×480、2.33 秒（56 帧）、50 调度点，电影感镜头提示词模板。".into(),
            version: "1.0.0".into(),
            author: "ncnn vulkan CC".into(),
            tags: vec!["视频".into(), "T2VA".into(), "入门".into()],
            body: format!(
                "# 电影感 · 文生视频（T2VA）\n\n适用：只需一段文字直接生成带环境声的短视频。默认 832×480、56 帧（约 2.33 秒）、调度点 50、种子 42。\n\n## 提示词建议\n\n- 主体 + 动作 + 环境 + 镜头运动 + 光线/色调，例如：`清晨薄雾中的山间小径，镜头缓慢前推，暖金色晨光穿过树林，浅景深，35mm 胶片质感`。\n- 声音与配乐直接写在提示词里（例如 `overall_soundscape:` / `non_diegetic_music:`）。\n\n## 模型与 LoRA\n\n- 确认视频模型目录（默认 `models/h3`）已就绪；如需加速或风格，可在高级选项添加 `.safetensors` LoRA 并设置强度。\n\n{}",
                body_common
            ),
            recipe: Some(json!({
                "engine": "video",
                "mode": "t2va",
                "sharedPrompt": true,
                "prompts": ["清晨薄雾中的山间小径，镜头缓慢前推，暖金色晨光穿过树林，浅景深，35mm 胶片质感"],
                "output": "cinematic-t2va.webm",
                "size": "832,480",
                "duration": 2.33,
                "scheduler": 50,
                "seed": 42,
                "referenceShortEdge": 512,
                "referenceVideoShortEdge": 768,
                "loras": [],
                "bakeEnabled": false,
                "bakeModulations": "video",
                "roughMode": 0,
                "kvCacheMib": 6144,
                "ramBudget": 0,
                "vramBudget": 0,
                "estimateMemory": false
            })),
        },
        SkillCreatePayload {
            id: "h3-fl2va-transition".into(),
            name: "h3-fl2va-transition".into(),
            title: "首尾帧 · 无缝过渡（FL2VA）".into(),
            description: "MiniMax H3 Video 首尾帧工作流：多关键帧 + 可选尾帧分段生成，适合镜头衔接与转场。".into(),
            version: "1.0.0".into(),
            author: "ncnn vulkan CC".into(),
            tags: vec!["视频".into(), "FL2VA".into(), "转场".into()],
            body: format!(
                "# 首尾帧 · 无缝过渡（FL2VA）\n\n适用：给定关键帧（`-i`）与可选尾帧（`--last-image`），在相邻关键帧之间生成过渡视频。\n\n## 使用步骤\n\n1. 套用本技能后，在「首尾帧工作流」卡片添加 2 张以上关键帧图片，按顺序排列；可选设置最终关键帧。\n2. 每段时长按 17n+5 帧向上取整（0.9~14.4 秒），多段时提示词可共享或每段一条。\n3. 如启用「所有段共享同一条提示词」，只需填写第 1 段提示词。\n\n{}",
                body_common
            ),
            recipe: Some(json!({
                "engine": "video",
                "mode": "fl2va",
                "sharedPrompt": true,
                "prompts": ["从首帧平滑过渡到尾帧：主体自然运动，镜头稳定，光线与环境连续，电影感细节"],
                "output": "fl2va-transition.webm",
                "size": "832,480",
                "duration": 2.33,
                "segmentDurations": [2.33, 2.33],
                "scheduler": 50,
                "seed": 42,
                "referenceShortEdge": 512,
                "referenceVideoShortEdge": 768,
                "loras": [],
                "bakeEnabled": false,
                "bakeModulations": "video",
                "roughMode": 0,
                "kvCacheMib": 6144,
                "ramBudget": 0,
                "vramBudget": 0,
                "estimateMemory": false
            })),
        },
        SkillCreatePayload {
            id: "h3-ref2va-multimodal".into(),
            name: "h3-ref2va-multimodal".into(),
            title: "多模态参考 · 角色与场景（Ref2VA）".into(),
            description: "MiniMax H3 Video 多模态参考：图片 ≤9 / 视频 ≤3 / 音频 ≤3，提示词用 <Picture 1> 等编号引用。".into(),
            version: "1.0.0".into(),
            author: "ncnn vulkan CC".into(),
            tags: vec!["视频".into(), "Ref2VA".into(), "多模态参考".into()],
            body: format!(
                "# 多模态参考 · 角色与场景（Ref2VA）\n\n适用：用参考图 / 参考视频 / 参考音频约束角色、场景、动作与声音。\n\n## 引用规则\n\n- 图片最多 9 张、视频最多 3 个、音频最多 3 个；Prompt 按类型分别从 1 开始编号：`<Picture 1>`、`<Video 1>`、`<Audio 1>`。\n- 参考短边默认 512（图片）/ 768（视频）；显式更大值会追加显存告警。\n- 也可在资产中心「参考素材」把收藏的图片 / 视频 / 音频一键加入当前生成。\n\n{}",
                body_common
            ),
            recipe: Some(json!({
                "engine": "video",
                "mode": "ref2va",
                "sharedPrompt": true,
                "prompts": ["<Picture 1> 中的主体在 <Video 1> 的镜头运动下自然活动，环境声参考 <Audio 1>，电影感光影，细节清晰"],
                "output": "ref2va-multimodal.webm",
                "size": "832,480",
                "duration": 2.33,
                "scheduler": 50,
                "seed": 42,
                "referenceShortEdge": 512,
                "referenceVideoShortEdge": 768,
                "loras": [],
                "bakeEnabled": false,
                "bakeModulations": "video",
                "roughMode": 0,
                "kvCacheMib": 6144,
                "ramBudget": 0,
                "vramBudget": 0,
                "estimateMemory": false
            })),
        },
        SkillCreatePayload {
            id: "h3-t2i-poster".into(),
            name: "h3-t2i-poster".into(),
            title: "极简海报 · 文生图（T2I）".into(),
            description: "MiniMax H3 Image 文生图：1024×1024、6 步，极简版式与留白提示词模板。".into(),
            version: "1.0.0".into(),
            author: "ncnn vulkan CC".into(),
            tags: vec!["图像".into(), "T2I".into(), "海报".into()],
            body: format!(
                "# 极简海报 · 文生图（T2I）\n\n适用：生成单张图像 / 海报底图，默认 1024×1024、6 步、种子 42。\n\n## 提示词建议\n\n- 先写用途与版式（「极简风格竖版海报」），再写主体、背景、留白与质感。\n- 需要文字时把文案放在中文引号里，例如：标题写「「山野一盏茶」」。\n\n{}",
                body_common
            ),
            recipe: Some(json!({
                "engine": "image",
                "mode": "t2i",
                "prompt": "极简风格的中国风茶饮海报：一杯冒着热气的龙井茶置于画面中央，背景是淡雅山水剪影，留白充足，排版干净，高级质感",
                "images": [],
                "output": "poster.png",
                "size": "1024,1024",
                "sizeExplicit": true,
                "steps": 6,
                "seed": 42,
                "batch": 1,
                "roughMode": 0,
                "fixedModulations": 1,
                "cacheDir": "",
                "cacheSize": 512,
                "ramBudget": 0,
                "vramBudget": 0
            })),
        },
        SkillCreatePayload {
            id: "h3-edit-retouch".into(),
            name: "h3-edit-retouch".into(),
            title: "图像编辑 · 局部重绘（EDIT）".into(),
            description: "MiniMax H3 Image 编辑模式：参考图 + 提示词按需修改局部，默认分辨率跟随参考图。".into(),
            version: "1.0.0".into(),
            author: "ncnn vulkan CC".into(),
            tags: vec!["图像".into(), "EDIT".into(), "图像编辑".into()],
            body: format!(
                "# 图像编辑 · 局部重绘（EDIT）\n\n适用：上传参考图片，用提示词描述要修改的内容。\n\n## 使用步骤\n\n1. 套用本技能后，在图像生成页的参考图列表添加要编辑的图片（或在资产中心「参考素材」点击「加入生成」）。\n2. 编辑模式默认不传 `-s`，分辨率跟随参考图原图；手动指定尺寸时才按指定尺寸生成。\n\n{}",
                body_common
            ),
            recipe: Some(json!({
                "engine": "image",
                "mode": "edit",
                "prompt": "参考 <Picture 1>：保留主体结构与光影，只调整局部细节，使画面更干净、质感更真实",
                "images": [],
                "output": "edited.png",
                "size": "1024,1024",
                "sizeExplicit": false,
                "steps": 6,
                "seed": 42,
                "batch": 1,
                "roughMode": 0,
                "fixedModulations": 1,
                "cacheDir": "",
                "cacheSize": 512,
                "ramBudget": 0,
                "vramBudget": 0
            })),
        },
    ]
}

fn write_skill_dir(dir: &Path, payload: &SkillCreatePayload) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("创建技能目录失败：{}", e))?;
    let md = render_skill_md(
        &payload.name,
        &payload.title,
        &payload.description,
        if payload.version.trim().is_empty() { "1.0.0" } else { payload.version.trim() },
        if payload.author.trim().is_empty() { "u" } else { payload.author.trim() },
        &payload.tags,
        &payload.body,
    );
    fs::write(dir.join("SKILL.md"), md.as_bytes())
        .map_err(|e| format!("写入 SKILL.md 失败：{}", e))?;
    if let Some(recipe) = &payload.recipe {
        let serialized = serde_json::to_string_pretty(recipe)
            .map_err(|e| format!("序列化 skill.json 失败：{}", e))?;
        fs::write(dir.join("skill.json"), serialized.as_bytes())
            .map_err(|e| format!("写入 skill.json 失败：{}", e))?;
    }
    Ok(())
}


pub fn ensure_builtin_in(root: &Path) -> usize {
    let mut created = 0usize;
    for payload in builtin_skills() {
        let dir = root.join(&payload.id);
        if dir.join("SKILL.md").is_file() {
            continue;
        }
        if write_skill_dir(&dir, &payload).is_ok() {
            created += 1;
        }
    }
    created
}


pub fn ensure_builtin() -> usize {
    ensure_builtin_in(&skills_dir())
}


fn builtin_order(id: &str) -> i64 {
    builtin_skills()
        .iter()
        .position(|b| b.id == id)
        .map(|i| i as i64)
        .unwrap_or(1000)
}

fn list_skills_in(root: &Path) -> Vec<SkillInfo> {
    let mut out = Vec::new();
    scan_root(root, &mut out);
    for s in out.iter_mut() {
        if builtin_order(&s.id) < 1000 {
            s.source = "builtin".to_string();
        }
    }
    out.sort_by(|a, b| {
        builtin_order(&a.id)
            .cmp(&builtin_order(&b.id))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    out
}


pub fn list_skills() -> Vec<SkillInfo> {
    ensure_builtin();
    list_skills_in(&skills_dir())
}

fn unique_id(root: &Path, base: &str) -> String {
    let mut candidate = base.to_string();
    let mut n = 2;
    while root.join(&candidate).exists() {
        candidate = format!("{}-{}", base, n);
        n += 1;
    }
    candidate
}

fn copy_skill_dir(src: &Path, dst: &Path, depth: usize) -> Result<(), String> {
    if depth > 4 {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|e| format!("创建目录失败：{}", e))?;
    let rd = fs::read_dir(src).map_err(|e| format!("读取目录失败：{}", e))?;
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            copy_skill_dir(&entry.path(), &dst.join(&name), depth + 1)?;
        } else if ft.is_file() {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if size > 8 * 1024 * 1024 {
                continue;
            }
            fs::copy(entry.path(), dst.join(&name))
                .map_err(|e| format!("复制文件失败：{}", e))?;
        }
    }
    Ok(())
}

fn import_one_dir(src: &Path, root: &Path) -> Result<String, String> {
    let text = fs::read_to_string(src.join("SKILL.md"))
        .map_err(|e| format!("读取 SKILL.md 失败：{}", e))?;
    let (fm, _) = parse_skill_md(&text);
    let folder = src
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut base = slugify(fm.get("name").map(|s| s.as_str()).unwrap_or(""));
    if base.is_empty() {
        base = slugify(&folder);
    }
    if !valid_skill_id(&base) {
        base = format!("skill-{}", &uuid::Uuid::new_v4().to_string().replace('-', "")[..6]);
    }
    let id = unique_id(root, &base);
    let dst = root.join(&id);
    copy_skill_dir(src, &dst, 0)?;
    Ok(id)
}


pub fn import_folder_to(root: &Path, path: &str) -> Result<ImportResult, String> {
    fs::create_dir_all(root).map_err(|e| format!("创建技能目录失败：{}", e))?;
    let src = Path::new(path.trim());
    if !src.is_dir() {
        return Err(format!("目录不存在：{}", path));
    }
    let mut result = ImportResult::default();
    if src.join("SKILL.md").is_file() {
        match import_one_dir(src, root) {
            Ok(id) => result.imported.push(id),
            Err(err) => result.skipped.push(format!("{}（{}）", src.display(), err)),
        }
        return Ok(result);
    }
    for entry in fs::read_dir(src)
        .map_err(|e| format!("读取目录失败：{}", e))?
        .flatten()
    {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let sub = entry.path();
        if !sub.join("SKILL.md").is_file() {
            continue;
        }
        match import_one_dir(&sub, root) {
            Ok(id) => result.imported.push(id),
            Err(err) => result.skipped.push(format!("{}（{}）", sub.display(), err)),
        }
    }
    if result.imported.is_empty() && result.skipped.is_empty() {
        return Err("该目录下没有找到技能（需要包含 SKILL.md 的子目录）".to_string());
    }
    Ok(result)
}

pub fn import_folder(path: &str) -> Result<ImportResult, String> {
    import_folder_to(&skills_dir(), path)
}

fn import_file_to(root: &Path, path: &str) -> Result<SkillInfo, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("读取文件失败：{}", e))?;
    let bundle: ExportBundle = serde_json::from_str(&text)
        .map_err(|e| format!("不是有效的技能导出文件（.skill.json）：{}", e))?;
    if bundle.kind != EXPORT_KIND {
        return Err("不是 ncnn vulkan CC 技能导出文件（kind 字段不匹配）".to_string());
    }
    let (fm, body) = parse_skill_md(&bundle.skill_md);
    fs::create_dir_all(root).map_err(|e| format!("创建技能目录失败：{}", e))?;
    let mut base = slugify(fm.get("name").map(|s| s.as_str()).unwrap_or(""));
    if base.is_empty() {
        base = "imported-skill".to_string();
    }
    if !valid_skill_id(&base) {
        base = format!("skill-{}", &uuid::Uuid::new_v4().to_string().replace('-', "")[..6]);
    }
    let id = unique_id(root, &base);
    let payload = SkillCreatePayload {
        id: id.clone(),
        name: if fm.get("name").map(|s| !s.trim().is_empty()).unwrap_or(false) {
            fm.get("name").cloned().unwrap_or_default()
        } else {
            id.clone()
        },
        title: fm.get("title").cloned().unwrap_or_default(),
        description: fm.get("description").cloned().unwrap_or_default(),
        version: fm.get("version").cloned().unwrap_or_else(|| "1.0.0".into()),
        author: fm.get("author").cloned().unwrap_or_default(),
        tags: split_tags(fm.get("tags").map(|s| s.as_str()).unwrap_or("")),
        body,
        recipe: bundle.recipe,
    };
    let dir = root.join(&id);
    write_skill_dir(&dir, &payload)?;
    read_skill_dir(&dir, "user").ok_or_else(|| "导入后读取技能失败".to_string())
}


pub fn import_file(path: &str) -> Result<SkillInfo, String> {
    import_file_to(&skills_dir(), path)
}

fn create_skill_in(root: &Path, payload: SkillCreatePayload) -> Result<SkillInfo, String> {
    fs::create_dir_all(root).map_err(|e| format!("创建技能目录失败：{}", e))?;
    let id = payload.id.trim().to_lowercase();
    if !valid_skill_id(&id) {
        return Err("技能标识只能包含小写字母、数字、- 与 _，长度 2–48（例如 my-poster-skill）".to_string());
    }
    if payload.title.trim().is_empty() && payload.name.trim().is_empty() {
        return Err("请填写技能名称".to_string());
    }
    if builtin_order(&id) < 1000 {
        return Err(format!("技能标识与内置示例冲突：{}，请更换标识", id));
    }
    let dir = root.join(&id);
    if dir.exists() {
        return Err(format!("已存在同名技能：{}，请更换标识", id));
    }
    let mut p = payload;
    p.id = id.clone();
    if p.name.trim().is_empty() {
        p.name = id.clone();
    }
    if p.description.trim().is_empty() {
        return Err("请填写技能描述（用于卡片上的一句话说明）".to_string());
    }
    if p.body.trim().is_empty() {
        p.body = format!(
            "# {}\n\n{}\n",
            if p.title.trim().is_empty() { &p.name } else { p.title.trim() },
            p.description.trim()
        );
    }
    write_skill_dir(&dir, &p)?;
    read_skill_dir(&dir, "user").ok_or_else(|| "创建后读取技能失败".to_string())
}


pub fn create_skill(payload: SkillCreatePayload) -> Result<SkillInfo, String> {
    create_skill_in(&skills_dir(), payload)
}

fn find_user_skill_dir_in(root: &Path, id: &str) -> Result<PathBuf, String> {
    if !valid_skill_id(id) {
        return Err("非法的技能标识".to_string());
    }
    if builtin_order(id) < 1000 {
        return Err("内置示例技能不可删除（可复制为新技能后修改）".to_string());
    }
    let dir = root.join(id);
    if dir.join("SKILL.md").is_file() {
        Ok(dir)
    } else {
        Err(format!("未在技能目录找到技能：{}", id))
    }
}

fn delete_skill_in(root: &Path, id: &str) -> Result<(), String> {
    let dir = find_user_skill_dir_in(root, id)?;
    fs::remove_dir_all(&dir).map_err(|e| format!("删除技能失败：{}", e))
}


pub fn delete_skill(id: &str) -> Result<(), String> {
    delete_skill_in(&skills_dir(), id)
}

fn export_skill_in(root: &Path, id: &str, dest: &str) -> Result<(), String> {
    let list = list_skills_in(root);
    let skill = list
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("技能不存在：{}", id))?;
    let md_path = Path::new(&skill.dir).join("SKILL.md");
    let skill_md =
        fs::read_to_string(&md_path).map_err(|e| format!("读取 SKILL.md 失败：{}", e))?;
    let bundle = ExportBundle {
        kind: EXPORT_KIND.to_string(),
        format_version: 1,
        skill_md,
        recipe: skill.recipe.clone(),
    };
    let json = serde_json::to_string_pretty(&bundle).map_err(|e| format!("序列化失败：{}", e))?;
    let dest_path = Path::new(dest.trim());
    if dest.trim().is_empty() {
        return Err("导出路径为空".to_string());
    }
    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(dest_path, json.as_bytes()).map_err(|e| format!("写入导出文件失败：{}", e))?;
    Ok(())
}


pub fn export_skill(id: &str, dest: &str) -> Result<(), String> {
    export_skill_bundle(&skills_dir(), id, dest)
}

fn export_skill_bundle(root: &Path, id: &str, dest: &str) -> Result<(), String> {
    if root == skills_dir() {
        ensure_builtin_in(root);
    }
    export_skill_in(root, id, dest)
}


const MAX_SKILL_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SKILL_ZIP_FILES: usize = 2000;
const MAX_SKILL_ZIP_BYTES: u64 = 96 * 1024 * 1024;
const MAX_SKILL_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;

fn is_junk_zip_entry(name: &str) -> bool {
    name.split('/')
        .any(|c| c.is_empty() || c == "__MACOSX" || c.starts_with('.'))
}


pub fn find_skill_roots(names: &[String]) -> Vec<String> {
    let mut roots: Vec<String> = Vec::new();
    for n in names {
        let parts: Vec<&str> = n.split('/').collect();
        if parts.is_empty()
            || !parts
                .last()
                .map(|x| x.eq_ignore_ascii_case("SKILL.md"))
                .unwrap_or(false)
        {
            continue;
        }
        let root = parts[..parts.len() - 1].join("/");
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots.sort_by(|a, b| {
        let da = a.split('/').filter(|x| !x.is_empty()).count();
        let db = b.split('/').filter(|x| !x.is_empty()).count();
        da.cmp(&db).then_with(|| a.cmp(b))
    });
    let mut selected: Vec<String> = Vec::new();
    for r in roots {
        let nested = selected
            .iter()
            .any(|s| s.is_empty() || r == *s || r.starts_with(&format!("{}/", s)));
        if !nested {
            selected.push(r);
        }
    }
    selected
}

fn safe_skill_rel_path(rel: &str) -> Option<Vec<String>> {
    let mut comps: Vec<String> = Vec::new();
    for c in rel.split('/') {
        if c.is_empty() || c == "." {
            continue;
        }
        if c == ".." || c.contains(':') || c.contains('\\') {
            return None;
        }
        comps.push(c.to_string());
        if comps.len() > 12 {
            return None;
        }
    }
    if comps.is_empty() {
        None
    } else {
        Some(comps)
    }
}

fn zip_id_base(md_text: &str, fallback_folder: &str) -> String {
    let (fm, _) = parse_skill_md(md_text);
    let mut base = slugify(fm.get("name").map(|s| s.as_str()).unwrap_or(""));
    if base.is_empty() {
        base = slugify(fallback_folder);
    }
    if !valid_skill_id(&base) {
        base = format!("skill-{}", &uuid::Uuid::new_v4().to_string().replace('-', "")[..6]);
    }
    base
}

fn write_zip_skill(
    archive: &mut zip::ZipArchive<fs::File>,
    entries: &[(String, usize)],
    root: &str,
    skills_root: &Path,
) -> Result<String, String> {
    let prefix = if root.is_empty() {
        String::new()
    } else {
        format!("{}/", root)
    };
    let md = entries
        .iter()
        .find(|(n, _)| {
            if let Some(rel) = n.strip_prefix(&prefix) {
                rel.eq_ignore_ascii_case("SKILL.md")
            } else {
                false
            }
        })
        .ok_or_else(|| "缺少 SKILL.md".to_string())?;
    let mut md_bytes: Vec<u8> = Vec::new();
    {
        let mut f = archive.by_index(md.1).map_err(|e| format!("读取 SKILL.md 失败：{}", e))?;
        f.read_to_end(&mut md_bytes).map_err(|e| format!("读取 SKILL.md 失败：{}", e))?;
    }
    let md_text = String::from_utf8_lossy(&md_bytes).to_string();
    if parse_skill_md(&md_text).0.is_empty() && parse_skill_md(&md_text).1.trim().is_empty() {
        return Err("SKILL.md 内容为空".to_string());
    }
    let fallback = root.rsplit('/').next().unwrap_or("").trim();
    let base = zip_id_base(&md_text, if root.is_empty() { "imported-skill" } else { fallback });
    let id = unique_id(skills_root, &base);
    let dst = skills_root.join(&id);
    let write_result = (|| -> Result<(), String> {
        fs::create_dir_all(&dst).map_err(|e| format!("创建技能目录失败：{}", e))?;
        for (name, idx) in entries {
            let Some(rel) = name.strip_prefix(&prefix) else { continue };
            let Some(parts) = safe_skill_rel_path(rel) else { continue };
            let mut data: Vec<u8> = Vec::new();
            {
                let mut f = archive.by_index(*idx).map_err(|e| format!("读取 ZIP 条目失败：{}", e))?;
                f.read_to_end(&mut data).map_err(|e| format!("读取 ZIP 条目失败：{}", e))?;
            }
            let mut dest = dst.clone();
            for part in &parts {
                dest.push(part);
            }
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{}", e))?;
            }
            fs::write(&dest, &data).map_err(|e| format!("写入技能文件失败：{}", e))?;
        }
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_dir_all(&dst);
        return Err(err);
    }
    Ok(id)
}

fn import_zip_to(path: &str, skills_root: &Path) -> Result<ImportResult, String> {
    let src = Path::new(path.trim());
    if !src.is_file() {
        return Err(format!("ZIP 文件不存在：{}", path));
    }
    fs::create_dir_all(skills_root).map_err(|e| format!("创建技能目录失败：{}", e))?;
    let file = fs::File::open(src).map_err(|e| format!("打开 ZIP 失败：{}", e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("不是有效的 ZIP 压缩包：{}", e))?;
    let mut entries: Vec<(String, usize)> = Vec::new();
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let f = archive.by_index(i).map_err(|e| format!("读取 ZIP 失败：{}", e))?;
        if f.is_dir() {
            continue;
        }
        let Some(enclosed) = f.enclosed_name() else { continue };
        let name = enclosed.to_string_lossy().replace('\\', "/");
        if is_junk_zip_entry(&name) {
            continue;
        }
        if f.size() > MAX_SKILL_FILE_BYTES {
            return Err(format!("ZIP 内单个文件超过 8MB，已拒绝导入：{}", name));
        }
        total += f.size();
        if entries.len() >= MAX_SKILL_ZIP_FILES || total > MAX_SKILL_ZIP_BYTES {
            return Err("ZIP 内容过多（超过 2000 个文件或解压后超过 96MB），已拒绝导入".to_string());
        }
        entries.push((name, i));
    }
    let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    let roots = find_skill_roots(&names);
    if roots.is_empty() {
        return Err("ZIP 中没有找到技能：需要包含 SKILL.md（可位于压缩包根目录、技能文件夹内，或 skills/<名称>/SKILL.md）".to_string());
    }
    let mut result = ImportResult::default();
    for root in roots {
        match write_zip_skill(&mut archive, &entries, &root, skills_root) {
            Ok(id) => result.imported.push(id),
            Err(err) => {
                let label = if root.is_empty() { "压缩包根目录".to_string() } else { root };
                result.skipped.push(format!("{}（{}）", label, err));
            }
        }
    }
    if result.imported.is_empty() && result.skipped.is_empty() {
        return Err("ZIP 中没有可导入的技能".to_string());
    }
    Ok(result)
}


pub fn import_zip(path: &str) -> Result<ImportResult, String> {
    import_zip_to(path, &skills_dir())
}

fn install_markdown_to(text: &str, skills_root: &Path) -> Result<String, String> {
    let clean = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    if clean.trim().is_empty() {
        return Err("SKILL.md 内容为空".to_string());
    }
    let (fm, body) = parse_skill_md(&clean);
    if fm.is_empty() && body.trim().is_empty() {
        return Err("SKILL.md 内容为空".to_string());
    }
    fs::create_dir_all(skills_root).map_err(|e| format!("创建技能目录失败：{}", e))?;
    let mut base = slugify(fm.get("name").map(|s| s.as_str()).unwrap_or(""));
    if base.is_empty() || !valid_skill_id(&base) {
        base = format!("skill-{}", &uuid::Uuid::new_v4().to_string().replace('-', "")[..6]);
    }
    let id = unique_id(skills_root, &base);
    let dir = skills_root.join(&id);
    fs::create_dir_all(&dir).map_err(|e| format!("创建技能目录失败：{}", e))?;
    let full = if fm.is_empty() {
        format!(
            "---\nname: {}\ndescription: 从链接安装的技能\n---\n\n{}\n",
            id,
            clean.trim()
        )
    } else if clean.ends_with('\n') {
        clean.clone()
    } else {
        format!("{}\n", clean)
    };
    fs::write(dir.join("SKILL.md"), full.as_bytes())
        .map_err(|e| format!("写入 SKILL.md 失败：{}", e))?;
    Ok(id)
}


pub fn normalize_skill_url(input: &str) -> Result<String, String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err("请输入技能链接".to_string());
    }
    let with_scheme = if raw.starts_with("github.com/") || raw.starts_with("www.github.com/") {
        format!("https://{}", raw)
    } else {
        raw.to_string()
    };
    let Some((scheme, rest)) = with_scheme.split_once("://") else {
        return Err("仅支持 http(s) 链接（例如 https://github.com/owner/repo 或 https://…/skill.zip）".to_string());
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err("仅支持 http(s) 链接（例如 https://github.com/owner/repo 或 https://…/skill.zip）".to_string());
    }
    let clean = rest.split('#').next().unwrap_or(rest);
    let clean_no_query = clean.split('?').next().unwrap_or(clean);
    let host = clean_no_query.split('/').next().unwrap_or("").to_lowercase();
    if host == "github.com" || host == "www.github.com" {
        let lower = clean_no_query.to_lowercase();
        if !lower.contains("/archive/") && !lower.contains("/releases/") && !lower.contains("/raw/") {
            let path = &clean_no_query[host.len()..];
            let segs: Vec<&str> = path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
            if segs.len() == 2 {
                let repo = segs[1].trim_end_matches(".git");
                if !repo.is_empty() {
                    return Ok(format!("https://github.com/{}/{}/archive/HEAD.zip", segs[0], repo));
                }
            } else if segs.len() >= 5 && segs[2].eq_ignore_ascii_case("blob") {
                return Ok(format!(
                    "https://raw.githubusercontent.com/{}/{}/{}",
                    segs[0],
                    segs[1],
                    segs[3..].join("/")
                ));
            }
        }
    }
    Ok(with_scheme)
}


pub(crate) fn url_download_key(url: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in url.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", hash)
}


fn curl_download_skill(
    url: &str,
    part: &str,
    resume: bool,
) -> std::io::Result<std::process::Output> {
    let mut cmd = std::process::Command::new("curl.exe");
    cmd.args([
        "-L", "--fail", "--silent", "--show-error",
        "--retry", "3", "--retry-delay", "2",
        "--connect-timeout", "15", "--max-time", "600",
    ]);
    if resume {
        cmd.args(["-C", "-"]);
    }
    cmd.args([
        "-A", concat!("ncnn-vulkan-CC/", env!("CARGO_PKG_VERSION")),
        "-o", part, url,
    ]);
    cmd.output()
}


pub fn install_from_url(input: &str) -> Result<ImportResult, String> {
    let url = normalize_skill_url(input)?;
    let partial_dir = crate::constants::app_dir().join("downloads").join("skills");
    let _ = fs::create_dir_all(&partial_dir);
    let part = partial_dir.join(format!("{}.part", url_download_key(&url)));
    let part_str = part.to_string_lossy().to_string();
    let root = skills_dir();

    let mut out = curl_download_skill(&url, &part_str, true)
        .map_err(|e| format!("无法运行 curl.exe 下载技能：{}", e))?;
    let mut code = out.status.code();
    let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if !out.status.success() && have > 0 && matches!(code, Some(22) | Some(33)) {
        crate::diagnostics::log(format!(
            "skills:url_resume_fallback hash={} code={:?} part_bytes={} action=restart",
            url_download_key(&url), code, have
        ));
        let _ = fs::remove_file(&part);
        out = curl_download_skill(&url, &part_str, false)
            .map_err(|e| format!("无法运行 curl.exe 下载技能：{}", e))?;
        code = out.status.code();
        have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    }
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(300)
            .collect::<String>();
        let why = if err.is_empty() { format!("curl 退出码 {:?}", code) } else { err };
        if have > 0 {
            return Err(format!(
                "下载技能失败：{}（已下载 {:.1} MB 已保留，再次点击「从链接安装」将从断点续传）",
                why,
                have as f64 / 1048576.0
            ));
        }
        let _ = fs::remove_file(&part);
        return Err(format!("下载技能失败：{}", why));
    }
    if have == 0 {
        let _ = fs::remove_file(&part);
        return Err("下载内容为空".to_string());
    }
    if have > MAX_SKILL_DOWNLOAD_BYTES {
        let _ = fs::remove_file(&part);
        return Err("下载文件超过 64MB，已拒绝安装技能".to_string());
    }

    let result = (|| -> Result<ImportResult, String> {
        let mut head = [0u8; 512];
        let mut file = fs::File::open(&part).map_err(|e| format!("读取下载文件失败：{}", e))?;
        let n = file.read(&mut head).map_err(|e| format!("读取下载文件失败：{}", e))?;
        let head = &head[..n];
        if head.starts_with(&[0x50, 0x4b, 0x03, 0x04])
            || head.starts_with(&[0x50, 0x4b, 0x05, 0x06])
        {
            return import_zip_to(&part_str, &root);
        }
        drop(file);
        let bytes = fs::read(&part).map_err(|e| format!("读取下载文件失败：{}", e))?;
        let url_path = url.split('?').next().unwrap_or(&url).split('#').next().unwrap_or(&url).to_lowercase();
        if bytes.iter().take(64).any(|b| *b == b'{') {
            let text = String::from_utf8_lossy(&bytes);
            if text.contains(EXPORT_KIND) {
                let s = import_file_to(&root, &part_str)?;
                return Ok(ImportResult { imported: vec![s.id], skipped: Vec::new() });
            }
        }
        if url_path.ends_with(".md") || url_path.contains("skill.md") {
            let text = String::from_utf8(bytes)
                .map_err(|_| "链接内容不是有效的 UTF-8 文本（SKILL.md）".to_string())?;
            let id = install_markdown_to(&text, &root)?;
            return Ok(ImportResult { imported: vec![id], skipped: Vec::new() });
        }
        Err("无法识别链接内容：支持 GitHub 仓库链接、ZIP 压缩包直链、raw SKILL.md 或 .skill.json 导出文件".to_string())
    })();
    let _ = fs::remove_file(&part);
    result
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_and_id_rules() {
        assert_eq!(slugify("My Poster Skill!"), "my-poster-skill");
        assert_eq!(slugify("  h3 turbo  "), "h3-turbo");
        assert_eq!(slugify("中文名称"), "");
        assert!(valid_skill_id("h3-t2va-cinematic"));
        assert!(valid_skill_id("a1"));
        assert!(!valid_skill_id("A-Bad"));
        assert!(!valid_skill_id("a"));
    }

    #[test]
    fn frontmatter_roundtrip() {
        let text = render_skill_md(
            "demo-skill",
            "演示技能",
            "一句话说明",
            "1.2.0",
            "tester",
            &["视频".to_string(), "入门".to_string()],
            "# 正文\n\n详细说明",
        );
        let (fm, body) = parse_skill_md(&text);
        assert_eq!(fm.get("name").map(String::as_str), Some("demo-skill"));
        assert_eq!(fm.get("title").map(String::as_str), Some("演示技能"));
        assert_eq!(fm.get("version").map(String::as_str), Some("1.2.0"));
        assert_eq!(split_tags(fm.get("tags").map(String::as_str).unwrap_or("")), vec!["视频", "入门"]);
        assert!(body.contains("# 正文"));
        let (fm2, body2) = parse_skill_md("# 无 frontmatter\n内容");
        assert!(fm2.is_empty());
        assert_eq!(body2, "# 无 frontmatter\n内容");
    }

    #[test]
    fn builtin_payloads_are_valid() {
        let builtins = builtin_skills();
        assert_eq!(builtins.len(), 5);
        let mut ids = Vec::new();
        for b in &builtins {
            assert!(valid_skill_id(&b.id), "内置技能 ID 非法：{}", b.id);
            assert!(!b.title.trim().is_empty());
            assert!(!b.description.trim().is_empty());
            assert!(!ids.contains(&b.id));
            ids.push(b.id.clone());
            let recipe = b.recipe.as_ref().expect("内置技能必须带配方");
            let engine = recipe.get("engine").and_then(Value::as_str).unwrap_or("");
            assert!(engine == "video" || engine == "image", "{} engine={}", b.id, engine);
            let mode = recipe.get("mode").and_then(Value::as_str).unwrap_or("");
            match engine {
                "video" => assert!(["t2va", "fl2va", "ref2va"].contains(&mode), "{} mode={}", b.id, mode),
                _ => assert!(["t2i", "edit"].contains(&mode), "{} mode={}", b.id, mode),
            }
        }
    }

    #[test]
    fn create_list_export_import_delete_roundtrip() {
        let root = std::env::temp_dir().join(format!("h3-skills-unit-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let payload = SkillCreatePayload {
            id: "unit-demo".into(),
            name: "unit-demo".into(),
            title: "单元测试技能".into(),
            description: "测试创建/列表/导出/导入/删除".into(),
            version: "1.0.0".into(),
            author: "tester".into(),
            tags: vec!["测试".into()],
            body: "# 单元测试\n\n正文".into(),
            recipe: Some(json!({"engine": "video", "mode": "t2va", "seed": 42})),
        };
        let created = create_skill_in(&root, payload.clone()).unwrap();
        assert_eq!(created.source, "user");
        assert!(created.has_recipe);
        assert_eq!(created.recipe.as_ref().unwrap()["seed"], 42);
        let listed = list_skills_in(&root);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "unit-demo");
        assert!(create_skill_in(&root, payload.clone()).is_err(), "重复 ID 必须拒绝");
        let dest = root.join("unit-demo.skill.json");
        export_skill_bundle(&root, "unit-demo", dest.to_str().unwrap()).unwrap();
        assert!(dest.is_file());
        let imported = import_file_to(&root, dest.to_str().unwrap()).unwrap();
        assert_eq!(imported.id, "unit-demo-2");
        assert_eq!(imported.title, "单元测试技能");
        assert_eq!(imported.recipe.as_ref().unwrap()["mode"], "t2va");
        delete_skill_in(&root, "unit-demo").unwrap();
        assert!(!root.join("unit-demo").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn builtin_ensure_does_not_overwrite_user_edits() {
        let root = std::env::temp_dir().join(format!("h3-skills-builtin-{}", uuid::Uuid::new_v4()));
        let created = ensure_builtin_in(&root);
        assert_eq!(created, 5);
        let edited = root.join("h3-t2va-cinematic").join("SKILL.md");
        fs::write(&edited, "---\nname: h3-t2va-cinematic\n---\n\n自定义内容").unwrap();
        assert_eq!(ensure_builtin_in(&root), 0);
        assert!(fs::read_to_string(&edited).unwrap().contains("自定义内容"));
        let list = list_skills_in(&root);
        assert_eq!(list.len(), 5);
        assert!(list.iter().all(|s| s.source == "builtin"));
        assert!(delete_skill_in(&root, "h3-t2va-cinematic").is_err(), "内置示例不可删除");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn url_normalization_rules() {
        assert_eq!(
            normalize_skill_url("https://github.com/owner/repo").unwrap(),
            "https://github.com/owner/repo/archive/HEAD.zip"
        );
        assert_eq!(
            normalize_skill_url("github.com/owner/repo.git").unwrap(),
            "https://github.com/owner/repo/archive/HEAD.zip"
        );
        assert_eq!(
            normalize_skill_url("https://github.com/owner/repo/blob/main/skills/a/SKILL.md").unwrap(),
            "https://raw.githubusercontent.com/owner/repo/main/skills/a/SKILL.md"
        );
        assert_eq!(
            normalize_skill_url("https://example.com/skill.zip?x=1").unwrap(),
            "https://example.com/skill.zip?x=1"
        );
        assert!(normalize_skill_url("").is_err());
        assert!(normalize_skill_url("file:///C:/x").is_err());
        assert!(normalize_skill_url("ftp://example.com/a.zip").is_err());
    }

    fn make_test_zip(path: &Path, entries: &[(&str, &[u8])]) {
        use std::io::{Cursor, Write};
        let cursor = Cursor::new(Vec::new());
        let mut zw = zip::ZipWriter::new(cursor);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        let cursor = zw.finish().unwrap();
        fs::write(path, cursor.into_inner()).unwrap();
    }

    #[test]
    fn zip_import_multiple_skills_and_recipe() {
        let base = std::env::temp_dir().join(format!("h3-skills-zip-{}", uuid::Uuid::new_v4()));
        let root = base.join("skills-root");
        fs::create_dir_all(&base).unwrap();
        let zpath = base.join("pack.zip");
        let md_a = "---\nname: alpha-skill\ntitle: Alpha 技能\ndescription: 第一\n---\n\n# Alpha 正文";
        let md_b = "---\nname: beta\ntitle: Beta 技能\ndescription: 第二\nversion: 2.0.0\n---\n\n# Beta 正文";
        let recipe = r#"{"engine":"image","mode":"t2i","seed":7}"#;
        make_test_zip(
            &zpath,
            &[
                ("__MACOSX/._alpha", b"junk"),
                ("repo-main/README.md", b"readme"),
                ("repo-main/skills/alpha/SKILL.md", md_a.as_bytes()),
                ("repo-main/skills/alpha/assets/note.txt", b"asset"),
                ("repo-main/skills/beta/SKILL.md", md_b.as_bytes()),
                ("repo-main/skills/beta/skill.json", recipe.as_bytes()),
                ("repo-main/skills/beta/examples/inner/SKILL.md", b"---\nname: inner\n---\n"),
            ],
        );
        let res = import_zip_to(zpath.to_str().unwrap(), &root).unwrap();
        assert_eq!(res.imported, vec!["alpha-skill".to_string(), "beta".to_string()]);
        assert!(res.skipped.is_empty(), "{:?}", res.skipped);
        let a = read_skill_dir(&root.join("alpha-skill"), "user").unwrap();
        assert_eq!(a.title, "Alpha 技能");
        assert!(a.body.contains("# Alpha 正文"));
        assert!(root.join("alpha-skill/assets/note.txt").is_file());
        let b = read_skill_dir(&root.join("beta"), "user").unwrap();
        assert!(b.has_recipe);
        assert_eq!(b.recipe.as_ref().unwrap()["seed"], 7);
        assert_eq!(b.version, "2.0.0");
        assert!(!root.join("inner").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn zip_import_root_skill_and_markdown_and_errors() {
        let base = std::env::temp_dir().join(format!("h3-skills-zip2-{}", uuid::Uuid::new_v4()));
        let root = base.join("skills-root");
        fs::create_dir_all(&base).unwrap();
        let z1 = base.join("single.zip");
        make_test_zip(
            &z1,
            &[
                ("SKILL.md", b"---\nname: poster\nid: poster\ntitle: \xe6\xb5\xb7\xe6\x8a\xa5\n---\n\n# body"),
                ("scripts/run.py", b"print(1)"),
            ],
        );
        let res = import_zip_to(z1.to_str().unwrap(), &root).unwrap();
        assert_eq!(res.imported, vec!["poster".to_string()]);
        assert!(root.join("poster/scripts/run.py").is_file());
        let res2 = import_zip_to(z1.to_str().unwrap(), &root).unwrap();
        assert_eq!(res2.imported, vec!["poster-2".to_string()]);
        let id = install_markdown_to("---\nname: from-link\ndescription: x\n---\n\n# Link", &root).unwrap();
        assert_eq!(id, "from-link");
        assert!(root.join("from-link/SKILL.md").is_file());
        let id2 = install_markdown_to("# Just markdown\nbody", &root).unwrap();
        assert!(valid_skill_id(&id2));
        assert!(read_skill_dir(&root.join(&id2), "user").is_some());
        let z2 = base.join("empty.zip");
        make_test_zip(&z2, &[("readme.txt", b"no skill here")]);
        let err = import_zip_to(z2.to_str().unwrap(), &root).unwrap_err();
        assert!(err.contains("没有找到技能"), "{}", err);
        let z3 = base.join("bad.zip");
        fs::write(&z3, b"not a zip").unwrap();
        assert!(import_zip_to(z3.to_str().unwrap(), &root).is_err());
        let _ = fs::remove_dir_all(&base);
    }
}
