//! منطق خالص برنامه (بدون UI و بدون اجرای پروسه) تا کامل قابل تست باشد.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::watermark::Overlay;

/// ثانیه -> `HH:MM:SS`
pub fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// ارقام فارسی و عربی را به لاتین تبدیل می‌کند (کیبورد فارسی).
fn latin_digits(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '۰'..='۹' => char::from(b'0' + (c as u32 - '۰' as u32) as u8),
            '٠'..='٩' => char::from(b'0' + (c as u32 - '٠' as u32) as u8),
            _ => c,
        })
        .collect()
}

/// `90`، `25:29`، `1:02:03` یا `1:02:03.5` -> ثانیه
pub fn parse_time(input: &str) -> Option<f64> {
    let input = latin_digits(input.trim());
    let parts: Vec<&str> = input.split(':').collect();
    if input.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut total = 0.0;
    for (i, part) in parts.iter().enumerate() {
        let value: f64 = part.parse().ok()?;
        let last = i + 1 == parts.len();
        let bad = !value.is_finite()
            || value < 0.0
            || (!last && value.fract() != 0.0)
            || (i > 0 && value >= 60.0);
        if bad {
            return None;
        }
        total = total * 60.0 + value;
    }
    Some(total)
}

/// خالی = بدون پروکسی دستی. فقط HTTP، چون ffmpeg پروکسی SOCKS ندارد.
pub fn parse_proxy(input: &str) -> Result<Option<String>, &'static str> {
    let bad = tr!("logic.invalid_proxy_example_http_127");
    let input = latin_digits(input.trim());
    if input.is_empty() {
        return Ok(None);
    }
    let rest = match input.split_once("://") {
        Some(("http", rest)) => rest,
        Some(_) => {
            return Err(tr!("logic.only_http_proxies_are_supported"));
        }
        None => &input,
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let (host, port) = rest.rsplit_once(':').ok_or(bad)?;
    let port_ok = port.parse::<u16>().is_ok_and(|p| p > 0);
    if host.is_empty() || !port_ok || rest.contains(['/', ' ', '?', '#']) {
        return Err(bad);
    }
    Ok(Some(format!("http://{rest}")))
}

/// پسوندهایی که ویرایشگر و کتابخانه می‌شناسند.
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "webm", "mov", "ts", "m4v", "flv", "avi"];

pub fn is_video_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTENSIONS.iter().any(|v| v.eq_ignore_ascii_case(e)))
}

/// `XDG_DOWNLOAD_DIR` از فایل `user-dirs.dirs` (نام پوشه ممکن است محلی‌سازی شده باشد).
pub fn parse_user_dirs(content: &str, home: &Path) -> Option<PathBuf> {
    let value = content
        .lines()
        .find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?
        .trim()
        .trim_matches('"');
    match value.strip_prefix("$HOME") {
        // خودِ HOME یعنی پوشه‌ی دانلود تعریف نشده است.
        Some(rest) => Some(rest.trim_start_matches('/'))
            .filter(|rest| !rest.is_empty())
            .map(|rest| home.join(rest)),
        None => Some(PathBuf::from(value)).filter(|p| p.is_absolute()),
    }
}

/// خط `PROG <fragment> <count> <percent>% <speed>` از yt-dlp -> درصد و سرعت
pub fn parse_download_progress(line: &str) -> Option<(f32, String)> {
    let mut parts = line.trim().strip_prefix("PROG ")?.split_whitespace();
    let fragment = parts.next()?.parse::<f32>();
    let count = parts.next()?.parse::<f32>();
    let percent = parts.next()?.trim_end_matches('%').parse::<f32>();
    let speed = parts.collect::<Vec<_>>().join(" ");
    // در HLS درصدِ yt-dlp تخمینی و پرنوسان است؛ شمارش قطعه‌ها دقیق‌تر است.
    let ratio = match (fragment, count, percent) {
        (Ok(f), Ok(c), _) if c > 0.0 => f / c,
        (_, _, Ok(p)) => p / 100.0,
        _ => return None,
    };
    let speed = if speed.starts_with("Unknown") || speed == "NA" {
        String::new()
    } else {
        speed
    };
    Some((ratio.clamp(0.0, 1.0), speed))
}

