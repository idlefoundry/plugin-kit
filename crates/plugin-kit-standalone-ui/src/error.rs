use plugin_kit_standalone::Snapshot;

/// Track the current issue across polls. Errors take precedence over warnings.
#[derive(Debug, Default)]
pub struct Alerts {
    last: Option<String>,
}

impl Alerts {
    /// Report an issue once until it changes or clears.
    pub fn update<'a>(&mut self, snapshot: &'a Snapshot) -> Option<&'a str> {
        let issue = snapshot.error.as_deref().or(snapshot.warning.as_deref());
        if self.last.as_deref() == issue {
            return None;
        }
        self.last = issue.map(str::to_owned);
        issue
    }
}

/// Plain text for a fatal error window and its console fallback. The editor
/// chooses the font, layout and window system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorDialog {
    pub title: String,
    pub heading: String,
    pub lines: Vec<String>,
    pub console: String,
}

impl ErrorDialog {
    /// Wrap even unbroken device names at character boundaries. Supply a
    /// predicate measuring a proposed line in the renderer's own units.
    pub fn new(app: &str, message: &str, mut fits: impl FnMut(&str) -> bool) -> Self {
        let mut lines = Vec::new();
        let mut line = String::new();
        for c in message.chars() {
            if c == '\n' {
                lines.push(std::mem::take(&mut line));
            } else if !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}') {
                line.push(c);
                if !fits(&line) && line.len() > c.len_utf8() {
                    line.pop();
                    lines.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
        }
        if !line.is_empty() || lines.is_empty() {
            lines.push(line);
        }
        Self {
            title: format!("{app} — error"),
            heading: format!("{app} could not finish"),
            lines,
            console: format!("{app}: {message}"),
        }
    }

    /// Escape plain text for an SVG text node, including a renderer's heading.
    pub fn svg_text(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_unicode_and_escapes_device_names_only_for_display() {
        let message = "é鍵<&>\r\n\nusb\0\u{ffff}";
        let dialog = ErrorDialog::new("Audio", message, |s| s.chars().count() <= 3);
        assert_eq!(dialog.lines, ["é鍵<", "&>", "", "usb"]);
        assert_eq!(dialog.console, format!("Audio: {message}"));
        assert_eq!(
            ErrorDialog::svg_text("A < B & C > D"),
            "A &lt; B &amp; C &gt; D"
        );
    }

    #[test]
    fn empty_and_overwide_messages_still_have_a_line() {
        assert_eq!(ErrorDialog::new("", "", |_| false).lines, [""]);
        assert_eq!(ErrorDialog::new("", "漢字", |_| false).lines, ["漢", "字"]);
    }
}
