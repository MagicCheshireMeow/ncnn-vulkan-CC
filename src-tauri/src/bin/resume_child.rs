

use std::io::Write;
use std::path::PathBuf;

use futures_util::StreamExt;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!("usage: resume_child <url> <final> <size> <sha> [limit]");
        std::process::exit(2);
    }
    let url = &args[1];
    let final_path = PathBuf::from(&args[2]);
    let expected_size: u64 = args[3].parse().expect("size");
    let expected_sha = &args[4];
    let limit: u64 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(u64::MAX);

    let part = {
        let mut os = final_path.as_os_str().to_os_string();
        os.push(".part");
        PathBuf::from(os)
    };
    let start = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    rt.block_on(async move {
        let client = reqwest::Client::new();
        let mut request = client.get(url.as_str());
        if start > 0 {
            request = request.header("Range", format!("bytes={}-", start));
        }
        let response = request.send().await.expect("request failed");
        let status = response.status().as_u16();
        assert!(status < 400, "HTTP {}", status);

        let append = start > 0 && part.exists();
        let mut file = if append {
            std::fs::OpenOptions::new().append(true).open(&part).expect("open part")
        } else {
            std::fs::File::create(&part).expect("create part")
        };
        let mut stream = response.bytes_stream();
        let mut written: u64 = 0;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.expect("chunk");
            file.write_all(&chunk).expect("write");
            written += chunk.len() as u64;
            if start + written >= limit {

                file.flush().expect("flush");
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            }
        }
        file.flush().expect("flush");
        drop(file);

        let actual = std::fs::metadata(&part).expect("meta").len();
        assert_eq!(actual, expected_size, "size mismatch {} != {}", actual, expected_size);

        std::fs::rename(&part, &final_path).expect("rename");

        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        let mut f = std::fs::File::open(&final_path).expect("open final");
        let mut buf = vec![0u8; 1024 * 1024];
        loop {
            let n = std::io::Read::read(&mut f, &mut buf).expect("read");
            if n == 0 { break; }
            hasher.update(&buf[..n]);
        }
        let hash = format!("{:x}", hasher.finalize());
        assert_eq!(hash.as_str(), expected_sha.as_str(), "sha mismatch");
        println!("D16_CHILD_OK {}", hash);
    });
}
