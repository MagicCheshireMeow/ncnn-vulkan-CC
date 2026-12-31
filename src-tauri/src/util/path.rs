

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};


#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathError {

    Empty,

    ParentTraversal,

    AbsolutePath,

    EmptyRoot,
}

impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            PathError::Empty => "路径为空",
            PathError::ParentTraversal => "拒绝包含 .. 的路径",
            PathError::AbsolutePath => "拒绝绝对路径",
            PathError::EmptyRoot => "根目录为空",
        };
        f.write_str(text)
    }
}

impl std::error::Error for PathError {}


pub fn safe_join(
    root: impl AsRef<Path>,
    relative: impl AsRef<Path>,
) -> Result<PathBuf, PathError> {
    let root_ref = root.as_ref();
    if root_ref.as_os_str().is_empty() {
        return Err(PathError::EmptyRoot);
    }
    let relative_ref = relative.as_ref();
    if relative_ref.as_os_str().is_empty() {
        return Err(PathError::Empty);
    }
    for component in relative_ref.components() {
        match component {
            Component::ParentDir => return Err(PathError::ParentTraversal),
            Component::RootDir | Component::Prefix(_) => return Err(PathError::AbsolutePath),
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    Ok(root_ref.join(relative_ref))
}


pub fn is_safe_relative(relative: impl AsRef<Path>) -> bool {
    let path = relative.as_ref();
    !path.as_os_str().is_empty()
        && path.components().all(|component| {
            matches!(component, Component::CurDir | Component::Normal(_))
        })
}


pub fn expand_vars(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {

        if chars[i] == '$' && i + 1 < chars.len() && chars[i + 1] == '{' {
            if let Some(end) = chars[i + 2..].iter().position(|c| *c == '}') {
                let name: String = chars[i + 2..i + 2 + end].iter().collect();
                let value = std::env::var(&name).unwrap_or_default();
                if value.is_empty() {
                    out.push_str(&format!("${{{}}}", name));
                } else {
                    out.push_str(&value);
                }
                i = i + 2 + end + 1;
                continue;
            }
        }

        if chars[i] == '$' {
            let mut end = i + 1;
            while end < chars.len()
                && (chars[end].is_ascii_alphanumeric() || chars[end] == '_')
            {
                end += 1;
            }
            if end > i + 1 {
                let name: String = chars[i + 1..end].iter().collect();
                let value = std::env::var(&name).unwrap_or_default();
                if value.is_empty() {
                    out.push_str(&format!("${}", name));
                } else {
                    out.push_str(&value);
                }
                i = end;
                continue;
            }
        }

        if chars[i] == '%' {
            if let Some(end) = chars[i + 1..].iter().position(|c| *c == '%') {
                let name: String = chars[i + 1..i + 1 + end].iter().collect();
                if !name.is_empty() {
                    let value = std::env::var(&name).unwrap_or_default();
                    if value.is_empty() {
                        out.push_str(&format!("%{}%", name));
                    } else {
                        out.push_str(&value);
                    }
                    i = i + 1 + end + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}


pub fn expand_user(text: &str) -> String {
    if text == "~" || text.starts_with("~/") || text.starts_with("~\\") {
        if let Some(home) = home_dir() {
            return format!("{}{}", home, &text[1..]);
        }
    }
    text.to_string()
}


pub fn home_dir() -> Option<String> {
    std::env::var("USERPROFILE")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOME").ok().filter(|s| !s.is_empty()))
}


pub fn normalize_path(raw: &str) -> PathBuf {
    let text = raw.trim();
    if text.is_empty() {
        return PathBuf::new();
    }
    let expanded = expand_user(&expand_vars(text));
    let path = PathBuf::from(expanded);
    lexical_absolute(&path)
}


pub fn lexical_absolute(path: &Path) -> PathBuf {
    let base = if path.is_absolute() {
        PathBuf::new()
    } else {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    };
    let mut result = base;
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => result.push(prefix.as_os_str()),
            Component::RootDir => result.push(MAIN_SEPARATOR_STR),
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            Component::Normal(part) => result.push(part),
        }
    }
    result
}


pub fn free_space(path: &Path) -> u64 {
    let mut candidate = lexical_absolute(path);
    loop {
        if candidate.exists() {
            #[cfg(windows)]
            {
                use std::os::windows::ffi::OsStrExt;
                use windows::core::PCWSTR;
                use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

                let wide: Vec<u16> = candidate
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let mut available: u64 = 0;
                let ok = unsafe {
                    GetDiskFreeSpaceExW(
                        PCWSTR::from_raw(wide.as_ptr()),
                        Some(&mut available),
                        None,
                        None,
                    )
                }
                .is_ok();
                return if ok { available } else { 0 };
            }
            #[cfg(not(windows))]
            {
                return df_free(&candidate);
            }
        }
        if !candidate.pop() {
            return 0;
        }
    }
}


const FREE_SPACE_TTL: Duration = Duration::from_millis(750);


static FREE_SPACE_CACHE: OnceLock<Mutex<HashMap<PathBuf, (Instant, u64)>>> = OnceLock::new();


fn free_space_cache() -> &'static Mutex<HashMap<PathBuf, (Instant, u64)>> {
    FREE_SPACE_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}


pub fn free_space_cached(path: &Path) -> u64 {
    let key = lexical_absolute(path);
    let now = Instant::now();

    {
        let cache = free_space_cache().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((sampled_at, bytes)) = cache.get(&key) {
            if now.duration_since(*sampled_at) < FREE_SPACE_TTL {
                return *bytes;
            }
        }
    }

    let bytes = free_space(path);
    let mut cache = free_space_cache().lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    let entry = cache.entry(key).or_insert((now, bytes));
    if now.duration_since(entry.0) >= FREE_SPACE_TTL {
        *entry = (now, bytes);
    }
    bytes
}


pub fn invalidate_free_space_cache() {
    let mut cache = free_space_cache().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.clear();
}


#[cfg(not(windows))]
fn df_free(path: &Path) -> u64 {
    use std::process::Command;
    match Command::new("df").arg("-Pk").arg(path).output() {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout);
            text.lines()
                .nth(1)
                .and_then(|line| line.split_whitespace().nth(3))
                .and_then(|field| field.parse::<u64>().ok())
                .map(|kb| kb.saturating_mul(1024))
                .unwrap_or(0)
        }
        _ => 0,
    }
}

#[cfg(windows)]
const MAIN_SEPARATOR_STR: &str = "\\";
#[cfg(not(windows))]
const MAIN_SEPARATOR_STR: &str = "/";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_join_accepts_normal_relative_paths() {
        assert_eq!(
            safe_join("models/h3", "vae/decoder.ncnn.bin").unwrap(),
            PathBuf::from("models/h3/vae/decoder.ncnn.bin")
        );
        assert_eq!(
            safe_join("root", "./a/b").unwrap(),
            PathBuf::from("root/./a/b")
        );
        assert!(is_safe_relative("a/b/c"));
    }

    #[test]
    fn safe_join_rejects_parent_traversal() {
        for bad in ["../secret", "a/../../secret", "..", "a/../..", "..\\evil"] {
            let got = safe_join("root", bad);
            assert_eq!(got, Err(PathError::ParentTraversal), "必须拒绝: {}", bad);
            assert!(!is_safe_relative(bad));
        }
    }

    #[test]
    fn safe_join_rejects_absolute_paths() {
        for bad in ["/etc/passwd", "C:\\Windows\\system32", "\\\\server\\share\\x"] {
            let got = safe_join("root", bad);
            assert_eq!(got, Err(PathError::AbsolutePath), "必须拒绝: {}", bad);
            assert!(!is_safe_relative(bad));
        }
    }

    #[test]
    fn safe_join_rejects_empty() {
        assert_eq!(safe_join("root", ""), Err(PathError::Empty));
        assert_eq!(safe_join("", "a.bin"), Err(PathError::EmptyRoot));
        assert!(!is_safe_relative(""));
    }

    #[test]
    fn safe_join_accepts_spaces_and_chinese() {
        let p = safe_join("模型 目录", "我的 模型.bin").unwrap();
        assert_eq!(p, PathBuf::from("模型 目录/我的 模型.bin"));
    }

    #[test]
    fn expand_vars_and_user() {
        std::env::set_var("H3_TEST_PATH_VAR", "expanded");
        assert_eq!(expand_vars("%H3_TEST_PATH_VAR%/sub"), "expanded/sub");
        assert_eq!(expand_vars("$H3_TEST_PATH_VAR/x"), "expanded/x");
        assert_eq!(expand_vars("${H3_TEST_PATH_VAR}/x"), "expanded/x");
        assert_eq!(expand_vars("%H3_UNDEFINED_XYZ%/x"), "%H3_UNDEFINED_XYZ%/x");
        std::env::remove_var("H3_TEST_PATH_VAR");

        if let Some(home) = home_dir() {
            assert_eq!(expand_user("~/models"), format!("{}/models", home));
            assert_eq!(expand_user("C:\\abs"), "C:\\abs");
        }
    }

    #[test]
    fn normalize_path_handles_empty_and_absolute() {
        assert_eq!(normalize_path(""), PathBuf::new());
        assert_eq!(normalize_path("   "), PathBuf::new());
        let abs = normalize_path("C:\\tools\\h3");
        assert!(abs.is_absolute());
    }


    #[test]
    fn p0_free_space_returns_positive_bytes() {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let real = free_space(&exe_dir);
        crate::diagnostics::log(format!("p0:freeBytes:unit_test bytes={} path={}", real, exe_dir.display()));
        assert!(real > 0, "真实磁盘可用空间必须 > 0，实际 {}", real);
        let missing = exe_dir.join("models/not-created-yet/sub");
        let resolved = free_space(&missing);

        assert!(resolved > 0, "不存在的深层路径必须回落到已存在祖先");
        assert!(
            resolved.abs_diff(real) < 1024 * 1024 * 1024,
            "同一磁盘两次读数差异过大：{} vs {}",
            resolved,
            real
        );
    }


    #[test]
    fn free_space_cache_hits_and_invalidates() {
        let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        invalidate_free_space_cache();
        let first = free_space_cached(&dir);
        assert!(first > 0, "真实磁盘可用空间必须 > 0");

        let second = free_space_cached(&dir);
        assert_eq!(first, second, "TTL 内缓存值必须稳定");

        invalidate_free_space_cache();
        let third = free_space_cached(&dir);
        assert!(third > 0, "失效后必须重新采样");
    }


    #[test]
    #[ignore = "性能取证，手动执行"]
    fn bench_free_space_cache() {
        let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let n: u128 = 200;
        let mut acc = 0u64;

        invalidate_free_space_cache();
        let t0 = Instant::now();
        for _ in 0..n {
            acc = acc.wrapping_add(free_space(&dir));
        }
        let raw_ns = t0.elapsed().as_nanos();

        invalidate_free_space_cache();
        let t1 = Instant::now();
        for _ in 0..n {
            acc = acc.wrapping_add(free_space_cached(&dir));
        }
        let cached_ns = t1.elapsed().as_nanos();

        println!(
            "[BENCH-B2] free_space x{}: {} ns ({} ns/次)",
            n, raw_ns, raw_ns / n
        );
        println!(
            "[BENCH-B2] free_space_cached x{}: {} ns ({} ns/次)",
            n, cached_ns, cached_ns / n
        );
        assert!(acc > 0);
    }
}
