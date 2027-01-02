use axum::{
    body::{Body, Bytes},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::Response,
};
use ctr::cipher::StreamCipher;
use futures_util::{StreamExt, TryStreamExt};

use crate::{
    error::{AppError, AppResult},
    gdrive::GoogleDriveService,
    media::stream::parse_byte_range,
    vault::{crypto::JRV1_HEADER_LEN, VaultService},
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

/// Streams a Google Drive media file directly to the player with full HTTP 206 Range support.
/// - If the file carries a `JRV1ENCR` vault header, transparently decrypts on-the-fly with
///   O(1) AES-256-CTR seeking (0 extra disk cache, < 1 MiB RAM per stream).
/// - Otherwise passes through plaintext bytes seamlessly (hybrid unencrypted + encrypted support).
pub async fn stream_gdrive_with_range(
    gdrive: &GoogleDriveService,
    vault: &VaultService,
    file_id: &str,
    container: &str,
    req_headers: &HeaderMap,
    download_filename: Option<&str>,
) -> AppResult<Response> {
    if let (Some(keys), Some(hdr)) = (
        vault.active_keys().await,
        vault.probe_drive_header(gdrive, file_id).await?,
    ) {
        let plain_size = hdr.plaintext_size;
        let range_opt = req_headers
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok());

        let (start, end, is_partial) = if let Some(range_str) = range_opt {
            let Some((s, e)) = parse_byte_range(range_str, plain_size) else {
                return Ok(Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{plain_size}"))
                    .body(Body::empty())
                    .unwrap());
            };
            (s, e, true)
        } else if plain_size == 0 {
            return Ok(Response::builder()
                .status(StatusCode::OK)
                .header(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static(content_type_for_container(container)),
                )
                .header(header::CONTENT_LENGTH, "0")
                .body(Body::empty())
                .unwrap());
        } else {
            (0, plain_size - 1, false)
        };

        let drive_start = start.saturating_add(JRV1_HEADER_LEN);
        let drive_end = end.saturating_add(JRV1_HEADER_LEN);
        let drive_range = format!("bytes={drive_start}-{drive_end}");

        let upstream = gdrive.open_media_stream(file_id, Some(&drive_range)).await?;
        let chunk_len = end - start + 1;

        let mut cipher = keys.cipher_at(&hdr.iv, start);
        let decrypted_stream = upstream.bytes_stream().map(move |chunk_res| match chunk_res {
            Ok(bytes) => {
                let mut buf = bytes.to_vec();
                cipher.apply_keystream(&mut buf);
                Ok::<Bytes, std::io::Error>(Bytes::from(buf))
            }
            Err(err) => Err(std::io::Error::new(std::io::ErrorKind::Other, err)),
        });

        let mut builder = Response::builder()
            .status(if is_partial {
                StatusCode::PARTIAL_CONTENT
            } else {
                StatusCode::OK
            })
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static(content_type_for_container(container)),
            )
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, chunk_len.to_string())
            .header(header::CACHE_CONTROL, "private, no-store");

        if is_partial {
            builder = builder.header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{plain_size}"),
            );
        }

        if let Some(fname) = download_filename {
            let safe_name = fname.replace(['"', '\r', '\n'], "_");
            builder = builder.header(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{safe_name}\""),
            );
        }

        return builder
            .body(Body::from_stream(decrypted_stream))
            .map_err(|e| {
                AppError::Internal(format!("Failed to build decrypted Drive stream: {e}"))
            });
    }

    // Plaintext Google Drive passthrough
    let range_header = req_headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok());
    let upstream = gdrive.open_media_stream(file_id, range_header).await?;
    let status = upstream.status();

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
    if let Some(fname) = download_filename {
        let safe_name = fname.replace(['"', '\r', '\n'], "_");
        builder = builder.header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{safe_name}\""),
        );
    }

    let byte_stream = upstream
        .bytes_stream()
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::Other, err));

    builder
        .body(Body::from_stream(byte_stream))
        .map_err(|e| AppError::Internal(format!("Failed to build Drive stream response: {e}")))
}
