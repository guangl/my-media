use super::{Heading, MAX_TEXT, MAX_XML, archive, heading, is_page, text};
use regex::Regex;
use roxmltree::{Document, Node, ParsingOptions};
use std::{fs::File, io::Read, sync::LazyLock};
use zip::{ZipArchive, read::ZipFile};

const MAX_PAGE: u64 = 32 << 20;

#[derive(Debug, PartialEq)]
pub(crate) enum ReadError {
    Invalid,
    TooLarge,
}

// Only the exact indexed entry is read, directly from the open archive.
fn entry<'a>(
    archive: &'a mut ZipArchive<File>,
    name: &str,
    limit: u64,
) -> Result<ZipFile<'a, File>, ReadError> {
    let file = archive.by_name(name).map_err(|_| ReadError::Invalid)?;
    if !file.is_file() || file.enclosed_name().is_none() || file.size() == 0 {
        return Err(ReadError::Invalid);
    }
    if file.size() > limit {
        return Err(ReadError::TooLarge);
    }
    Ok(file)
}

pub(crate) fn page(input: File, title: &str) -> Result<(&'static str, Vec<u8>), ReadError> {
    let mut zip = archive(input).map_err(|_| ReadError::Invalid)?;
    let file = entry(&mut zip, title, MAX_PAGE)?;
    if !file.enclosed_name().is_some_and(|path| is_page(&path)) {
        return Err(ReadError::Invalid);
    }
    let size = file.size();
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ReadError::Invalid)?;
    if bytes.len() as u64 != size {
        return Err(ReadError::Invalid);
    }
    // Use the payload signature, never an archive-provided content type.
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else if matches!(bytes.get(4..12), Some(b"ftypavif" | b"ftypavis")) {
        "image/avif"
    } else {
        return Err(ReadError::Invalid);
    };
    Ok((mime, bytes))
}

// The scanner counts lines from one using str::lines(), including CRLF input.
// Slice by byte offsets instead of allocating one string per line of the book.
fn line_offset(book: &str, line: i64) -> Result<usize, ReadError> {
    if line == 1 {
        return Ok(0);
    }
    if line < 2 {
        return Err(ReadError::Invalid);
    }
    book.match_indices('\n')
        .nth((line - 2) as usize)
        .map(|(index, _)| index + 1)
        .filter(|start| *start < book.len())
        .ok_or(ReadError::Invalid)
}

// Keep a volume heading and its preface with its first chapter. Resolve the same
// boundary for both requests so concatenating adjacent chapters loses no text.
fn chapter_start(book: &str, line: i64) -> Result<usize, ReadError> {
    let mut offset = line_offset(book, line)?;
    let mut start = offset;
    for previous in book[..offset].split_inclusive('\n').rev() {
        offset -= previous.len();
        match heading(previous.trim()) {
            Some(Heading::Chapter) => break,
            Some(Heading::Volume) => start = offset,
            None => {}
        }
    }
    Ok(start)
}

pub(crate) fn txt(
    input: File,
    first: bool,
    line: i64,
    next: Option<i64>,
) -> Result<String, ReadError> {
    if input.metadata().map_err(|_| ReadError::Invalid)?.len() > MAX_TEXT {
        return Err(ReadError::TooLarge);
    }
    let book = text(input, MAX_TEXT).map_err(|_| ReadError::Invalid)?;
    let boundary = chapter_start(&book, line)?;
    let end = next
        .map(|n| chapter_start(&book, n))
        .transpose()?
        .unwrap_or(book.len());
    if end <= boundary {
        return Err(ReadError::Invalid);
    }
    let start = if first { 0 } else { boundary };
    if start == 0 && end == book.len() {
        return Ok(book);
    }
    Ok(book[start..end].to_owned())
}

pub(crate) fn epub(input: File, title: &str) -> Result<String, ReadError> {
    let mut zip = archive(input).map_err(|_| ReadError::Invalid)?;
    let file = entry(&mut zip, title, MAX_XML)?;
    let source = text(file, MAX_XML).map_err(|_| ReadError::Invalid)?;
    xhtml(&source)
}

fn xhtml(source: &str) -> Result<String, ReadError> {
    // Accept ordinary XHTML declarations without enabling DTD processing.
    static DOCTYPE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)<!DOCTYPE\s+html\b[^\[>]*>").unwrap());
    let source = DOCTYPE
        .replace(source, "")
        .replace("&nbsp;", "\u{a0}")
        .replace("&emsp;", "\u{2003}");
    let options = ParsingOptions {
        nodes_limit: 100_000,
        ..Default::default()
    };
    let doc = Document::parse_with_options(&source, options).map_err(|_| ReadError::Invalid)?;
    let mut output = String::new();
    append(doc.root_element(), 0, &mut output)?;
    if output.trim().is_empty() {
        return Err(ReadError::Invalid);
    }
    output.truncate(output.trim_end().len());
    Ok(output)
}

fn newline(output: &mut String) {
    if output.ends_with(' ') {
        output.pop();
    }
    if !output.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }
}

fn append(node: Node<'_, '_>, depth: u32, output: &mut String) -> Result<(), ReadError> {
    if depth > 128 {
        return Err(ReadError::TooLarge);
    }
    if node.is_text() {
        for ch in node.text().unwrap_or_default().chars() {
            if ch.is_ascii_whitespace() {
                if !output.is_empty() && !output.ends_with([' ', '\n']) {
                    output.push(' ');
                }
            } else {
                output.push(ch);
            }
        }
        return Ok(());
    }
    if !node.is_element() {
        return Ok(());
    }
    let name = node.tag_name().name().to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "head" | "script" | "style" | "template" | "svg" | "noscript"
    ) || node.has_attribute("hidden")
        || node.attribute("aria-hidden") == Some("true")
    {
        return Ok(());
    }
    let block = matches!(
        name.as_str(),
        "p" | "div"
            | "section"
            | "article"
            | "br"
            | "hr"
            | "blockquote"
            | "li"
            | "tr"
            | "td"
            | "th"
            | "dt"
            | "dd"
            | "pre"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
    );
    if block {
        newline(output);
    }
    for child in node.children() {
        append(child, depth + 1, output)?;
    }
    if block {
        newline(output);
    }
    Ok(())
}
