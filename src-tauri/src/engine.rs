

use std::path::Path;
use std::str::FromStr;

use crate::util::text;


#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Engine {

    Video,

    Image,
}


#[derive(Debug, Clone, Copy)]
pub struct EngineSpec {

    pub exe: &'static str,

    pub release_api: &'static str,

    pub release_page: &'static str,

    pub zip: &'static str,

    pub dir: &'static str,

    pub tag_re: &'static str,

    pub hf_repo: &'static str,

    pub ms_repo: &'static str,

    pub tree_prefix: &'static str,

    pub model_root: &'static str,

    pub groups: &'static [&'static str],
}


static VIDEO_SPEC: EngineSpec = EngineSpec {
    exe: "h3-ncnn-vulkan.exe",
    release_api: "https://api.github.com/repos/nihui/h3-ncnn-vulkan/releases/latest",
    release_page: "https://github.com/nihui/h3-ncnn-vulkan/releases/tag/%s",
    zip: "h3-ncnn-vulkan-{tag}-windows.zip",
    dir: "h3-ncnn-vulkan-{tag}-windows",
    tag_re: r"h3-ncnn-vulkan-(\d{8})-windows",
    hf_repo: "nihui-szyl/h3-ncnn",
    ms_repo: "nihuisyzl/h3-ncnn",
    tree_prefix: "h3/",
    model_root: "models/h3",
    groups: &["t2va", "fl2va", "ref2va", "video_ref"],
};

static IMAGE_SPEC: EngineSpec = EngineSpec {
    exe: "h3image-ncnn-vulkan.exe",
    release_api: "https://api.github.com/repos/nihui/h3image-ncnn-vulkan/releases/latest",
    release_page: "https://github.com/nihui/h3image-ncnn-vulkan/releases/tag/%s",
    zip: "h3image-ncnn-vulkan-{tag}-windows.zip",
    dir: "h3image-ncnn-vulkan-{tag}-windows",
    tag_re: r"h3image-ncnn-vulkan-(\d{8})-windows",
    hf_repo: "nihui-szyl/h3-image-ncnn",
    ms_repo: "nihuisyzl/h3-image-ncnn",
    tree_prefix: "h3image/",
    model_root: "models/h3image",
    groups: &["base", "online_conditioning"],
};

impl EngineSpec {


    pub fn release_repo(&self) -> &'static str {
        self.release_api
            .strip_prefix("https://api.github.com/repos/")
            .and_then(|rest| rest.split("/releases").next())
            .filter(|repo| repo.contains('/'))
            .unwrap_or("nihui/h3-ncnn-vulkan")
    }
}


pub const ENGINE_ORDER: [Engine; 2] = [Engine::Video, Engine::Image];


pub const ENGINE_LABELS: [(&str, &str); 2] = [
    ("video", "MiniMax H3 Video"),
    ("image", "MiniMax H3 Image"),
];

impl Engine {

    pub const fn key(self) -> &'static str {
        match self {
            Engine::Video => "video",
            Engine::Image => "image",
        }
    }


    pub fn from_key(raw: &str) -> Self {
        match raw {
            "image" => Engine::Image,
            _ => Engine::Video,
        }
    }


    pub const fn label(self) -> &'static str {
        match self {
            Engine::Video => "MiniMax H3 Video",
            Engine::Image => "MiniMax H3 Image",
        }
    }


    pub const fn spec(self) -> &'static EngineSpec {
        match self {
            Engine::Video => &VIDEO_SPEC,
            Engine::Image => &IMAGE_SPEC,
        }
    }


    pub fn zip_name(self, tag: &str) -> String {
        self.spec().zip.replace("{tag}", tag)
    }


    pub fn dir_name(self, tag: &str) -> String {
        self.spec().dir.replace("{tag}", tag)
    }


    fn tag_affixes(self) -> (&'static str, &'static str) {
        self.spec()
            .dir
            .split_once("{tag}")
            .unwrap_or(("", ""))
    }


    pub fn parse_tag(self, text: &str) -> Option<String> {
        let chars: Vec<char> = text.chars().collect();
        let (prefix, suffix) = self.tag_affixes();
        let needed = prefix.len() + 8 + suffix.len();
        if chars.len() < needed {
            return None;
        }
        let last = chars.len() - needed;
        for position in 0..=last {
            if !text::starts_with_ascii_ci(&chars, position, prefix) {
                continue;
            }
            if let Some((tag, after)) = text::py_exact_digits(&chars, position + prefix.len(), 8) {
                if text::starts_with_ascii_ci(&chars, after, suffix) {
                    return Some(tag);
                }
            }
        }
        None
    }


    pub fn tag_fullmatch(self, text: &str) -> Option<String> {
        let chars: Vec<char> = text.chars().collect();
        let (prefix, suffix) = self.tag_affixes();
        if chars.len() != prefix.len() + 8 + suffix.len()
            || !text::starts_with_ascii_ci(&chars, 0, prefix)
            || !text::starts_with_ascii_ci(&chars, prefix.len() + 8, suffix)
        {
            return None;
        }
        text::py_exact_digits(&chars, prefix.len(), 8).map(|(tag, _)| tag)
    }
}


