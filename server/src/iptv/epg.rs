use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use chrono::{DateTime, FixedOffset, Local, NaiveDateTime, TimeZone, Utc};
use jellyrust_core::IptvEpgProgramDto;
use reqwest::Client;
use sqlx::SqlitePool;

use crate::error::{AppError, AppResult};

const MAX_EPG_BYTES: usize = 28 * 1024 * 1024; // 28 MiB cap safe for 1 GB RAM STB

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEpgProgram {
    pub channel_id: String,
    pub start_ts: i64,
    pub stop_ts: i64,
    pub title: String,
}

/// Extracts `url-tvg="..."` or `x-tvg-url="..."` from the `#EXTM3U` header line of an M3U playlist.
pub fn extract_epg_url(m3u_content: &str) -> Option<String> {
    for raw_line in m3u_content.lines().take(5) {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if !line.starts_with("#EXTM3U") {
            continue;
        }
        for key in ["url-tvg=\"", "x-tvg-url=\""] {
            let lower = line.to_ascii_lowercase();
            if let Some(pos) = lower.find(key) {
                let rest = &line[pos + key.len()..];
                if let Some(end) = rest.find('"') {
                    // Some playlists list comma-separated EPG URLs; pick the first valid HTTP(S) URL.
                    for candidate in rest[..end].split(',') {
                        let u = candidate.trim();
                        if u.starts_with("http://") || u.starts_with("https://") {
                            return Some(u.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

/// Parses XMLTV timestamps such as `20261230130000 +0700` or `20261230060000` into Unix epoch seconds.
pub fn parse_xmltv_timestamp(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.len() < 14 {
        return None;
    }
    let dt_part = &trimmed[..14];
    let naive = NaiveDateTime::parse_from_str(dt_part, "%Y%m%d%H%M%S").ok()?;
    let tz_part = trimmed[14..].trim();
    if tz_part.len() >= 5 && (tz_part.starts_with('+') || tz_part.starts_with('-')) {
        let sign = if tz_part.starts_with('-') { -1 } else { 1 };
        let hours: i32 = tz_part[1..3].parse().ok()?;
        let mins: i32 = tz_part[3..5].parse().ok()?;
        let offset = FixedOffset::east_opt(sign * (hours * 3600 + mins * 60))?;
        return offset.from_local_datetime(&naive).single().map(|d| d.timestamp());
    }
    Some(Utc.from_utc_datetime(&naive).timestamp())
}

fn unescape_xml(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
}

fn extract_xml_attr(tag: &str, name: &str) -> Option<String> {
    let needle_dq = format!("{name}=\"");
    if let Some(pos) = tag.find(&needle_dq) {
        let rest = &tag[pos + needle_dq.len()..];
        let end = rest.find('"')?;
        return Some(unescape_xml(rest[..end].trim()));
    }
    let needle_sq = format!("{name}='");
    if let Some(pos) = tag.find(&needle_sq) {
        let rest = &tag[pos + needle_sq.len()..];
        let end = rest.find('\'')?;
        return Some(unescape_xml(rest[..end].trim()));
    }
    None
}

/// Lightweight single-pass XMLTV `<programme>` parser filtered to `allowed_channels` and `[window_start, window_end]`.
pub fn parse_xmltv_programmes(
    xml: &str,
    allowed_channels: &HashMap<String, String>,
    window_start_ts: i64,
    window_end_ts: i64,
) -> Vec<ParsedEpgProgram> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    let bytes = xml.as_bytes();

    while cursor < bytes.len() {
        let Some(rel_start) = xml[cursor..].find("<programme ") else {
            break;
        };
        let prog_start = cursor + rel_start;
        let Some(rel_tag_end) = xml[prog_start..].find('>') else {
            break;
        };
        let tag_end = prog_start + rel_tag_end;
        let open_tag = &xml[prog_start..=tag_end];

        let Some(rel_close) = xml[tag_end + 1..].find("</programme>") else {
            break;
        };
        let body_start = tag_end + 1;
        let body_end = body_start + rel_close;
        cursor = body_end + "</programme>".len();

        let Some(raw_ch) = extract_xml_attr(open_tag, "channel") else {
            continue;
        };
        let Some(canonical_tvg_id) = allowed_channels.get(&raw_ch.to_ascii_lowercase()) else {
            continue;
        };

        let Some(start_str) = extract_xml_attr(open_tag, "start") else {
            continue;
        };
        let Some(stop_str) = extract_xml_attr(open_tag, "stop") else {
            continue;
        };
        let (Some(start_ts), Some(stop_ts)) = (
            parse_xmltv_timestamp(&start_str),
            parse_xmltv_timestamp(&stop_str),
        ) else {
            continue;
        };

        if stop_ts <= window_start_ts || start_ts >= window_end_ts || stop_ts <= start_ts {
            continue;
        }

        let body = &xml[body_start..body_end];
        let Some(title_open_rel) = body.find("<title") else {
            continue;
        };
        let after_title = &body[title_open_rel..];
        let Some(gt_rel) = after_title.find('>') else {
            continue;
        };
        let title_content_start = &after_title[gt_rel + 1..];
        let Some(title_close_rel) = title_content_start.find("</title>") else {
            continue;
        };
        let title = unescape_xml(title_content_start[..title_close_rel].trim());
        if title.is_empty() {
            continue;
        }

        out.push(ParsedEpgProgram {
            channel_id: canonical_tvg_id.clone(),
            start_ts,
            stop_ts,
            title,
        });
    }

    out
}

/// Downloads an XMLTV EPG feed and stores only current & upcoming (~18h) programmes for channels
/// currently indexed in `iptv_channels`. Safe for 1 GB RAM STB.
pub async fn sync_epg_from_url(pool: &SqlitePool, epg_url: &str) -> AppResult<usize> {
    let known_rows: Vec<(String,)> = sqlx::query_as(
        "SELECT DISTINCT tvg_id FROM iptv_channels WHERE tvg_id IS NOT NULL AND tvg_id != ''",
    )
    .fetch_all(pool)
    .await?;

    if known_rows.is_empty() {
        return Ok(0);
    }

    let mut allowed: HashMap<String, String> = HashMap::with_capacity(known_rows.len());
    for (tvg_id,) in known_rows {
        allowed.insert(tvg_id.to_ascii_lowercase(), tvg_id);
    }

    let client = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .user_agent("JellyRust/0.1 (XMLTV EPG)")
        .build()
        .map_err(|e| AppError::Internal(format!("EPG HTTP client error: {e}")))?;

    let resp = client
        .get(epg_url)
        .send()
        .await
        .map_err(|e| AppError::BadRequest(format!("Gagal mengunduh EPG {epg_url}: {e}")))?;
    if !resp.status().is_success() {
        return Err(AppError::BadRequest(format!(
            "Server EPG membalas HTTP {}",
            resp.status()
        )));
    }
    if let Some(len) = resp.content_length() {
        if len as usize > MAX_EPG_BYTES {
            return Err(AppError::BadRequest(format!(
                "Ukuran EPG terlalu besar ({len} bytes > batas 28 MB)"
            )));
        }
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| AppError::BadRequest(format!("Gagal membaca body EPG: {e}")))?;
    if bytes.len() > MAX_EPG_BYTES {
        return Err(AppError::BadRequest(
            "Ukuran EPG melebihi batas 28 MB".into(),
        ));
    }
    let xml = String::from_utf8_lossy(&bytes).into_owned();
    drop(bytes);

    let now_ts = Utc::now().timestamp();
    let window_start = now_ts - 3600;
    let window_end = now_ts + 18 * 3600;

    let programmes = tokio::task::spawn_blocking(move || {
        parse_xmltv_programmes(&xml, &allowed, window_start, window_end)
    })
    .await
    .unwrap_or_default();

    let count = programmes.len();
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM iptv_epg WHERE stop_ts < ?")
        .bind(now_ts - 3600)
        .execute(&mut *tx)
        .await?;

    for p in &programmes {
        sqlx::query(
            r#"
            INSERT INTO iptv_epg (tvg_id, start_ts, stop_ts, title)
            VALUES (?, ?, ?, ?)
            ON CONFLICT(tvg_id, start_ts) DO UPDATE SET
                stop_ts = excluded.stop_ts,
                title = excluded.title
            "#,
        )
        .bind(&p.channel_id)
        .bind(p.start_ts)
        .bind(p.stop_ts)
        .bind(&p.title)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    crate::debug_log::push(
        "iptv",
        "INFO",
        format!("Sync EPG XMLTV selesai ({epg_url}): {count} jadwal acara tersimpan"),
    );

    Ok(count)
}

/// Returns a map of `tvg_id -> "HH:MM–HH:MM · <Title>"` for programmes currently airing.
pub async fn lookup_now_playing_map(
    pool: &SqlitePool,
    tvg_ids: &[String],
) -> AppResult<HashMap<String, String>> {
    let unique: Vec<String> = tvg_ids
        .iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if unique.is_empty() {
        return Ok(HashMap::new());
    }

    let now_ts = Utc::now().timestamp();
    let mut qb: sqlx::QueryBuilder<sqlx::Sqlite> = sqlx::QueryBuilder::new(
        "SELECT tvg_id, start_ts, stop_ts, title FROM iptv_epg WHERE start_ts <= ",
    );
    qb.push_bind(now_ts)
        .push(" AND stop_ts > ")
        .push_bind(now_ts)
        .push(" AND tvg_id IN (");
    let mut separated = qb.separated(", ");
    for id in &unique {
        separated.push_bind(id);
    }
    separated.push_unseparated(")");

    let rows: Vec<(String, i64, i64, String)> = qb.build_query_as().fetch_all(pool).await?;
    let mut out = HashMap::with_capacity(rows.len());
    for (tvg_id, start_ts, stop_ts, title) in rows {
        let s_hm = DateTime::from_timestamp(start_ts, 0)
            .map(|d| d.with_timezone(&Local).format("%H:%M").to_string())
            .unwrap_or_default();
        let e_hm = DateTime::from_timestamp(stop_ts, 0)
            .map(|d| d.with_timezone(&Local).format("%H:%M").to_string())
            .unwrap_or_default();
        let label = if !s_hm.is_empty() && !e_hm.is_empty() {
            format!("{s_hm}–{e_hm} · {title}")
        } else {
            title
        };
        out.insert(tvg_id, label);
    }
    Ok(out)
}

/// Returns current and upcoming EPG entries for a single channel's `tvg_id`.
pub async fn get_channel_epg(pool: &SqlitePool, tvg_id: &str) -> AppResult<Vec<IptvEpgProgramDto>> {
    let now_ts = Utc::now().timestamp();
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT start_ts, stop_ts, title FROM iptv_epg WHERE tvg_id = ? AND stop_ts > ? ORDER BY start_ts ASC LIMIT 12",
    )
    .bind(tvg_id)
    .bind(now_ts)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .filter_map(|(s, e, title)| {
            Some(IptvEpgProgramDto {
                start: DateTime::from_timestamp(s, 0)?,
                stop: DateTime::from_timestamp(e, 0)?,
                title,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_epg_url_and_parses_xmltv_programmes() {
        let m3u = r#"#EXTM3U url-tvg="https://raw.githubusercontent.com/dhasap/dhanytv/main/epg.xml" x-tvg-url="https://raw.githubusercontent.com/dhasap/dhanytv/main/epg.xml"
#EXTINF:-1 tvg-id="SCTV.id",SCTV
https://example.com/sctv.m3u8
"#;
        assert_eq!(
            extract_epg_url(m3u).as_deref(),
            Some("https://raw.githubusercontent.com/dhasap/dhanytv/main/epg.xml")
        );

        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<tv>
  <programme start="20261230120000 +0700" stop="20261230133000 +0700" channel="SCTV.id">
    <title lang="id">Liputan 6 Siang &amp; Berita</title>
  </programme>
  <programme start="20261230120000 +0700" stop="20261230133000 +0700" channel="UNKNOWN.xx">
    <title>Ignored</title>
  </programme>
</tv>"#;

        let mut allowed = HashMap::new();
        allowed.insert("sctv.id".to_string(), "SCTV.id".to_string());
        let win_start = parse_xmltv_timestamp("20261230110000 +0700").unwrap();
        let win_end = parse_xmltv_timestamp("20261230180000 +0700").unwrap();

        let progs = parse_xmltv_programmes(xml, &allowed, win_start, win_end);
        assert_eq!(progs.len(), 1);
        assert_eq!(progs[0].channel_id, "SCTV.id");
        assert_eq!(progs[0].title, "Liputan 6 Siang & Berita");
    }
}
