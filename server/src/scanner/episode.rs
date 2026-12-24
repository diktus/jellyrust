use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEpisode {
    pub series_name: String,
    pub season_number: i32,
    pub episode_number: i32,
    pub episode_title: Option<String>,
}

const NOISE_TAGS: &[&str] = &[
    "2160p", "1080p", "720p", "480p", "4k", "hdr", "uhd", "dv", "bluray", "bdrip", "webrip",
    "web-dl", "webdl", "web-hd", "webhd", "hdtv", "amzn", "nf", "x264", "x265", "h264", "h265",
    "hevc", "av1", "aac", "aac5", "eac3", "ac3", "dd5", "dd+5", "dts", "atmos", "10bit", "6ch",
    "pahe", "yts", "hardsub", "multi",
];

/// Strips backup/sync version suffixes like `-v2026-07-24-020854-925` or `-v2026-07-24-020854`.
pub fn strip_backup_version_suffix(input: &str) -> &str {
    if let Some(idx) = input.rfind("-v") {
        let suffix = &input[idx + 2..];
        let parts: Vec<&str> = suffix.split('-').collect();
        if parts.len() >= 4
            && parts[0].len() == 4
            && parts[1].len() == 2
            && parts[2].len() == 2
            && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        {
            return &input[..idx];
        }
    }
    input
}

/// Strips leading release-group prefixes in square brackets, e.g. `[DLNime.web.id] Spider-Man...`.
pub fn strip_leading_bracket_tags(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_start();
        if let Some(rest) = trimmed.strip_prefix('[') {
            if let Some(end) = rest.find(']') {
                s = &rest[end + 1..];
                continue;
            }
        }
        return trimmed;
    }
}

fn clean_title_fragment(raw: &str) -> String {
    let base = strip_leading_bracket_tags(strip_backup_version_suffix(raw));
    let replaced = base.replace(['.', '_'], " ");
    let mut words = Vec::new();
    for token in replaced.split_whitespace() {
        let trimmed = token.trim_matches(|c: char| matches!(c, '-' | '[' | ']' | '(' | ')'));
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if NOISE_TAGS.contains(&lower.as_str()) {
            break;
        }
        words.push(trimmed);
    }
    words.join(" ").trim_matches('-').trim().to_string()
}

/// Detects `S01E02` / `s1e2` or `1x02` token inside a filename stem.
/// Returns `(prefix, season, episode, suffix)`.
fn parse_sxxexx_or_nxnn(stem: &str) -> Option<(&str, i32, i32, &str)> {
    let bytes = stem.as_bytes();
    let len = bytes.len();

    // Pattern 1: S<digits>E<digits> (case-insensitive)
    for i in 0..len {
        if matches!(bytes[i], b's' | b'S')
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
        {
            let mut j = i + 1;
            let s_start = j;
            while j < len && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > s_start && j < len && matches!(bytes[j], b'e' | b'E') {
                let s_num: i32 = stem[s_start..j].parse().ok()?;
                j += 1;
                let e_start = j;
                while j < len && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > e_start {
                    let e_num: i32 = stem[e_start..j].parse().ok()?;
                    return Some((&stem[..i], s_num, e_num, &stem[j..]));
                }
            }
        }
    }

    // Pattern 2: <digits>x<digits> (e.g. `1x04`, `02x12`)
    for i in 0..len {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let mut j = i;
            while j < len && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i && j < len && matches!(bytes[j], b'x' | b'X') {
                let s_num: i32 = stem[i..j].parse().ok()?;
                let x_idx = j;
                j += 1;
                let e_start = j;
                while j < len && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > e_start && (j == len || !bytes[j].is_ascii_alphanumeric()) {
                    let e_num: i32 = stem[e_start..j].parse().ok()?;
                    // Guard against resolutions like `1920x1080`
                    if s_num <= 99 && e_num <= 999 && (x_idx - i) <= 2 {
                        return Some((&stem[..i], s_num, e_num, &stem[j..]));
                    }
                }
            }
        }
    }

    None
}