impl FromStr for Engine {
    type Err = std::convert::Infallible;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Ok(match raw {
            "image" => Engine::Image,
            _ => Engine::Video,
        })
    }
}

impl std::fmt::Display for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.key())
    }
}


pub fn engine_key(raw: &str) -> &'static str {
    Engine::from_str(raw).map_or("video", Engine::key)
}


pub fn engine_from_exe(path: &Path) -> Engine {
    match path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_lowercase)
        .as_deref()
    {
        Some("h3image-ncnn-vulkan.exe") => Engine::Image,
        _ => Engine::Video,
    }
}


pub fn engine_parse_tag(key: &str, text: &str) -> Option<String> {
    Engine::from_str(key).unwrap_or(Engine::Video).parse_tag(text)
}


pub fn spec_for_key(key: &str) -> &'static EngineSpec {
    Engine::from_str(key).map_or(Engine::Video, |engine| engine).spec()
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn engine_from_exe_matches_pick_cli_convention() {
        assert_eq!(engine_from_exe(Path::new(r"C:\x\h3-ncnn-vulkan.exe")), Engine::Video);
        assert_eq!(engine_from_exe(Path::new(r"C:\x\h3image-ncnn-vulkan.exe")), Engine::Image);
        assert_eq!(engine_from_exe(Path::new(r"C:\x\unknown.exe")), Engine::Video);

        assert_eq!(engine_from_exe(Path::new(r"C:\x\H3IMAGE-NCNN-VULKAN.EXE")), Engine::Image);
    }

    #[test]
    fn magi_is_not_an_active_engine() {
        assert_eq!(ENGINE_ORDER.len(), 2);
        assert_eq!(engine_key("magi"), "video");
        assert_eq!(Engine::from_key("magi"), Engine::Video);
        assert_eq!(engine_from_exe(Path::new(r"C:\x\magi2-ncnn-vulkan.exe")), Engine::Video);
    }


    #[test]
    fn p0_release_repo_derived_from_spec() {
        assert_eq!(Engine::Video.spec().release_repo(), "nihui/h3-ncnn-vulkan");
        assert_eq!(Engine::Image.spec().release_repo(), "nihui/h3image-ncnn-vulkan");
    }

    #[test]
    fn video_spec_matches_python_verbatim() {
        let s = Engine::Video.spec();
        assert_eq!(s.exe, "h3-ncnn-vulkan.exe");
        assert_eq!(s.release_api, "https://api.github.com/repos/nihui/h3-ncnn-vulkan/releases/latest");
        assert_eq!(s.release_page, "https://github.com/nihui/h3-ncnn-vulkan/releases/tag/%s");
        assert_eq!(s.zip, "h3-ncnn-vulkan-{tag}-windows.zip");
        assert_eq!(s.dir, "h3-ncnn-vulkan-{tag}-windows");
        assert_eq!(s.tag_re, r"h3-ncnn-vulkan-(\d{8})-windows");
        assert_eq!(s.hf_repo, "nihui-szyl/h3-ncnn");
        assert_eq!(s.ms_repo, "nihuisyzl/h3-ncnn");
        assert_eq!(s.tree_prefix, "h3/");
        assert_eq!(s.model_root, "models/h3");
        assert_eq!(s.groups, &["t2va", "fl2va", "ref2va", "video_ref"]);
    }


    #[test]
    fn image_spec_matches_python_verbatim() {
        let s = Engine::Image.spec();
        assert_eq!(s.exe, "h3image-ncnn-vulkan.exe");
        assert_eq!(s.release_api, "https://api.github.com/repos/nihui/h3image-ncnn-vulkan/releases/latest");
        assert_eq!(s.release_page, "https://github.com/nihui/h3image-ncnn-vulkan/releases/tag/%s");
        assert_eq!(s.zip, "h3image-ncnn-vulkan-{tag}-windows.zip");
        assert_eq!(s.dir, "h3image-ncnn-vulkan-{tag}-windows");
        assert_eq!(s.tag_re, r"h3image-ncnn-vulkan-(\d{8})-windows");
        assert_eq!(s.hf_repo, "nihui-szyl/h3-image-ncnn");
        assert_eq!(s.ms_repo, "nihuisyzl/h3-image-ncnn");
        assert_eq!(s.tree_prefix, "h3image/");
        assert_eq!(s.model_root, "models/h3image");
        assert_eq!(s.groups, &["base", "online_conditioning"]);
    }

    #[test]
    fn engine_order_and_labels_match_python() {
        assert_eq!(ENGINE_ORDER, [Engine::Video, Engine::Image]);
        assert_eq!(
            ENGINE_LABELS,
            [
                ("video", "MiniMax H3 Video"),
                ("image", "MiniMax H3 Image"),
            ]
        );
        for engine in ENGINE_ORDER {
            let (key, label) = ENGINE_LABELS
                .iter()
                .find(|(k, _)| *k == engine.key())
                .expect("每个引擎都必须有标签");
            assert_eq!(engine.label(), *label);
            assert_eq!(engine.key(), *key);
        }
    }

    #[test]
    fn engine_key_falls_back_to_video() {
        assert_eq!(engine_key("video"), "video");
        assert_eq!(engine_key("image"), "image");
        assert_eq!(engine_key("magi"), "video");

        for bad in ["", "VIDEO", "bogus", "h3", "magi2", " video "] {
            assert_eq!(engine_key(bad), "video", "非法值 {:?} 必须回退 video", bad);
        }
        assert_eq!(Engine::from_str("bogus").unwrap(), Engine::Video);
        assert_eq!(spec_for_key("bogus").tree_prefix, "h3/");
    }

    #[test]
    fn tag_scan_is_case_insensitive_and_captures_tag() {
        assert_eq!(
            Engine::Video.parse_tag("h3-ncnn-vulkan-20261127-windows.zip"),
            Some("20261127".to_string())
        );
        assert_eq!(
            Engine::Video.parse_tag("H3-NCNN-VULKAN-20261118-WINDOWS.ZIP"),
            Some("20261118".to_string())
        );
        assert_eq!(
            Engine::Image.parse_tag("h3image-ncnn-vulkan-20261118-windows.zip"),
            Some("20261118".to_string())
        );
        assert_eq!(Engine::Video.parse_tag("no-tag-here"), None);
        assert_eq!(
            engine_parse_tag("image", "H3IMAGE-NCNN-VULKAN-20261118-WINDOWS"),
            Some("20261118".to_string())
        );
    }


    #[test]
    fn v359_tag_scan_matches_python_search_semantics() {

        assert_eq!(
            Engine::Video.parse_tag("prefix_h3-ncnn-vulkan-20261127-windows_suffix"),
            Some("20261127".to_string())
        );

        assert_eq!(Engine::Video.parse_tag("h3-ncnn-vulkan-2026112-windows"), None);
        assert_eq!(Engine::Video.parse_tag("h3-ncnn-vulkan-202611270-windows"), None);

        assert_eq!(
            Engine::Video.parse_tag("h3-ncnn-vulkan-20261127-windowsX"),
            Some("20261127".to_string())
        );
        assert_eq!(
            Engine::Video.parse_tag("H3-NCNN-VULKAN-20261127-WINDOWS"),
            Some("20261127".to_string())
        );

        assert_eq!(
            Engine::Video.parse_tag("h3-ncnn-vulkan-２０２６１１２７-windows"),
            Some("20261127".to_string())
        );

        assert_eq!(
            Engine::Image.parse_tag("h3-ncnn-vulkan-20261127-windows"),
            None
        );
        assert_eq!(
            Engine::Image.parse_tag("h3image-ncnn-vulkan-20261118-windows"),
            Some("20261118".to_string())
        );
    }


    #[test]
    fn v359_tag_fullmatch_rejects_partial() {
        assert_eq!(
            Engine::Video.tag_fullmatch("h3-ncnn-vulkan-20261127-windows"),
            Some("20261127".to_string())
        );
        assert_eq!(Engine::Video.tag_fullmatch("x-h3-ncnn-vulkan-20261127-windows"), None);
        assert_eq!(Engine::Video.tag_fullmatch("h3-ncnn-vulkan-20261127-windows.zip"), None);
        assert_eq!(Engine::Image.tag_fullmatch("h3image-ncnn-vulkan-20261118-windows"),
                   Some("20261118".to_string()));
    }

    #[test]
    fn zip_and_dir_names_keep_upstream_literals() {
        assert_eq!(Engine::Video.zip_name("20261127"), "h3-ncnn-vulkan-20261127-windows.zip");
        assert_eq!(Engine::Video.dir_name("20261127"), "h3-ncnn-vulkan-20261127-windows");
        assert_eq!(Engine::Image.zip_name("20261118"), "h3image-ncnn-vulkan-20261118-windows.zip");
    }
}
