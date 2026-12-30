use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subtitle {
    SubRip,
    WebVtt,
    Styled,
    EmbeddedText,
    Pgs,
    Dvd,
    Index,
    Data,
    Matroska,
}

impl Subtitle {
    pub const TEXT_EXTENSIONS: [&'static str; 4] = ["srt", "vtt", "ass", "ssa"];

    pub fn path(path: &Path) -> Option<Self> {
        Some(
            match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
                "srt" => Self::SubRip,
                "vtt" => Self::WebVtt,
                "ass" | "ssa" => Self::Styled,
                "sup" => Self::Pgs,
                "idx" => Self::Index,
                "sub" => Self::Data,
                "mks" => Self::Matroska,
                _ => return None,
            },
        )
    }
    pub fn codec(codec: &str) -> Option<Self> {
        Some(match codec {
            "subrip" => Self::SubRip,
            "webvtt" => Self::WebVtt,
            "ass" | "ssa" => Self::Styled,
            "mov_text" | "text" => Self::EmbeddedText,
            "hdmv_pgs_subtitle" => Self::Pgs,
            "dvd_subtitle" => Self::Dvd,
            _ => return None,
        })
    }
    pub fn text(self) -> bool {
        matches!(
            self,
            Self::SubRip | Self::WebVtt | Self::Styled | Self::EmbeddedText
        )
    }
    pub fn demuxer(self) -> Option<&'static str> {
        match self {
            Self::SubRip => Some("srt"),
            Self::WebVtt => Some("webvtt"),
            Self::Styled => Some("ass"),
            _ => None,
        }
    }
    // Preserve original tracks when extracting attachments. Device downloads
    // use the different set of encoders below.
    pub fn attachment(codec: &str) -> Option<(&'static str, &'static str)> {
        match codec {
            "microdvd" | "sami" => Some(("srt", "srt")),
            "dvb_subtitle" | "hdmv_text_subtitle" => Some(("matroska", "mks")),
            _ => match Self::codec(codec) {
                Some(Self::SubRip | Self::EmbeddedText) => Some(("srt", "srt")),
                Some(Self::Styled) => Some(("ass", "ass")),
                Some(Self::WebVtt) => Some(("webvtt", "vtt")),
                Some(Self::Pgs) => Some(("sup", "sup")),
                Some(Self::Dvd) => Some(("matroska", "mks")),
                _ => None,
            },
        }
    }
    pub fn export(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Pgs => Some(("sup", "copy")),
            Self::Styled => Some(("ass", "ass")),
            Self::SubRip | Self::WebVtt | Self::EmbeddedText => Some(("srt", "srt")),
            _ => None,
        }
    }
    pub fn large(self) -> bool {
        matches!(self, Self::Pgs | Self::Matroska | Self::Data)
    }
}
