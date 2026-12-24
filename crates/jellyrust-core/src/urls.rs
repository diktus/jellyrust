/// Helper to construct canonical JellyRust media streaming, subtitle, and artwork URLs.
pub struct StreamUrls;

impl StreamUrls {
    fn normalize_base(base_url: &str) -> &str {
        base_url.trim_end_matches('/')
    }

    pub fn direct_stream(base_url: &str, item_id: &str, token: Option<&str>) -> String {
        let base = Self::normalize_base(base_url);
        match token {
            Some(tok) if !tok.is_empty() => {
                format!("{base}/Videos/{item_id}/stream?api_key={tok}")
            }
            _ => format!("{base}/Videos/{item_id}/stream"),
        }
    }

    pub fn hls_master(base_url: &str, item_id: &str, token: Option<&str>) -> String {
        let base = Self::normalize_base(base_url);
        match token {
            Some(tok) if !tok.is_empty() => {
                format!("{base}/Videos/{item_id}/master.m3u8?api_key={tok}")
            }
            _ => format!("{base}/Videos/{item_id}/master.m3u8"),
        }
    }

    pub fn subtitle_vtt(
        base_url: &str,
        item_id: &str,
        subtitle_id: &str,
        token: Option<&str>,
    ) -> String {
        let base = Self::normalize_base(base_url);
        match token {
            Some(tok) if !tok.is_empty() => {
                format!("{base}/Videos/{item_id}/Subtitles/{subtitle_id}/Stream.vtt?api_key={tok}")
            }
            _ => format!("{base}/Videos/{item_id}/Subtitles/{subtitle_id}/Stream.vtt"),
        }
    }

    pub fn item_primary_image(base_url: &str, item_id: &str, token: Option<&str>) -> String {
        let base = Self::normalize_base(base_url);
        match token {
            Some(tok) if !tok.is_empty() => {
                format!("{base}/Items/{item_id}/Images/Primary?api_key={tok}")
            }
            _ => format!("{base}/Items/{item_id}/Images/Primary"),
        }
    }

    pub fn series_primary_image(base_url: &str, series_id: &str, token: Option<&str>) -> String {
        let base = Self::normalize_base(base_url);
        match token {
            Some(tok) if !tok.is_empty() => {
                format!("{base}/Shows/{series_id}/Images/Primary?api_key={tok}")
            }
            _ => format!("{base}/Shows/{series_id}/Images/Primary"),
        }
    }
}
