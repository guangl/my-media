use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Mp4,
    QuickTime,
    Matroska,
    WebM,
    Transport,
    Program,
    Avi,
    Flash,
    Asf,
    MpegVideo,
    Avc,
    Hevc,
    Disc,
    Hls,
    Unknown,
}

impl Container {
    pub fn extension(ext: &str) -> Self {
        match ext.to_ascii_lowercase().as_str() {
            "mp4" | "m4v" => Self::Mp4,
            "mov" => Self::QuickTime,
            "mkv" => Self::Matroska,
            "webm" => Self::WebM,
            "ts" | "m2ts" => Self::Transport,
            "mpeg" | "mpg" | "vob" => Self::Program,
            "avi" => Self::Avi,
            "flv" => Self::Flash,
            "wmv" => Self::Asf,
            "m2v" => Self::MpegVideo,
            "h264" | "264" => Self::Avc,
            "h265" | "265" | "hevc" => Self::Hevc,
            "iso" => Self::Disc,
            "m3u8" | "m3u" => Self::Hls,
            _ => Self::Unknown,
        }
    }

    pub fn path(path: &str) -> Self {
        Self::extension(
            Path::new(path)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default(),
        )
    }

    // Older cached probes may lack format_name. An explicit but unknown
    // demuxer must never inherit direct-play support from the filename.
    pub fn detected(self, format: Option<&str>) -> Self {
        if matches!(self, Self::Disc | Self::Hls) {
            return self;
        }
        match format.and_then(|v| v.split(',').next()).unwrap_or_default() {
            "" => self,
            "mov" | "mp4" if self == Self::QuickTime => Self::QuickTime,
            "mov" | "mp4" => Self::Mp4,
            "matroska" | "webm" if self == Self::WebM => Self::WebM,
            "matroska" | "webm" => Self::Matroska,
            "mpegts" => Self::Transport,
            "mpeg" => Self::Program,
            "avi" => Self::Avi,
            "flv" => Self::Flash,
            "asf" => Self::Asf,
            "mpegvideo" => Self::MpegVideo,
            "h264" => Self::Avc,
            "hevc" => Self::Hevc,
            _ => Self::Unknown,
        }
    }

    pub fn elementary(self) -> bool {
        matches!(self, Self::MpegVideo | Self::Avc | Self::Hevc)
    }

    pub fn apple_direct(self) -> bool {
        matches!(self, Self::Mp4 | Self::QuickTime)
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::Mp4 => "video/mp4",
            Self::QuickTime => "video/quicktime",
            Self::Matroska => "video/x-matroska",
            Self::WebM => "video/webm",
            Self::Transport => "video/mp2t",
            Self::Program | Self::MpegVideo => "video/mpeg",
            Self::Avi => "video/x-msvideo",
            Self::Flash => "video/x-flv",
            Self::Asf => "video/x-ms-wmv",
            Self::Avc => "video/h264",
            Self::Hevc => "video/h265",
            Self::Hls => "application/vnd.apple.mpegurl",
            Self::Disc | Self::Unknown => "application/octet-stream",
        }
    }
}
