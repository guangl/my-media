use crate::ingestion::scanner::contents::reading::{self, ReadError};
use axum::http::StatusCode;
use std::fs::File;

fn status(error: ReadError) -> StatusCode {
    match error {
        ReadError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        ReadError::Invalid => StatusCode::UNPROCESSABLE_ENTITY,
    }
}

pub(super) fn page(file: File, title: &str) -> Result<(&'static str, Vec<u8>), StatusCode> {
    reading::page(file, title).map_err(status)
}

pub(super) fn chapter(
    file: File,
    extension: &str,
    title: &str,
    first: bool,
    line: Option<i64>,
    next_line: Option<i64>,
) -> Result<String, StatusCode> {
    match extension {
        "txt" => reading::txt(
            file,
            first,
            line.ok_or(StatusCode::UNPROCESSABLE_ENTITY)?,
            next_line,
        ),
        "epub" => reading::epub(file, title),
        _ => return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE),
    }
    .map_err(status)
}

#[cfg(test)]
#[path = "../../../../tests/app/http/local_media/books/tests.rs"]
mod tests;
