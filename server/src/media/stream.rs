use std::path::Path;

use axum::{
    body::Body,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::Response,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::error::{AppError, AppResult};

/// Parses a single HTTP `Range: bytes=...` header into an inclusive `(start, end)` pair.
pub fn parse_byte_range(range_header: &str, file_size: u64) -> Option<(u64, u64)> {
    if file_size == 0 {
        return None;
    }
    let spec = range_header.strip_prefix("bytes=")?.trim();
    // Only take the first range if multiple are requested.
    let first = spec.split(',').next()?.trim();
    let (start_str, end_str) = first.split_once('-')?;

    if start_str.is_empty() {
        // Suffix range: bytes=-500
        let suffix: u64 = end_str.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = file_size.saturating_sub(suffix);
        Some((start, file_size - 1))
    } else {
        let start: u64 = start_str.parse().ok()?;
        if start >= file_size {
            return None;
        }
        let end = if end_str.is_empty() {
            file_size - 1
        } else {
            let parsed_end: u64 = end_str.parse().ok()?;
            parsed_end.min(file_size - 1)
        };
        if start > end {
            return None;
        }
        Some((start, end))
    }
}

pub fn content_type_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .as_deref()
    {
        Some("mp4" | "m4v") => "video/mp4",
        Some("mkv") => "video/x-matroska",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("avi") => "video/x-msvideo",
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("m4a") => "audio/mp4",
        Some("ogg" | "opus") => "audio/ogg",
        Some("wav") => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// Streams a local media file with full HTTP Range (`206 Partial Content`) support for zero-copy smooth seeking.
pub async fn stream_file_with_range(
    path: &Path,
    req_headers: &HeaderMap,
    chunk_bytes: usize,
) -> AppResult<Response> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| AppError::NotFound(format!("Media file not found on disk: {}", path.display())))?;
    let metadata = file.metadata().await?;
    let file_size = metadata.len();
    let mime = content_type_for_path(path);
    let buf_size = chunk_bytes.clamp(8 * 1024, 256 * 1024);

    if let Some(range_val) = req_headers.get(header::RANGE) {
        let range_str = range_val
            .to_str()
            .map_err(|_| AppError::RangeNotSatisfiable)?;

        let Some((start, end)) = parse_byte_range(range_str, file_size) else {
            return Ok(Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{file_size}"))
                .body(Body::empty())
                .unwrap());
        };

        let chunk_len = end - start + 1;
        file.seek(std::io::SeekFrom::Start(start)).await?;
        let limited = file.take(chunk_len);
        let stream = ReaderStream::with_capacity(limited, buf_size);

        let mut resp = Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, HeaderValue::from_static(mime))
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, chunk_len.to_string())
            .header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{file_size}"),
            )
            .body(Body::from_stream(stream))
            .map_err(|e| AppError::Internal(e.to_string()))?;

        resp.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
        return Ok(resp);
    }

    let stream = ReaderStream::with_capacity(file, buf_size);
    let resp = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, HeaderValue::from_static(mime))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, file_size.to_string())
        .body(Body::from_stream(stream))
        .map_err(|e| AppError::Internal(e.to_string()))?;

    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::parse_byte_range;

    #[test]
    fn parses_open_closed_and_suffix_ranges() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_byte_range("bytes=-200", 1000), Some((800, 999)));
        assert_eq!(parse_byte_range("bytes=1200-", 1000), None);
    }
}
