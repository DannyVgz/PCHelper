#[derive(Clone, Debug, PartialEq)]
pub struct MediaSessionInfo {
    pub source_id: String,
    pub source_label: String,
    pub title: String,
    pub artist: String,
    pub is_playing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MusicSnapshot {
    pub sources: Vec<String>,
    pub selected_source: String,
    pub title: String,
    pub artist: String,
    pub source_label: String,
    pub is_playing: bool,
    pub has_session: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaAction {
    PlayPause,
    Next,
    Previous,
}

/// Maps raw OS media source IDs (`Spotify.exe`, `chrome.exe`, `vlc.exe`, etc.) to friendly labels.
pub fn friendly_source_name(source_id: &str) -> String {
    let trimmed = source_id.trim();
    if trimmed.is_empty() {
        return "Media".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("spotify") {
        return "Spotify".to_string();
    }
    if lower.contains("chrome") {
        return "Chrome".to_string();
    }
    if lower.contains("msedge") || lower.contains("edge") {
        return "Edge".to_string();
    }
    if lower.contains("firefox") {
        return "Firefox".to_string();
    }
    if lower.contains("brave") {
        return "Brave".to_string();
    }
    if lower.contains("vlc") {
        return "VLC".to_string();
    }
    if lower.contains("zune") || lower.contains("mediaplayer") {
        return "Media Player".to_string();
    }

    let base = trimmed
        .split('!')
        .next()
        .unwrap_or(trimmed)
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed);
    let no_ext = base.strip_suffix(".exe").unwrap_or(base);
    let clean = no_ext.rsplit('.').next().unwrap_or(no_ext);
    clean
        .split('_')
        .next()
        .unwrap_or(clean)
        .trim()
        .to_string()
}

/// Builds a `MusicSnapshot` choosing `preferred_source` ("Auto" or a source label).
pub fn select_music_snapshot(
    sessions: &[MediaSessionInfo],
    preferred_source: &str,
) -> MusicSnapshot {
    let mut sources = vec!["Auto".to_string()];
    for s in sessions {
        if !sources.contains(&s.source_label) {
            sources.push(s.source_label.clone());
        }
    }

    let chosen = if preferred_source != "Auto" {
        sessions
            .iter()
            .find(|s| s.source_label.eq_ignore_ascii_case(preferred_source))
            .or_else(|| sessions.iter().find(|s| s.is_playing))
            .or_else(|| sessions.first())
    } else {
        sessions
            .iter()
            .find(|s| s.is_playing)
            .or_else(|| sessions.first())
    };

    if let Some(s) = chosen {
        MusicSnapshot {
            sources,
            selected_source: preferred_source.to_string(),
            title: if s.title.is_empty() {
                "Unknown Title".to_string()
            } else {
                s.title.clone()
            },
            artist: s.artist.clone(),
            source_label: s.source_label.clone(),
            is_playing: s.is_playing,
            has_session: true,
        }
    } else {
        MusicSnapshot {
            sources,
            selected_source: preferred_source.to_string(),
            title: "Nothing playing".to_string(),
            artist: "Play Spotify, browser audio, or a local file".to_string(),
            source_label: "None".to_string(),
            is_playing: false,
            has_session: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_source_name_maps_common_apps() {
        assert_eq!(friendly_source_name("Spotify.exe"), "Spotify");
        assert_eq!(friendly_source_name("chrome.exe"), "Chrome");
        assert_eq!(friendly_source_name("vlc.exe"), "VLC");
        assert_eq!(
            friendly_source_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            "Media Player"
        );
    }

    #[test]
    fn select_music_snapshot_prefers_selected_or_playing_session() {
        let sessions = vec![
            MediaSessionInfo {
                source_id: "chrome.exe".into(),
                source_label: "Chrome".into(),
                title: "Video.mp4".into(),
                artist: "Local".into(),
                is_playing: false,
            },
            MediaSessionInfo {
                source_id: "Spotify.exe".into(),
                source_label: "Spotify".into(),
                title: "Track One".into(),
                artist: "Artist A".into(),
                is_playing: true,
            },
        ];

        let auto = select_music_snapshot(&sessions, "Auto");
        assert_eq!(auto.source_label, "Spotify");
        assert_eq!(auto.title, "Track One");
        assert!(auto.is_playing);

        let chrome = select_music_snapshot(&sessions, "Chrome");
        assert_eq!(chrome.source_label, "Chrome");
        assert_eq!(chrome.title, "Video.mp4");
        assert!(!chrome.is_playing);
    }
}