/// Checks if a directory name looks like `Season 1`, `Season 02`, `S01`, or `Specials`.
fn parse_season_folder(name: &str) -> Option<i32> {
    let lower = name.trim().to_lowercase();
    if lower == "specials" {
        return Some(0);
    }
    if let Some(rest) = lower.strip_prefix("season") {
        let digits: String = rest
            .trim_start_matches(|c: char| c.is_whitespace() || c == '_' || c == '-' || c == '.')
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !digits.is_empty() {
            return digits.parse::<i32>().ok();
        }
    }
    if let Some(rest) = lower.strip_prefix('s') {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            return rest.parse::<i32>().ok();
        }
    }
    None
}

/// Parses TV Series / Season / Episode metadata from both filename and parent directory hierarchy.
pub fn parse_episode_info(file_path: &Path, library_root: &Path) -> Option<ParsedEpisode> {
    let stem = file_path.file_stem()?.to_str()?;

    let parent_name = file_path
        .parent()
        .and_then(|p| if p != library_root { p.file_name() } else { None })
        .and_then(|s| s.to_str());
    let grandparent_name = file_path
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| if p != library_root { p.file_name() } else { None })
        .and_then(|s| s.to_str());

    let folder_season = parent_name.and_then(parse_season_folder);

    if let Some((prefix, season, episode, suffix)) = parse_sxxexx_or_nxnn(stem) {
        let prefix_clean = clean_title_fragment(prefix);
        let series_name = if !prefix_clean.is_empty() {
            prefix_clean
        } else if folder_season.is_some() {
            grandparent_name
                .map(clean_title_fragment)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Unknown Series".into())
        } else {
            parent_name
                .map(clean_title_fragment)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Unknown Series".into())
        };

        let ep_title = {
            let cleaned = clean_title_fragment(suffix);
            if cleaned.is_empty() {
                None
            } else {
                Some(cleaned)
            }
        };

        return Some(ParsedEpisode {
            series_name,
            season_number: season,
            episode_number: episode,
            episode_title: ep_title,
        });
    }

    // Fallback: File inside a `Series/Season N/Episode 03 - Title.mp4` folder
    if let Some(season_num) = folder_season {
        let lower = stem.to_lowercase();
        let ep_digits: Option<i32> = if let Some(rest) = lower
            .strip_prefix("episode")
            .or_else(|| lower.strip_prefix("ep"))
            .or_else(|| lower.strip_prefix('e'))
        {
            let digits: String = rest
                .trim_start_matches(|c: char| !c.is_ascii_digit())
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            digits.parse::<i32>().ok()
        } else {
            let digits: String = stem.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<i32>().ok()
        };

        if let Some(ep_num) = ep_digits {
            let series_name = grandparent_name
                .map(clean_title_fragment)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Unknown Series".into());
            let title_clean = clean_title_fragment(stem);
            return Some(ParsedEpisode {
                series_name,
                season_number: season_num,
                episode_number: ep_num,
                episode_title: if title_clean.is_empty() {
                    None
                } else {
                    Some(title_clean)
                },
            });
        }
    }

    None
}

