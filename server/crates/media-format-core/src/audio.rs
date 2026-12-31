// Library music, companion tracks and in-container codecs are distinct sets.
pub fn music(ext: &str) -> bool {
    music_mime(ext).is_some()
}

/// Known audio files can be indexed even if a particular browser lacks the decoder.
pub fn music_mime(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "mp3" => "audio/mpeg",
        "aac" => "audio/aac",
        "m4a" | "alac" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "aiff" | "aif" => "audio/aiff",
        "ape" => "audio/x-ape",
        "dsf" => "audio/x-dsf",
        "dff" => "audio/x-dff",
        _ => return None,
    })
}

pub fn companion(ext: &str) -> bool {
    matches!(
        ext,
        "aac" | "m4a" | "ac3" | "eac3" | "dts" | "flac" | "mp3" | "mka" | "wav" | "opus" | "ogg"
    )
}
pub fn dolby(codec: &str) -> bool {
    matches!(codec, "ac3" | "eac3")
}
pub fn apple_copy(codec: &str) -> bool {
    dolby(codec) || matches!(codec, "aac" | "mp3")
}
