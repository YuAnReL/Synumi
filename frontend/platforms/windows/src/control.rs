use crate::{native::Edit, utf16_boundary, Error, Result, Selection, Source, MAX_TEXT};
use std::ops::Range;
use windows::{
    core::{Interface, BSTR, PCWSTR},
    Win32::{
        Foundation::{E_NOINTERFACE, E_POINTER, S_OK},
        System::Variant::{
            VariantClear, VariantToBoolean, VariantToInt32, VARIANT, VT_BOOL, VT_UNKNOWN,
        },
        UI::Accessibility::*,
    },
};

pub(crate) struct Property(VARIANT);

impl Property {
    pub(crate) fn new(value: VARIANT) -> Self {
        Self(value)
    }

    pub(crate) fn integer(&self) -> Option<i32> {
        unsafe { VariantToInt32(&self.0).ok() }
    }

    fn boolean(&self) -> Option<bool> {
        let value = unsafe { &*self.0.Anonymous.Anonymous };
        if value.vt != VT_BOOL {
            return None;
        }
        unsafe { VariantToBoolean(&self.0).ok().map(|value| value.as_bool()) }
    }

    fn is_mixed(&self, mixed: &windows::core::IUnknown) -> bool {
        let value = unsafe { &*self.0.Anonymous.Anonymous };
        value.vt == VT_UNKNOWN
            && unsafe { &*value.Anonymous.punkVal }
                .as_ref()
                .is_some_and(|actual| actual.as_raw() == mixed.as_raw())
    }
}