/// Parses a movie filename or folder name into `(clean_title, optional_release_year)`,
/// stripping backup timestamps (`-vYYYY-MM-DD-...`), leading bracket release tags (`[DLNime.web.id]`),
/// and codec/quality suffixes (`1080p`, `WEB-DL`, `AAC`, `Pahe.in`, etc.).
pub fn parse_movie_title_and_year(raw_title: &str) -> (String, Option<u16>) {
    let base = strip_leading_bracket_tags(strip_backup_version_suffix(raw_title));
    let normalized = base.replace(['.', '_'], " ");
    let mut words: Vec<String> = Vec::new();
    let mut year: Option<u16> = None;

    for token in normalized.split_whitespace() {
        let trimmed = token.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']'));
        if trimmed.is_empty() {
            continue;
        }
        // Preserve standalone hyphen between words (e.g. `Now You See Me - Now You Don't`)
        if trimmed == "-" {
            if !words.is_empty() && words.last().map(|s| s.as_str()) != Some("-") {
                words.push("-".into());
            }
            continue;
        }
        let lower = trimmed.to_lowercase();
        let lower_clean = lower.trim_matches('-');
        if NOISE_TAGS.contains(&lower_clean) {
            break;
        }
        if !words.is_empty()
            && trimmed.len() == 4
            && trimmed.chars().all(|c| c.is_ascii_digit())
            && (trimmed.starts_with("19") || trimmed.starts_with("20"))
        {
            year = trimmed.parse::<u16>().ok();
            break;
        }
        words.push(trimmed.to_string());
    }

    while words.last().map(|s| s.as_str()) == Some("-") {
        words.pop();
    }

    let clean = words.join(" ").trim().to_string();
    let final_title = if clean.is_empty() {
        base.replace(['.', '_'], " ").trim().to_string()
    } else {
        clean
    };
    (final_title, year)
}

/// Formats a clean display title for a movie (e.g. `F1 (2025)` or `Spider-Man Brand New Day (2026)`).
pub fn format_movie_display_title(raw_title: &str) -> String {
    let (title, year) = parse_movie_title_and_year(raw_title);
    match year {
        Some(y) => format!("{title} ({y})"),
        None => title,
    }
}

/// Produces a punctuation/case-insensitive canonical deduplication key for movies
/// (e.g. `Now You See Me - Now You Don't (2025)` and `Now.You.See.Me.Now.You.Dont.2025.1080p...`
/// both normalize to `nowyouseemenowyoudont::2025`).
pub fn movie_dedup_key(raw_title: &str) -> String {
    let (title, year) = parse_movie_title_and_year(raw_title);
    let norm: String = title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect();
    match year {
        Some(y) => format!("{norm}::{y}"),
        None => norm,
    }
}

/// Cleans a movie or generic title for public metadata/artwork search (strips year, quality tags).
pub fn clean_search_title(raw_title: &str) -> String {
    parse_movie_title_and_year(raw_title).0
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{clean_search_title, parse_episode_info};

    #[test]
    fn parses_standard_sxxexx_filename() {
        let root = Path::new("/media/shows");
        let file = Path::new("/media/shows/Breaking.Bad.S02E05.Breakage.1080p.WEB-DL.mkv");
        let parsed = parse_episode_info(file, root).unwrap();
        assert_eq!(parsed.series_name, "Breaking Bad");
        assert_eq!(parsed.season_number, 2);
        assert_eq!(parsed.episode_number, 5);
        assert_eq!(parsed.episode_title.as_deref(), Some("Breakage"));
    }

    #[test]
    fn parses_nested_season_directory_and_nxnn() {
        let root = Path::new("/media/shows");
        let file = Path::new("/media/shows/Severance/Season 01/S01E03 - In Perpetuity.mp4");
        let parsed = parse_episode_info(file, root).unwrap();
        assert_eq!(parsed.series_name, "Severance");
        assert_eq!(parsed.season_number, 1);
        assert_eq!(parsed.episode_number, 3);
        assert_eq!(parsed.episode_title.as_deref(), Some("In Perpetuity"));

        let file2 = Path::new("/media/shows/Frieren/Season 1/1x04 - Land Where Souls Rest.mkv");
        let parsed2 = parse_episode_info(file2, root).unwrap();
        assert_eq!(parsed2.series_name, "Frieren");
        assert_eq!(parsed2.season_number, 1);
        assert_eq!(parsed2.episode_number, 4);
    }

    #[test]
    fn does_not_confuse_resolution_1920x1080_with_episode() {
        let root = Path::new("/media/movies");
        let file = Path::new("/media/movies/Inception.2010.1920x1080.mp4");
        assert!(parse_episode_info(file, root).is_none());
        assert_eq!(clean_search_title("Inception.2010.1920x1080"), "Inception");
    }
}
