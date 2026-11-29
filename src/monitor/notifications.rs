#[derive(Clone, Debug, PartialEq)]
pub struct NotificationItem {
    pub app_name: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NotificationsSnapshot {
    pub count: usize,
    pub items: Vec<NotificationItem>,
    pub status_note: Option<String>,
}

impl NotificationsSnapshot {
    pub fn empty(note: Option<String>) -> Self {
        Self {
            count: 0,
            items: Vec::new(),
            status_note: note,
        }
    }
}

/// Extracts the first two `<text>` values from a Windows toast XML payload.
pub fn parse_toast_xml(xml: &str) -> (String, String) {
    let mut texts = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<text") {
        let after_tag = &rest[start..];
        let Some(gt) = after_tag.find('>') else {
            break;
        };
        let content_start = &after_tag[gt + 1..];
        let Some(end) = content_start.find("</text>") else {
            break;
        };
        let raw = unescape_xml(content_start[..end].trim());
        if !raw.is_empty() {
            texts.push(raw);
            if texts.len() >= 2 {
                break;
            }
        }
        rest = &content_start[end + 7..];
    }

    let title = texts.first().cloned().unwrap_or_default();
    let body = texts.get(1).cloned().unwrap_or_default();
    (title, body)
}

fn unescape_xml(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// Simplifies Windows NotificationHandler `PrimaryId` into a readable app name.
pub fn format_handler_name(primary_id: &str) -> String {
    let trimmed = primary_id.trim();
    if trimmed.is_empty() {
        return "System".to_string();
    }
    let without_bang = trimmed.split('!').next().unwrap_or(trimmed);
    let last_segment = without_bang.rsplit('.').next().unwrap_or(without_bang);
    let clean = last_segment
        .split('_')
        .next()
        .unwrap_or(last_segment)
        .trim();
    if clean.is_empty() {
        trimmed.to_string()
    } else {
        clean.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_toast_xml_extracts_title_and_body() {
        let xml = r#"<toast><visual><binding template="ToastGeneric"><text id="1">Build &amp; Test</text><text id="2">All checks passed</text></binding></visual></toast>"#;
        let (title, body) = parse_toast_xml(xml);
        assert_eq!(title, "Build & Test");
        assert_eq!(body, "All checks passed");
    }

    #[test]
    fn format_handler_name_cleans_app_ids() {
        assert_eq!(
            format_handler_name("Microsoft.Windows.Explorer"),
            "Explorer"
        );
        assert_eq!(
            format_handler_name("Microsoft.ScreenSketch_8wekyb3d8bbwe!App"),
            "ScreenSketch"
        );
        assert_eq!(format_handler_name(""), "System");
    }
}
