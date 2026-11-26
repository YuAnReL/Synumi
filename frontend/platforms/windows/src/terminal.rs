use crate::{control, Error, Result, MAX_TEXT};
use windows::Win32::UI::Accessibility::*;

pub(crate) fn read_selection(element: &IUIAutomationElement, pid: u32) -> Result<String> {
    if unsafe { element.CurrentIsPassword() }?.as_bool() {
        return Err(Error::Protected);
    }
    if unsafe { element.CurrentProcessId() }? as u32 != pid
        || unsafe { element.CurrentControlType() }? != UIA_TextControlTypeId
        || !unsafe { element.CurrentIsEnabled() }?.as_bool()
        || unsafe { element.CurrentIsOffscreen() }?.as_bool()
    {
        return Err(Error::Unsupported);
    }
    let pattern = control::pattern::<IUIAutomationTextPattern>(element, UIA_TextPatternId)?
        .ok_or(Error::Unsupported)?;
    let selection = control::single_selection(&pattern)?;
    let raw = control::text(unsafe { selection.GetText((MAX_TEXT + 1) as i32) }?)?;
    if raw.trim().is_empty() || !control::limited(&raw) {
        return Err(Error::Unsupported);
    }
    Ok(raw)
}

pub(crate) fn remove_padding(raw: String) -> String {
    if !raw.contains('\n') {
        return raw;
    }
    // Terminal returns the blank screen cells through the right edge of a
    // selected row. Trim ASCII spaces while preserving indentation and line breaks.
    let mut text = String::with_capacity(raw.len());
    for row in raw.split_inclusive('\n') {
        let (contents, ending) = if let Some(contents) = row.strip_suffix("\r\n") {
            (contents, "\r\n")
        } else if let Some(contents) = row.strip_suffix('\n') {
            (contents, "\n")
        } else {
            (row, "")
        };
        text.push_str(contents.trim_end_matches(' '));
        text.push_str(ending);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_terminal_row_padding_without_collapsing_layout() {
        let raw = "English   \r\n    中文\t   \r\n    \r\nEnd  \nlast   ";
        assert_eq!(
            remove_padding(raw.into()),
            "English\r\n    中文\t\r\n\r\nEnd\nlast"
        );
        assert_eq!(remove_padding("One line  ".into()), "One line  ");
        assert_eq!(remove_padding("End   \r\n".into()), "End\r\n");
    }
}
