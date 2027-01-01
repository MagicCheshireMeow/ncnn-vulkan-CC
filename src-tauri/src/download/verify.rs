

use std::fs::File;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::net::client::NetError;

use super::state::VerifyState;


pub const VERIFY_PROGRESS_INTERVAL: u64 = 64 * 1024 * 1024;

const HASH_CHUNK: usize = 1024 * 1024;


pub type VerifyProgressFn = dyn Fn(u64) + Send + Sync;


pub fn check_size(path: &Path, expected_size: u64) -> Result<u64, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("读取文件大小失败: {}", e))?;
    let actual = meta.len();
    if expected_size > 0 && actual != expected_size {
        return Err(format!("文件大小不符：期望 {}，实际 {}", expected_size, actual));
    }
    Ok(actual)
}


pub fn atomic_commit(part: &Path, final_path: &Path) -> Result<bool, String> {
    if let Some(parent) = final_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    match std::fs::rename(part, final_path) {
        Ok(()) => Ok(false),
        Err(rename_err) => {

            let tmp = final_path.with_extension("tmp");
            std::fs::copy(part, &tmp).map_err(|e| format!("跨卷复制失败: {}", e))?;
            match std::fs::rename(&tmp, final_path) {
                Ok(()) => {

                    let _ = std::fs::remove_file(part);
                    Ok(true)
                }
                Err(e) => {
                    let _ = rename_err;
                    Err(format!("跨卷 rename 失败: {}", e))
                }
            }
        }
    }
}


pub fn sha256_stream(
    path: &Path,
    progress: Option<&VerifyProgressFn>,
) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("打开文件失败: {}", e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; HASH_CHUNK];
    let mut total = 0u64;
    let mut next_report = VERIFY_PROGRESS_INTERVAL;
    loop {
        let n = file.read(&mut buffer).map_err(|e| format!("读取文件失败: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        total += n as u64;
        if total >= next_report {
            if let Some(cb) = progress {
                cb(total);
            }

            while next_report <= total {
                next_report = next_report.saturating_add(VERIFY_PROGRESS_INTERVAL);
            }
        }
    }
    Ok(format!("{:x}", hasher.finalize()))
}


pub fn normalize_sha(raw: &str) -> String {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix("0x").unwrap_or(trimmed);
    hex.to_ascii_lowercase()
}


pub fn mismatch_error(expected: &str, actual: &str) -> String {
    let e: String = normalize_sha(expected).chars().take(8).collect();
    let a: String = normalize_sha(actual).chars().take(8).collect();
    format!("Sha256 校验不符：期望 {}，实际 {}", e, a)
}


pub fn cleanup_failed(final_path: &Path, part: &Path) {
    // 校验在落最终文件之前完成：失败时只清理临时文件，绝不动可能已存在的旧最终文件。
    let _ = std::fs::remove_file(part);
    let _ = std::fs::remove_file(final_path.with_extension("tmp"));
}


pub fn finalize_download(
    part: &Path,
    final_path: &Path,
    expected_size: u64,
    expected_sha: Option<&str>,
    verify_enabled: bool,
    progress: Option<&VerifyProgressFn>,
) -> Result<(VerifyState, bool), String> {

    check_size(part, expected_size)?;

    let sha = match expected_sha {
        Some(s) if !s.trim().is_empty() && verify_enabled => {
            let actual = sha256_stream(part, progress)?;
            if normalize_sha(s) != actual {
                return Err(mismatch_error(s, &actual));
            }
            VerifyState::Ok
        }
        _ => VerifyState::Skipped,
    };

    let cross_volume = atomic_commit(part, final_path)?;
    Ok((sha, cross_volume))
}


pub fn pending_file_value(path: &Path) -> serde_json::Value {
    serde_json::Value::String(path.to_string_lossy().into_owned())
}


pub fn to_net_error(message: impl Into<String>) -> NetError {
    NetError::new(message)
}


#[cfg(test)]
pub fn write_temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("h3-verify-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let mut f = File::create(&path).unwrap();
    f.write_all(bytes).unwrap();
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn d01_fresh_download_sha_ok_and_atomic_commit() {
        let part = write_temp("a.bin.part", b"hello world");
        let final_path = part.with_extension("bin");
        let expected = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";
        let (state, cross) = finalize_download(
            &part, &final_path, 11, Some(expected), true, None,
        ).unwrap();
        assert_eq!(state, VerifyState::Ok);
        assert!(!cross);
        assert!(!part.exists());
        assert_eq!(std::fs::read(&final_path).unwrap(), b"hello world");
    }

    #[test]
    fn d08_sha_mismatch_error_has_first_eight() {
        let err = mismatch_error("0123456789abcdef", "fedcba9876543210");
        assert!(err.contains("01234567"));
        assert!(err.contains("fedcba98"));
    }

    #[test]
    fn d09_no_sha_is_skipped_not_failed() {
        let part = write_temp("b.bin.part", b"abc");
        let final_path = part.with_extension("bin");
        let (state, _) = finalize_download(&part, &final_path, 3, None, true, None).unwrap();
        assert_eq!(state, VerifyState::Skipped);
        assert!(final_path.exists());
    }

    #[test]
    fn d10_size_mismatch_never_hashes() {
        let part = write_temp("c.bin.part", b"abc");
        let final_path = part.with_extension("bin");
        let err = finalize_download(&part, &final_path, 99, Some("00"), true, None).unwrap_err();
        assert!(err.contains("文件大小不符"));
        assert!(!final_path.exists());
    }

    #[test]
    fn d17_streaming_hash_constant_memory_progress() {

        let data = vec![0xABu8; 8 * 1024 * 1024];
        let path = write_temp("big.bin", &data);
        let counter = std::sync::Arc::new(AtomicU64::new(0));
        let c = counter.clone();
        let hash = sha256_stream(&path, Some(&move |n| { c.store(n, Ordering::SeqCst); })).unwrap();
        assert_eq!(hash.len(), 64);
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn d_sha256_vector() {
        let path = write_temp("vec.bin", b"abc");
        assert_eq!(
            sha256_stream(&path, None).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn d_failed_verify_preserves_existing_final() {
        let part = write_temp("bad.bin.part", b"corrupt-data");
        let final_path = part.with_extension("bin");
        std::fs::write(&final_path, b"original-good").unwrap();
        let expected = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";
        let err = finalize_download(&part, &final_path, 12, Some(expected), true, None)
            .unwrap_err();
        assert!(err.contains("Sha256 校验不符"), "{}", err);
        assert_eq!(std::fs::read(&final_path).unwrap(), b"original-good",
            "校验失败绝不能覆盖或删除原有最终文件");
        cleanup_failed(&final_path, &part);
        assert_eq!(std::fs::read(&final_path).unwrap(), b"original-good");
        assert!(!part.exists());
    }


    #[test]
    fn d_normalize_sha_handles_0x_and_case() {
        assert_eq!(normalize_sha("0xABCDEF"), "abcdef");
        assert_eq!(normalize_sha("  AbCd  "), "abcd");
    }
}
