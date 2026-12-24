use axum::{
    body::Body,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::Response,
};
use futures_util::TryStreamExt;

use crate::{
    error::{AppError, AppResult},
    gdrive::GoogleDriveService,
};

fn content_type_for_container(container: &str) -> &'static str {
    match container.to_lowercase().as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// Streams a Google Drive media file directly to the player with full HTTP 206 Range passthrough.
/// Zero local disk cache and O(1) RAM — ideal for 1GB RAM Armbian STBs.
pub async fn stream_gdrive_with_range(
    gdrive: &GoogleDriveService,
    file_id: &str,
    container: &str,
    req_headers: &HeaderMap,
) -> AppResult<Response> {
    let url = format!(
        "https://www.googleapis.com/drive/v3/files/{file_id}?alt=media&supportsAllDrives=true"
    );
    let range_header = req_headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    // Try once with cached token; on 401 refresh token once and retry seamlessly.
    let mut attempt = 0;
    let upstream = loop {
        let token = gdrive.get_access_token().await?;
        let mut req = gdrive.http().get(&url).bearer_auth(&token);
        if let Some(ref range) = range_header {
            req = req.header(header::RANGE, range.as_str());
        }

        let resp = req.send().await.map_err(|e| {
            AppError::ServiceUnavailable(format!("Google Drive stream request failed: {e}"))
        })?;

        if resp.status() == StatusCode::UNAUTHORIZED && attempt == 0 {
            attempt += 1;
            gdrive.invalidate_token().await;
            continue;
        }
        break resp;
    };

    let status = upstream.status();
    if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
        if status == StatusCode::RANGE_NOT_SATISFIABLE {
            return Err(AppError::RangeNotSatisfiable);
        }
        if status == StatusCode::NOT_FOUND {
            return Err(AppError::NotFound(format!(
                "Google Drive file '{file_id}' not found or no access"
            )));
        }
        let err_body = upstream.text().await.unwrap_or_default();
        return Err(AppError::ServiceUnavailable(format!(
            "Google Drive stream returned {status}: {err_body}"
        )));
    }

    let mut builder = Response::builder()
        .status(status)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static(content_type_for_container(container)),
        )
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, no-store");

    if let Some(cl) = upstream.headers().get(header::CONTENT_LENGTH) {
        builder = builder.header(header::CONTENT_LENGTH, cl.clone());
    }
    if let Some(cr) = upstream.headers().get(header::CONTENT_RANGE) {
        builder = builder.header(header::CONTENT_RANGE, cr.clone());
    }

    let byte_stream = upstream
        .bytes_stream()
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::Other, err));

    builder
        .body(Body::from_stream(byte_stream))
        .map_err(|e| AppError::Internal(format!("Failed to build Drive stream response: {e}")))
}
