use fancy_regex::Regex;
use sha2::{Digest, Sha256};
use std::{ops::Range, sync::LazyLock};
use crate::platform_input::{text_boundary, Selection};

static FENCES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:\A|(?<=[\r\n]))[ \t]{0,3}(?<marker>\x60{3,}|~{3,})(?<rest>[^\r\n]*)(?:\r\n|[\r\n]|$)",
    )
    .unwrap()
});
static LITERALS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?<ticks>\x60+)[^\r\n]*?\k<ticks>|https?://[^\s<>]+",
        r"|(?<!\w)(?:[A-Za-z]:[\\/]|/|\./|\.\./)[\w./\\-]+",
        r"|\b[\w-]+(?:[./][\w-]+)*\.(?:py|js|ts|tsx|jsx|json|toml|yaml|yml|md|txt|css|html|sql|sh)\b",
        r"|!?\[[^\]\r\n]+\]\([^)\r\n]+\)"
    )).unwrap()
});

pub struct Checkpoint {
    applied: Range<usize>,
    digest: [u8; 32],
}

impl Checkpoint {
    pub fn new(start: usize, prefix: &str) -> Self {
        Self {
            applied: start..prefix.len(),
            digest: Sha256::digest(prefix.as_bytes()).into(),
        }
    }
}

pub fn select(
    text: &str,
    selection: Option<&Selection>,
    checkpoint: Option<&Checkpoint>,
) -> Option<Range<usize>> {
    let Some(selection) = selection else {
        return Some(0..text.len());
    };
    let range = &selection.range;
    if range.start > range.end
        || !text_boundary(text, range.start)
        || !text_boundary(text, range.end)
    {
        return None;
    }
    if !range.is_empty() {
        return Some(range.clone());
    }
    let caret = range.start;
    if let Some(checkpoint) = checkpoint {
        let end = checkpoint.applied.end;
        if end <= caret
            && text_boundary(text, end)
            && Sha256::digest(text[..end].as_bytes()).as_slice() == checkpoint.digest
        {
            if end < caret {
                return Some(end..caret);
            }
            if text_boundary(text, checkpoint.applied.start) {
                return Some(checkpoint.applied.clone());
            }
        }
    }
    let start = text[..caret]
        .rfind(['\r', '\n'])
        .map_or(0, |separator| separator + 1);
    let end = text[caret..]
        .find(['\r', '\n'])
        .map_or(text.len(), |separator| caret + separator);
    Some(start..end)
}

pub fn preserves_literals(text: &str, range: &Range<usize>) -> bool {
    if range.start == 0 && range.end == text.len() {
        return true;
    }
    let splits = |first, last| {
        (first < range.start && range.start < last) || (first < range.end && range.end < last)
    };
    let mut open: Option<(usize, &str)> = None;
    for fence in FENCES.captures_iter(text) {
        let Ok(fence) = fence else {
            return false;
        };
        let matched = fence.get(0).unwrap();
        let marker = fence.name("marker").unwrap().as_str();
        if let Some((start, opening)) = open {
            if marker.as_bytes()[0] == opening.as_bytes()[0]
                && marker.len() >= opening.len()
                && fence.name("rest").unwrap().as_str().trim().is_empty()
            {
                if splits(start, matched.end()) {
                    return false;
                }
                open = None;
            }
        } else {
            open = Some((matched.start(), marker));
        }
    }
    if open.is_some_and(|(start, _)| splits(start, text.len())) {
        return false;
    }
    LITERALS
        .find_iter(text)
        .all(|literal| literal.is_ok_and(|literal| !splits(literal.start(), literal.end())))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use crate::platform_input::Source;

    #[test]
    fn selection_and_verified_checkpoint_precede_the_paragraph() {
        let draft = "First line.\r\nCurrent line.\r\nLater.";
        let caret = draft.find("\r\nLater").unwrap();
        let current = draft.find("Current").unwrap();
        let selection = Selection {
            range: caret..caret,
            #[cfg(windows)]
            source: Source::Native,
        };
        let checkpoint = Checkpoint::new(current, &draft[..current + 3]);
        assert_eq!(select(draft, None, Some(&checkpoint)), Some(0..draft.len()));
        assert_eq!(select(draft, Some(&selection), None), Some(current..caret));
        assert_eq!(
            select(draft, Some(&selection), Some(&checkpoint)),
            Some(current + 3..caret)
        );
        let changed = draft.replacen("First", "Other", 1);
        assert_eq!(
            select(&changed, Some(&selection), Some(&checkpoint)),
            Some(current..caret)
        );
        let selected = Selection {
            range: current..current + 2,
            #[cfg(windows)]
            source: Source::Uia,
        };
        assert_eq!(
            select(draft, Some(&selected), Some(&checkpoint)),
            Some(current..current + 2)
        );
        let before = Selection {
            range: 0..0,
            #[cfg(windows)]
            source: Source::Native,
        };
        assert_eq!(
            select(draft, Some(&before), Some(&checkpoint)),
            Some(0..draft.find('\r').unwrap())
        );
        let position = checkpoint.applied.end;
        let at_checkpoint = Selection {
            range: position..position,
            #[cfg(windows)]
            source: Source::Native,
        };
        assert_eq!(
            select(draft, Some(&at_checkpoint), Some(&checkpoint)),
            Some(current..position)
        );
    }

    #[test]
    fn repeated_shortcut_can_refine_the_same_whole_draft() {
        let applied = "First paragraph.\r\nSecond paragraph.";
        let checkpoint = Checkpoint::new(0, applied);
        let caret = applied.len();
        let selection = Selection {
            range: caret..caret,
            #[cfg(windows)]
            source: Source::Uia,
        };
        assert_eq!(
            select(applied, Some(&selection), Some(&checkpoint)),
            Some(0..caret)
        );

        let extended = format!("{applied} A new sentence.");
        let end = extended.len();
        let selection = Selection {
            range: end..end,
            #[cfg(windows)]
            source: Source::Uia,
        };
        assert_eq!(
            select(&extended, Some(&selection), Some(&checkpoint)),
            Some(caret..end)
        );
    }

    #[test]
    fn repeated_shortcut_uses_the_paragraph_if_the_applied_start_splits_crlf() {
        let applied = "First.\r\nSecond.";
        let start = applied.find('\n').unwrap();
        let caret = applied.len();
        let checkpoint = Checkpoint::new(start, applied);
        let selection = Selection {
            range: caret..caret,
            #[cfg(windows)]
            source: Source::Uia,
        };
        assert_eq!(
            select(applied, Some(&selection), Some(&checkpoint)),
            Some(start + 1..caret)
        );
    }

    #[test]
    fn rejects_ranges_cutting_code_fences_links_and_paths() {
        let draft = "Intro\r\n~~~\r\nprotected\r\n~~~\r\nSee [docs](https://example.test/manual) at ./settings.txt";
        for literal in ["protected", "docs", "example", "settings"] {
            let start = draft.find(literal).unwrap();
            assert!(!preserves_literals(draft, &(start..start + 1)));
        }
        assert!(preserves_literals(draft, &(0..draft.len())));
    }
}
