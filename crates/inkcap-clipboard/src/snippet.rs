use chrono::{DateTime, Local};

use crate::model::Snippet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandedSnippet {
    pub text: String,
    pub cursor_back_steps: usize,
}

/// Expand dynamic placeholders (`{clipboard}`, `{date}`, `{time}`, `{cursor}`).
pub fn expand_snippet_content(
    template: &str,
    clipboard_text: &str,
    now: DateTime<Local>,
) -> ExpandedSnippet {
    let date = now.format("%Y-%m-%d").to_string();
    let time = now.format("%H:%M:%S").to_string();

    let replaced = template
        .replace("{clipboard}", clipboard_text)
        .replace("{date}", &date)
        .replace("{time}", &time);

    if let Some(pos) = replaced.find("{cursor}") {
        let before = &replaced[..pos];
        let after = &replaced[pos + "{cursor}".len()..].replace("{cursor}", "");
        let cursor_back_steps = after.chars().count();
        let mut text = String::with_capacity(before.len() + after.len());
        text.push_str(before);
        text.push_str(&after);
        ExpandedSnippet {
            text,
            cursor_back_steps,
        }
    } else {
        ExpandedSnippet {
            text: replaced,
            cursor_back_steps: 0,
        }
    }
}

/// Fixed-capacity sliding character buffer for global snippet keyword matching.
#[derive(Debug, Default)]
pub struct KeywordMatcher {
    buffer: String,
    max_chars: usize,
}

impl KeywordMatcher {
    pub fn new(max_chars: usize) -> Self {
        Self {
            buffer: String::new(),
            max_chars: max_chars.max(16),
        }
    }

    pub fn push_str(&mut self, s: &str) {
        self.buffer.push_str(s);
        let len = self.buffer.chars().count();
        if len > self.max_chars {
            let drop_n = len - self.max_chars;
            if let Some((byte_idx, _)) = self.buffer.char_indices().nth(drop_n) {
                self.buffer.drain(..byte_idx);
            }
        }
    }

    pub fn backspace(&mut self) {
        self.buffer.pop();
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
    }

    pub fn buffer(&self) -> &str {
        &self.buffer
    }

    /// Match the longest non-empty keyword that is a suffix of the typed buffer.
    pub fn find_match<'a>(&self, snippets: &'a [Snippet]) -> Option<&'a Snippet> {
        if self.buffer.is_empty() {
            return None;
        }
        snippets
            .iter()
            .filter(|s| {
                let kw = s.keyword.trim();
                !kw.is_empty() && self.buffer.ends_with(kw)
            })
            .max_by_key(|s| s.keyword.trim().chars().count())
    }
}