/// `kick.com/<channel>` یا `.../videos` -> نام کانال. لینک ویدیو یا کلیپ کانال نیست.
pub fn channel_slug(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let rest = rest
        .strip_prefix("www.")
        .unwrap_or(rest)
        .strip_prefix("kick.com/")?;
    let rest = rest.split('#').next()?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    if query.split('&').any(|pair| pair.starts_with("clip=")) {
        return None;
    }
    let mut parts = path.trim_end_matches('/').split('/');
    let slug = parts.next()?;
    let tail = parts.next();
    let valid = !slug.is_empty()
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !["video", "categories", "search", "auth"].contains(&slug)
        && matches!(tail, None | Some("videos"))
        && parts.next().is_none();
    valid.then(|| slug.to_ascii_lowercase())
}

#[derive(Clone, Debug, PartialEq)]
pub struct VodEntry {
    pub url: String,
    pub title: String,
    pub duration: f64,
    pub timestamp: Option<i64>,
    pub sub_only: bool,
    pub live: bool,
}

/// خروجی `yt-dlp -J --flat-playlist https://kick.com/<slug>/videos`
pub fn parse_channel(json: &str, slug: &str) -> Result<Vec<VodEntry>, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| trf!("logic.invalid_json", e = e))?;
    let entries = root
        .get("entries")
        .and_then(Value::as_array)
        .ok_or(tr!("logic.yt_dlp_returned_no_video"))?;
    let videos: Vec<VodEntry> = entries
        .iter()
        .filter_map(|e| {
            let id = e.get("id")?.as_str()?;
            // شناسه از سرور می‌آید و بخشی از لینک می‌شود.
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return None;
            }
            let text = |key: &str| e.get(key).and_then(Value::as_str);
            Some(VodEntry {
                url: format!("https://kick.com/{slug}/videos/{id}"),
                title: text("title").unwrap_or(tr!("logic.untitled")).to_owned(),
                duration: e.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
                timestamp: e.get("timestamp").and_then(Value::as_i64),
                sub_only: text("availability") == Some("subscriber_only"),
                live: e.get("is_live").and_then(Value::as_bool) == Some(true),
            })
        })
        .collect();
    if videos.is_empty() {
        Err(tr!("logic.this_channel_has_no_saved").into())
    } else {
        Ok(videos)
    }
}

/// «امروز»، «دیروز» یا «N روز پیش» (بر اساس ۲۴ ساعت)
pub fn age(timestamp: i64, now: i64) -> String {
    match (now - timestamp).max(0) / 86_400 {
        0 => tr!("logic.today").into(),
        1 => tr!("logic.yesterday").into(),
        days => trf!("logic.days_ago", days = days),
    }
}

/// فقط لینک‌های Kick یا لینک مستقیم HLS پذیرفته می‌شوند.
pub fn validate_url(input: &str) -> Result<String, &'static str> {
    let url = input.trim();
    // `kick.com/...` بدون https هم پذیرفته می‌شود.
    let url = if url.starts_with("kick.com/") || url.starts_with("www.kick.com/") {
        format!("https://{url}")
    } else {
        url.to_owned()
    };
    if url.chars().any(char::is_whitespace) {
        return Err(tr!("logic.the_link_must_not_contain"));
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or(tr!("logic.the_link_must_start_with"))?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let kick = host == "kick.com" || host == "www.kick.com";
    let hls = path
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .ends_with(".m3u8");
    if kick || hls {
        Ok(url)
    } else {
        Err(tr!("logic.only_kick_com_or_m3u8"))
    }
}

/// نام فایل امن در لینوکس، ویندوز و مک.
pub fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    // محدودیت نام فایل بر حسب بایت است و هر حرف فارسی دو بایت.
    let mut out = String::new();
    for c in joined.trim_matches(['.', ' ']).chars() {
        if out.len() + c.len_utf8() > 180 {
            break;
        }
        out.push(c);
    }
    if out.is_empty() { "clip".into() } else { out }
}

/// هیچ‌وقت فایل موجود را بازنویسی نمی‌کند.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let base = sanitize_name(name);
    let mut path = dir.join(format!("{base}.mp4"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base} ({n}).mp4"));
        n += 1;
    }
    path
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Video {
    pub title: String,
    pub duration: f64,
    /// بهترین کیفیت، برای خروجی
    pub best: Stream,
    /// کیفیت سبک، برای پیش‌نمایش
    pub preview: Stream,
    /// ابعاد تصویر؛ فقط برای فایل‌های محلی خوانده می‌شود.
    pub size: Option<(u32, u32)>,
}

fn stream_of(format: &Value, fallback: &Value) -> Option<Stream> {
    let url = format.get("url")?.as_str()?.to_owned();
    // آدرس از سرور می‌آید و به ffmpeg داده می‌شود: فقط http(s)، نه file: و مانند آن.
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return None;
    }
    let headers = format
        .get("http_headers")
        .or_else(|| fallback.get("http_headers"))
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .filter(|(k, v)| !k.contains(['\r', '\n']) && !v.contains(['\r', '\n']))
                .collect()
        })
        .unwrap_or_default();
    Some(Stream { url, headers })
}

