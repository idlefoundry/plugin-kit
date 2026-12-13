//! The editor open count and the user's choice live in the plug-in's settings.

use super::{FORMAT, Settings, Table, check_format};
use toml_edit::Document;

const OPENS: &str = "star_prompt_opens";
const DISMISSED: &str = "star_prompt_dismissed";

/// What the editor knows about the star prompt after this open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarRecord {
    pub opens: u32,
    pub dismissed: bool,
}

impl Settings {
    /// Once per editor open, off the audio thread. Skip the prompt on `None`:
    /// the settings could not be read or the new count could not be saved.
    pub fn record_open(&self) -> Option<StarRecord> {
        self.change_with(|source| {
            let doc = self.star_document(source)?;
            let dismissed = dismissed(&doc)?;
            let opens = match doc.get(OPENS) {
                None => 0,
                Some(item) => item
                    .as_integer()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or("Invalid star prompt count")?,
            };
            if dismissed {
                return Ok((StarRecord { opens, dismissed }, None));
            }
            let opens = opens.saturating_add(1);
            let text = replace(&doc, OPENS, &opens.to_string())?;
            Ok((StarRecord { opens, dismissed }, Some(text)))
        })
        .ok()
    }

    /// Recheck just before showing, without counting another open or taking
    /// the writer lock. A missing, unreadable or invalid file suppresses the prompt.
    pub fn is_star_prompt_dismissed(&self) -> bool {
        let Ok(Some(table)) = self.read() else {
            return true;
        };
        check_format(&table).is_err() || dismissed(&table).unwrap_or(true)
    }

    /// Save either button's dismissal under the settings lock. A concurrent
    /// editor counting opens never writes this key.
    pub fn dismiss_star_prompt(&self) -> Result<(), String> {
        self.change_with(|source| {
            let doc = self.star_document(source)?;
            if dismissed(&doc)? {
                return Ok(((), None));
            }
            Ok(((), Some(replace(&doc, DISMISSED, "true")?)))
        })
    }

    fn star_document<'a>(&self, source: Option<&'a str>) -> Result<Document<&'a str>, String> {
        // A writable directory can allow replacing even a read-only file.
        if source.is_some() {
            let file = std::fs::File::options()
                .write(true)
                .open(self.path())
                .map_err(|e| e.to_string())?;
            if file
                .metadata()
                .map_err(|e| e.to_string())?
                .permissions()
                .readonly()
            {
                return Err("Read-only settings".into());
            }
        }
        let doc = Document::parse(source.unwrap_or_default()).map_err(|e| e.to_string())?;
        check_format(doc.as_table())?;
        Ok(doc)
    }
}

fn dismissed(doc: &Table) -> Result<bool, String> {
    match doc.get(DISMISSED) {
        None => Ok(false),
        Some(item) => item
            .as_bool()
            .ok_or_else(|| "Invalid star prompt dismissal".into()),
    }
}

/// Replace just the scalar's original bytes, keeping even unknown keys' spelling
/// and comments. A new root key must precede any table header.
fn replace(doc: &Document<&str>, key: &str, value: &str) -> Result<String, String> {
    let mut text = doc.raw().to_string();
    if let Some(item) = doc.get(key) {
        let span = item.span().ok_or("Missing star setting position")?;
        text.replace_range(span, value);
    } else {
        let start = text
            .strip_prefix('\u{feff}')
            .map_or(0, |_| '\u{feff}'.len_utf8());
        text.insert_str(start, &format!("{key} = {value}\n"));
    }
    if doc.raw().is_empty() {
        text.insert_str(0, &format!("format = {FORMAT}\n"));
    }
    Ok(text)
}