impl Drop for Property {
    fn drop(&mut self) {
        let _ = unsafe { VariantClear(&mut self.0) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    Value,
    Native,
    Legacy,
    Preview,
    TerminalSelection,
}

pub(crate) enum Writer {
    Value(IUIAutomationValuePattern),
    Native,
    Legacy(IUIAutomationLegacyIAccessiblePattern),
    Preview,
}

impl Writer {
    pub(crate) fn method(&self) -> Method {
        match self {
            Self::Value(_) => Method::Value,
            Self::Native => Method::Native,
            Self::Legacy(_) => Method::Legacy,
            Self::Preview => Method::Preview,
        }
    }

    pub(crate) fn set(&self, value: &str) -> Result<()> {
        let result = match self {
            Self::Value(writer) => unsafe { writer.SetValue(&BSTR::from(value)) },
            Self::Legacy(writer) => {
                let text: Vec<u16> = value.encode_utf16().chain([0]).collect();
                unsafe { writer.SetValue(PCWSTR(text.as_ptr())) }
            }
            Self::Native | Self::Preview => return Err(Error::Unsupported),
        };
        result.map_err(|_| Error::WriteUnknown)
    }
}

pub(crate) struct State {
    pub(crate) text: String,
    pub(crate) writer: Writer,
    pub(crate) native: Option<Edit>,
    pub(crate) pattern: Option<IUIAutomationTextPattern>,
}

pub(crate) fn pattern<T: Interface>(
    element: &IUIAutomationElement,
    id: UIA_PATTERN_ID,
) -> Result<Option<T>> {
    match unsafe { element.GetCurrentPatternAs(id) } {
        Err(error)
            if error.code() == E_NOINTERFACE
                || matches!(
                    error.code().0 as u32,
                    UIA_E_NOTSUPPORTED | UIA_E_INVALIDOPERATION
                ) =>
        {
            Ok(None)
        }
        result => optional_interface(result),
    }
}

pub(crate) fn text(value: BSTR) -> Result<String> {
    if value.len() > MAX_TEXT {
        return Err(Error::Unsupported);
    }
    String::from_utf16(&value).map_err(|_| Error::Unsupported)
}

pub(crate) fn limited(value: &str) -> bool {
    value.len() <= MAX_TEXT && !value.contains(['\0', '\u{fffc}'])
}

pub(crate) fn text_input_kind(kind: UIA_CONTROLTYPE_ID) -> bool {
    matches!(
        kind,
        UIA_EditControlTypeId | UIA_DocumentControlTypeId | UIA_ComboBoxControlTypeId
    )
}

pub(crate) fn read(
    uia: &IUIAutomation,
    walker: &IUIAutomationTreeWalker,
    element: &IUIAutomationElement,
    preview_allowed: bool,
) -> Result<State> {
    let native = Edit::new(unsafe { element.CurrentNativeWindowHandle() }?);
    if unsafe { element.CurrentIsPassword() }?.as_bool()
        || native.as_ref().is_some_and(Edit::password)
    {
        return Err(Error::Protected);
    }
    let legacy =
        pattern::<IUIAutomationLegacyIAccessiblePattern>(element, UIA_LegacyIAccessiblePatternId)?;
    if let Some(legacy) = &legacy {
        if unsafe { legacy.CurrentState() }? & 0x2000_0000 != 0 {
            return Err(Error::Protected);
        }
    }
    let kind = unsafe { element.CurrentControlType() }?;
    let editable_kind = text_input_kind(kind);
    if !unsafe { element.CurrentIsEnabled() }?.as_bool()
        || unsafe { element.CurrentIsOffscreen() }?.as_bool()
        || (!editable_kind || !unsafe { element.CurrentIsKeyboardFocusable() }?.as_bool())
            && native.is_none()
        || native.as_ref().is_some_and(Edit::read_only)
    {
        return Err(Error::Unsupported);
    }
    let text_pattern = pattern::<IUIAutomationTextPattern>(element, UIA_TextPatternId)?;
    let contents = read_writable(
        uia,
        walker,
        element,
        kind,
        legacy,
        native.as_ref(),
        text_pattern.as_ref(),
    );
    match contents {
        Ok((text, writer)) => Ok(State {
            text,
            writer,
            native,
            pattern: text_pattern,
        }),
        Err(Error::Unsupported)
            if preview_allowed && editable_kind && kind != UIA_ComboBoxControlTypeId =>
        {
            let pattern = text_pattern.ok_or(Error::Unsupported)?;
            let selection = single_selection(&pattern)?;
            let read_only =
                Property::new(unsafe { selection.GetAttributeValue(UIA_IsReadOnlyAttributeId) }?);
            if read_only.boolean() != Some(false) {
                return Err(Error::Unsupported);
            }
            let full = text(unsafe { pattern.DocumentRange()?.GetText((MAX_TEXT + 1) as i32) }?)?;
            let (range, selected) = uia_selection(&pattern, &selection, &full)?;
            if selected.trim().is_empty()
                || !limited(&selected)
                || full.get(range) != Some(selected.as_str())
            {
                return Err(Error::Unsupported);
            }
            Ok(State {
                text: full,
                writer: Writer::Preview,
                native: None,
                pattern: Some(pattern),
            })
        }
        Err(error) => Err(error),
    }
}

fn read_writable(
    uia: &IUIAutomation,
    walker: &IUIAutomationTreeWalker,
    element: &IUIAutomationElement,
    kind: UIA_CONTROLTYPE_ID,
    legacy: Option<IUIAutomationLegacyIAccessiblePattern>,
    native: Option<&Edit>,
    text_pattern: Option<&IUIAutomationTextPattern>,
) -> Result<(String, Writer)> {
    assert_text_children(walker, element)?;
    let value = pattern::<IUIAutomationValuePattern>(element, UIA_ValuePatternId)?;
    // A combo box can expose a selected option as its value. Require a text
    // document as well as a writable string value on the same element.
    if kind == UIA_ComboBoxControlTypeId && (text_pattern.is_none() || value.is_none()) {
        return Err(Error::Unsupported);
    }
    let (mut content, writer) = if let Some(value) = value {
        if unsafe { value.CurrentIsReadOnly() }?.as_bool() {
            return Err(Error::Protected);
        }
        (
            text(unsafe { value.CurrentValue() }?)?,
            Writer::Value(value),
        )
    } else if let Some(native) = native {
        (native.text()?, Writer::Native)
    } else if let Some(legacy) = legacy {
        if unsafe { legacy.CurrentRole() }? != 42 {
            return Err(Error::Unsupported);
        }
        if unsafe { legacy.CurrentState() }? & 64 != 0 {
            return Err(Error::Protected);
        }
        (
            text(unsafe { legacy.CurrentValue() }?)?,
            Writer::Legacy(legacy),
        )
    } else {
        return Err(Error::Unsupported);
    };
    if let Some(pattern) = text_pattern {
        let document = unsafe { pattern.DocumentRange() }?;
        if !matches!(writer, Writer::Native) {
            let mixed = unsafe { uia.ReservedMixedAttributeValue() }?;
            for attribute in [
                UIA_FontNameAttributeId,
                UIA_FontSizeAttributeId,
                UIA_FontWeightAttributeId,
                UIA_IsItalicAttributeId,
                UIA_UnderlineStyleAttributeId,
                UIA_ForegroundColorAttributeId,
                UIA_BackgroundColorAttributeId,
                UIA_IsReadOnlyAttributeId,
            ] {
                let value = Property::new(unsafe { document.GetAttributeValue(attribute) }?);
                if value.is_mixed(&mixed) {
                    return Err(Error::Unsupported);
                }
            }
        }
        let complete = text(unsafe { document.GetText((MAX_TEXT + 1) as i32) }?)?;
        if complete != content
            && !(content.encode_utf16().count() == 10000
                && complete.len() > content.len()
                && complete.starts_with(&content))
        {
            return Err(Error::Stale);
        }
        content = complete;
    }
    if !limited(&content) {
        return Err(Error::Unsupported);
    }
    Ok((content, writer))
}

pub(crate) fn optional_interface<T: Interface>(
    result: windows::core::Result<T>,
) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        // UI Automation returns a null pointer for an absent pattern or relative.
        // The Windows bindings wrap that successful null result as an empty error.
        Err(error) if matches!(error.code(), S_OK | E_POINTER) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn assert_text_children(
    walker: &IUIAutomationTreeWalker,
    element: &IUIAutomationElement,
) -> Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    let mut pending = vec![element.clone()];
    let mut count = 0;
    while let Some(parent) = pending.pop() {
        let mut child = optional_interface(unsafe { walker.GetFirstChildElement(&parent) })?;
        while let Some(node) = child {
            count += 1;
            let kind = unsafe { node.CurrentControlType() }?;
            if count > 512
                || std::time::Instant::now() >= deadline
                || !matches!(
                    kind,
                    UIA_TextControlTypeId | UIA_GroupControlTypeId | UIA_PaneControlTypeId
                )
            {
                return Err(Error::Unsupported);
            }
            child = optional_interface(unsafe { walker.GetNextSiblingElement(&node) })?;
            pending.push(node);
        }
    }
    Ok(())
}

pub(crate) fn single_selection(pattern: &IUIAutomationTextPattern) -> Result<IUIAutomationTextRange> {
    let ranges = unsafe { pattern.GetSelection() }?;
    if unsafe { ranges.Length() }? != 1 {
        return Err(Error::Unsupported);
    }
    Ok(unsafe { ranges.GetElement(0) }?)
}

fn uia_selection(
    pattern: &IUIAutomationTextPattern,
    range: &IUIAutomationTextRange,
    full: &str,
) -> Result<(Range<usize>, String)> {
    let before = unsafe { pattern.DocumentRange() }?;
    let after = unsafe { before.Clone() }?;
    unsafe {
        before.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            range,
            TextPatternRangeEndpoint_Start,
        )?;
        after.MoveEndpointByRange(
            TextPatternRangeEndpoint_Start,
            range,
            TextPatternRangeEndpoint_End,
        )?;
    }
    let read =
        |part: &IUIAutomationTextRange| text(unsafe { part.GetText((MAX_TEXT + 1) as i32) }?);
    let before = read(&before)?;
    let selected = read(range)?;
    let after = read(&after)?;
    if !full
        .bytes()
        .eq(before.bytes().chain(selected.bytes()).chain(after.bytes()))
    {
        return Err(Error::Stale);
    }
    let start = before.len();
    let end = start + selected.len();
    if !crate::text_boundary(full, start) || !crate::text_boundary(full, end) {
        return Err(Error::Unsupported);
    }
    Ok((start..end, selected))
}