/// خروجی `yt-dlp -J -f best` را می‌خواند.
pub fn parse_metadata(json: &str) -> Result<Video, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| trf!("logic.invalid_json", e = e))?;
    if root.get("is_live").and_then(Value::as_bool) == Some(true) {
        return Err(tr!("logic.this_stream_is_still_live").into());
    }
    let best = stream_of(&root, &root).ok_or(tr!("logic.yt_dlp_returned_no_video_2"))?;
    let preview = root
        .get("formats")
        .and_then(Value::as_array)
        .and_then(|formats| {
            formats
                .iter()
                .filter_map(|f| Some((f.get("height")?.as_u64()?, f)))
                .filter(|(h, _)| *h >= 360)
                .min_by_key(|(h, _)| *h)
        })
        .and_then(|(_, f)| stream_of(f, &root))
        .unwrap_or_else(|| best.clone());
    Ok(Video {
        title: root
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Kick VOD")
            .to_owned(),
        duration: root.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
        best,
        preview,
        size: None,
    })
}

/// آرگومان‌های ورودی ffmpeg: هدرها و پرش سریع به زمان شروع.
pub fn input_args(stream: &Stream, start: f64) -> Vec<String> {
    let mut args = Vec::new();
    if !stream.headers.is_empty() {
        let block: String = stream
            .headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}\r\n"))
            .collect();
        args.extend(["-headers".into(), block]);
    }
    args.extend([
        "-ss".into(),
        format!("{start:.3}"),
        "-i".into(),
        stream.url.clone(),
    ]);
    args
}

/// `exact = false`: بدون انکود مجدد (سریع، شروع روی نزدیک‌ترین keyframe).
pub fn clip_args(
    stream: &Stream,
    start: f64,
    end: f64,
    exact: bool,
    watermark: Option<&Overlay>,
    out: &Path,
) -> Vec<String> {
    // واترمارک روی تصویر نوشته می‌شود، پس کپی بدون انکود ممکن نیست.
    let exact = exact || watermark.is_some();
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]
        .map(String::from)
        .to_vec();
    args.extend(input_args(stream, start));
    if let Some(overlay) = watermark {
        args.extend(overlay.args());
    }
    args.extend(["-t".into(), format!("{:.3}", end - start)]);
    let codec: &[&str] = if exact {
        &[
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-c:a", "aac", "-b:a", "160k",
        ]
    } else {
        &["-c", "copy"]
    };
    args.extend(codec.iter().map(|s| s.to_string()));
    args.extend(
        [
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
            "-progress",
            "pipe:1",
            "-nostats",
        ]
        .map(String::from),
    );
    args.push(out.to_string_lossy().into_owned());
    args
}

