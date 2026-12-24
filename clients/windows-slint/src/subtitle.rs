/// Lightweight pure-Rust WebVTT cue parser for live subtitle overlay rendering on Slint VideoStage.
#[derive(Debug, Clone)]
pub struct SubtitleCue {
    pub start_secs: f64,
    pub end_secs: f64,
    pub text: String,
}

fn parse_timestamp(raw: &str) -> Option<f64> {
    let clean = raw.trim().split_whitespace().next()?.replace(',', ".");
    let parts: Vec<&str> = clean.split(':').collect();
    match parts.len() {
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let s: f64 = parts[2].parse().ok()?;
            Some(h * 3600.0 + m * 60.0 + s)
        }
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let s: f64 = parts[1].parse().ok()?;
            Some(m * 60.0 + s)
        }
        _ => None,
    }
}

pub fn parse_webvtt(vtt: &str) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    let normalized = vtt.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i].trim();
        if let Some((lhs, rhs)) = line.split_once("-->") {
            if let (Some(start), Some(end)) = (parse_timestamp(lhs), parse_timestamp(rhs)) {
                i += 1;
                let mut text_lines = Vec::new();
                while i < lines.len() && !lines[i].trim().is_empty() {
                    text_lines.push(lines[i].trim());
                    i += 1;
                }
                if !text_lines.is_empty() {
                    cues.push(SubtitleCue {
                        start_secs: start,
                        end_secs: end,
                        text: text_lines.join("\n"),
                    });
                }
                continue;
            }
        }
        i += 1;
    }

    cues
}

pub fn active_cue_text(cues: &[SubtitleCue], position_secs: f64) -> String {
    cues.iter()
        .find(|c| position_secs >= c.start_secs && position_secs <= c.end_secs)
        .map(|c| c.text.clone())
        .unwrap_or_default()
}
