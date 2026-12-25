// Library music, companion tracks and in-container codecs are distinct sets.
pub fn music(ext: &str) -> bool {
    matches!(
        ext,
        "flac" | "wav" | "ape" | "aiff" | "aif" | "m4a" | "dsf" | "dff" | "alac"
    )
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
