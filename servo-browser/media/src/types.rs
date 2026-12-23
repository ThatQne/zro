//! Which media types can be played, from the MIME type and its `codecs`.

/// The codecs of the machine that are not on every Windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Optional {
    pub vp9: bool,
    pub av1: bool,
    pub hevc: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Support {
    No,
    Maybe,
    Probably,
}

enum Codec {
    Video,
    Audio,
}

fn codec(name: &str, container: &str, optional: Optional) -> Option<Codec> {
    let lower = name.to_ascii_lowercase();
    let family = lower.split('.').next().unwrap_or_default();
    let webm = container == "webm";
    let mp4 = container == "mp4";
    match family {
        "avc1" | "avc3" if mp4 => {
            // Two hexadecimal digits each for profile, constraints and level.
            let config = lower.split('.').nth(1).unwrap_or("42e01e");
            let profile = u8::from_str_radix(config.get(..2)?, 16).ok()?;
            // Baseline, Main, Extended and High. Not 10 bits and 4:2:2.
            matches!(profile, 66 | 77 | 88 | 100).then_some(Codec::Video)
        },
        "hvc1" | "hev1" if mp4 && optional.hevc => Some(Codec::Video),
        "av01" if (mp4 || webm) && optional.av1 => Some(Codec::Video),
        "vp9" | "vp09" if (mp4 || webm) && optional.vp9 => {
            // Profile 0 has 8 bits a channel.
            let profile = lower.split('.').nth(1).unwrap_or("00");
            matches!(profile, "00" | "0").then_some(Codec::Video)
        },
        "vp8" if webm && optional.vp9 => Some(Codec::Video),
        "mp4a" if mp4 => {
            let object = lower.split_once('.').map_or("40.2", |(_, object)| object);
            matches!(object, "40.2" | "40.02" | "40.5" | "40.05" | "40.29" | "67" | "6b" | "69")
                .then_some(Codec::Audio)
        },
        "mp3" if mp4 || container == "mpeg" => Some(Codec::Audio),
        "opus" if mp4 || webm || container == "ogg" => Some(Codec::Audio),
        "vorbis" if webm || container == "ogg" => Some(Codec::Audio),
        "flac" if mp4 || container == "flac" => Some(Codec::Audio),
        "1" if container == "wav" => Some(Codec::Audio),
        _ => None,
    }
}

/// Splits a MIME type with parameters into the lower case essence and the
/// value of its `codecs` parameter.
pub fn split(mime: &str) -> (String, Option<String>) {
    let mut essence = mime;
    let mut codecs = None;
    if let Some((before, parameters)) = mime.split_once(';') {
        essence = before;
        // The separators of parameters can be inside of quotation marks.
        let mut rest = parameters;
        while !rest.is_empty() {
            let mut quoted = false;
            let end = rest
                .find(|c| {
                    quoted ^= c == '"';
                    c == ';' && !quoted
                })
                .unwrap_or(rest.len());
            if let Some((name, value)) = rest[..end].split_once('=') &&
                name.trim().eq_ignore_ascii_case("codecs")
            {
                codecs = Some(value.trim().trim_matches('"').to_owned());
            }
            rest = rest[end..].strip_prefix(';').unwrap_or_default();
        }
    }
    (essence.trim().to_ascii_lowercase(), codecs)
}

pub fn support(mime: &str, optional: Optional) -> Support {
    let (essence, codecs) = split(mime);
    let (video_allowed, container) = match essence.as_str() {
        "video/mp4" | "video/x-m4v" | "video/quicktime" => (true, "mp4"),
        "audio/mp4" | "audio/x-m4a" => (false, "mp4"),
        "video/webm" => (true, "webm"),
        "audio/webm" => (false, "webm"),
        "audio/mpeg" | "audio/mp3" => (false, "mpeg"),
        "audio/ogg" | "application/ogg" => (false, "ogg"),
        "audio/wav" | "audio/x-wav" | "audio/wave" => (false, "wav"),
        "audio/flac" | "audio/x-flac" => (false, "flac"),
        "audio/aac" => (false, "aac"),
        _ => return Support::No,
    };
    // These name their codec themselves.
    let complete = matches!(container, "mpeg" | "flac" | "aac");
    match codecs {
        None if complete => Support::Probably,
        None => Support::Maybe,
        Some(codecs) => {
            let mut names = codecs
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .peekable();
            if names.peek().is_none() {
                return Support::Maybe;
            }
            let all = names.all(|name| match codec(name, container, optional) {
                Some(Codec::Video) => video_allowed,
                Some(Codec::Audio) => true,
                None => false,
            });
            if all { Support::Probably } else { Support::No }
        },
    }
}

/// The name of the file extension for what a media file starts with, which
/// Media Foundation looks at when it does not know the content.
pub fn extension(start: &[u8]) -> &'static str {
    match start {
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "mp4",
        [0x1a, 0x45, 0xdf, 0xa3, ..] => "webm",
        [b'O', b'g', b'g', b'S', ..] => "ogg",
        [b'f', b'L', b'a', b'C', ..] => "flac",
        [b'R', b'I', b'F', b'F', ..] => "wav",
        [b'I', b'D', b'3', ..] => "mp3",
        [0xff, b, ..] if b & 0xf6 == 0xf0 => "aac",
        [0xff, b, ..] if b & 0xe0 == 0xe0 => "mp3",
        _ => "mp4",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Optional = Optional { vp9: true, av1: true, hevc: true };

    #[test]
    fn mime_types() {
        assert_eq!(support("video/mp4", ALL), Support::Maybe);
        assert_eq!(support("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\"", ALL), Support::Probably);
        assert_eq!(support("video/webm;codecs=vp9", Optional::default()), Support::No);
        assert_eq!(support("video/webm; codecs=\"vp09.02.51.10\"", ALL), Support::No);
        assert_eq!(support("audio/webm; codecs=\"vp9\"", ALL), Support::No);
        assert_eq!(support("audio/mp4; codecs=\"mp4a.40.2\"; eotf=bt709", ALL), Support::Probably);
        assert_eq!(support("video/mp4; width=99; codecs=\"unknown\"", ALL), Support::No);
        assert_eq!(support("application/x-mpegURL", ALL), Support::No);
        assert_eq!(support("audio/mpeg", ALL), Support::Probably);
        assert_eq!(support("", ALL), Support::No);
    }

    #[test]
    fn parameters() {
        assert_eq!(split("Video/MP4;a=\"x;codecs=no\"; codecs=\"yes\"").1.as_deref(), Some("yes"));
    }
}