/// خط `out_time_us=...` از `-progress` -> درصد ۰ تا ۱
pub fn parse_progress(line: &str, total: f64) -> Option<f32> {
    let micros: f64 = line.strip_prefix("out_time_us=")?.trim().parse().ok()?;
    Some((micros / 1_000_000.0 / total.max(0.001)).clamp(0.0, 1.0) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(parse_time("25:29"), Some(1529.0));
        assert_eq!(parse_time("2:11:59"), Some(7919.0));
        assert_eq!(parse_time("۰۱:۳۰"), Some(90.0));
        assert_eq!(parse_time("90.5"), Some(90.5));
        for bad in ["", "1:75", "a", "-3", "1:2:3:4", "1.5:00", "inf", "nan"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
        assert_eq!(fmt_time(7919.9), "02:11:59");
    }

    #[test]
    fn urls() {
        assert!(validate_url(" https://kick.com/raycode/videos/01a2 ").is_ok());
        assert!(validate_url("https://cdn.example/a/master.m3u8?t=1").is_ok());
        assert!(validate_url("https://kick.com.evil.example/x").is_err());
        assert!(validate_url("file:///etc/passwd").is_err());
        assert!(validate_url("--exec=ls").is_err());
    }

    #[test]
    fn proxies() {
        let ok = Ok(Some("http://127.0.0.1:2080".to_string()));
        assert_eq!(parse_proxy(" http://127.0.0.1:2080/ "), ok);
        assert_eq!(parse_proxy("127.0.0.1:2080"), ok);
        assert_eq!(parse_proxy("127.0.0.1:۲۰۸۰"), ok);
        assert_eq!(parse_proxy("  "), Ok(None));
        for bad in [
            "socks5://127.0.0.1:2080",
            "127.0.0.1",
            "http://:2080",
            "a:0",
            "a:99999",
            "a:1/x",
        ] {
            assert!(parse_proxy(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn channels() {
        for url in [
            "https://kick.com/raycode",
            "https://kick.com/RayCode/",
            "https://www.kick.com/raycode/videos?sort=date",
        ] {
            assert_eq!(channel_slug(url).as_deref(), Some("raycode"), "{url}");
        }
        for url in [
            "https://kick.com/raycode/videos/01a2324b-f728-7306-b9c7-9692e062b366",
            "https://kick.com/raycode?clip=clip_01",
            "https://kick.com/raycode/clips",
            "https://kick.com/search",
            "https://example.com/raycode",
        ] {
            assert_eq!(channel_slug(url), None, "{url}");
        }
        assert_eq!(
            validate_url("kick.com/raycode").unwrap(),
            "https://kick.com/raycode"
        );
    }

    #[test]
    fn channel_listing() {
        let json = r#"{"entries":[
          {"id":"01a2-b","title":"A","duration":7919,"timestamp":1000,"availability":"public"},
          {"id":"01a3","availability":"subscriber_only","is_live":true},
          {"id":"../x"}]}"#;
        let v = parse_channel(json, "raycode").unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].url, "https://kick.com/raycode/videos/01a2-b");
        assert!(v[1].sub_only && v[1].live);
        assert!(parse_channel(r#"{"entries":[]}"#, "x").is_err());
        assert_eq!(age(0, 3 * 86_400 + 5), "3 days ago");
    }

    #[test]
    fn user_dirs_and_download_progress() {
        let home = Path::new("/home/u");
        let dirs = "# x\nXDG_DOWNLOAD_DIR=\"$HOME/بارگیری‌ها\"\n";
        assert_eq!(parse_user_dirs(dirs, home), Some(home.join("بارگیری‌ها")));
        assert_eq!(parse_user_dirs("XDG_DOWNLOAD_DIR=\"$HOME/\"", home), None);
        assert_eq!(
            parse_user_dirs("XDG_DOWNLOAD_DIR=\"/data/dl\"", home),
            Some("/data/dl".into())
        );
        let p = parse_download_progress("PROG 25 100  3.1% 2.00MiB/s").unwrap();
        assert_eq!(p, (0.25, "2.00MiB/s".to_string()));
        let p = parse_download_progress("PROG NA NA 50.0% Unknown B/s").unwrap();
        assert_eq!(p, (0.5, String::new()));
        assert_eq!(parse_download_progress("[download] 5%"), None);
        assert!(is_video_file(Path::new("a.MP4")) && !is_video_file(Path::new("a.part")));
    }

    #[test]
    fn names() {
        assert_eq!(sanitize_name("../a/b: c?"), "a b c");
        assert_eq!(sanitize_name("  "), "clip");
        assert!(sanitize_name(&"ک".repeat(300)).len() <= 180);
    }

    #[test]
    fn metadata_picks_streams_and_rejects_local_urls() {
        let json = r#"{"title":"T","duration":100,"url":"https://x/1080.m3u8",
          "http_headers":{"User-Agent":"UA"},
          "formats":[{"height":160,"url":"https://x/160.m3u8"},
                     {"height":480,"url":"https://x/480.m3u8"},
                     {"height":1080,"url":"https://x/1080.m3u8"}]}"#;
        let v = parse_metadata(json).unwrap();
        assert_eq!(v.preview.url, "https://x/480.m3u8");
        assert_eq!(
            v.best.headers,
            [("User-Agent".to_string(), "UA".to_string())]
        );
        assert!(parse_metadata(r#"{"url":"file:///etc/passwd"}"#).is_err());
        assert!(parse_metadata(r#"{"url":"https://x","is_live":true}"#).is_err());
    }

    #[test]
    fn ffmpeg_args_and_progress() {
        let stream = Stream {
            url: "https://x/a.m3u8".into(),
            headers: vec![],
        };
        let args = clip_args(&stream, 10.0, 25.0, false, None, Path::new("o.part"));
        let line = args.join(" ");
        assert!(line.contains("-ss 10.000 -i https://x/a.m3u8 -t 15.000 -c copy"));
        assert_eq!(parse_progress("out_time_us=7500000", 15.0), Some(0.5));
        assert_eq!(parse_progress("out_time_us=N/A", 15.0), None);
    }
}