impl State {
    pub(crate) fn selection(&self) -> Result<Option<Selection>> {
        if let Some(native) = &self.native {
            if native.text()? == self.text {
                let range = native.selection()?;
                let start = utf16_boundary(&self.text, range.start).ok_or(Error::Unsupported)?;
                let end = utf16_boundary(&self.text, range.end).ok_or(Error::Unsupported)?;
                if start > end {
                    return Err(Error::Unsupported);
                }
                return Ok(Some(Selection {
                    range: start..end,
                    source: Source::Native,
                }));
            }
        }
        let Some(pattern) = &self.pattern else {
            return Ok(None);
        };
        if unsafe { pattern.SupportedTextSelection() }? == SupportedTextSelection_None {
            return Ok(None);
        }
        let selection = single_selection(pattern)?;
        let (range, _) = uia_selection(pattern, &selection, &self.text)?;
        Ok(Some(Selection {
            range,
            source: Source::Uia,
        }))
    }
}

pub(crate) fn restore_caret(
    element: &IUIAutomationElement,
    updated: &str,
    position: usize,
) -> Result<()> {
    let Some(pattern) = pattern::<IUIAutomationTextPattern>(element, UIA_TextPatternId)? else {
        return Ok(());
    };
    unsafe {
        let document = pattern.DocumentRange()?;
        if text(document.GetText((MAX_TEXT + 1) as i32)?)? != updated {
            return Err(Error::Stale);
        }
        let prefix = updated.get(..position).ok_or(Error::Unsupported)?;
        let range = document.FindText(&BSTR::from(prefix), false, false)?;
        if range.CompareEndpoints(
            TextPatternRangeEndpoint_Start,
            &document,
            TextPatternRangeEndpoint_Start,
        )? == 0
            && text(range.GetText((MAX_TEXT + 1) as i32)?)? == prefix
            && element.CurrentHasKeyboardFocus()?.as_bool()
        {
            range.MoveEndpointByRange(
                TextPatternRangeEndpoint_Start,
                &range,
                TextPatternRangeEndpoint_End,
            )?;
            range.Select()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::E_ACCESSDENIED;

    #[test]
    fn empty_automation_results_are_optional_and_failures_stay_errors() {
        assert!(
            optional_interface::<IUIAutomationElement>(Err(windows::core::Error::empty()))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            optional_interface::<IUIAutomationElement>(Err(E_ACCESSDENIED.into())).err(),
            Some(Error::Unavailable)
        );
    }
}
