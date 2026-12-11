use crate::{
    control::{self, Property},
    native::Edit,
    Error, Result,
};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use windows::Win32::{
    System::{
        Com::SAFEARRAY,
        Ole::{
            SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetLBound,
            SafeArrayGetUBound, SafeArrayGetVartype,
        },
        Variant::VT_I4,
    },
    UI::Accessibility::*,
};

struct RuntimeId(*mut SAFEARRAY);

impl Drop for RuntimeId {
    fn drop(&mut self) {
        let _ = unsafe { SafeArrayDestroy(self.0) };
    }
}

pub(crate) fn id(element: &IUIAutomationElement) -> Result<Vec<i32>> {
    let array = RuntimeId(unsafe { element.GetRuntimeId() }?);
    if array.0.is_null()
        || unsafe { SafeArrayGetDim(array.0) } != 1
        || unsafe { SafeArrayGetVartype(array.0) }? != VT_I4
    {
        return Err(Error::Stale);
    }
    let start = unsafe { SafeArrayGetLBound(array.0, 1) }?;
    let end = unsafe { SafeArrayGetUBound(array.0, 1) }?;
    if !(0..64).contains(&(i64::from(end) - i64::from(start))) {
        return Err(Error::Stale);
    }
    (start..=end)
        .map(|index| {
            let mut value = 0i32;
            unsafe { SafeArrayGetElement(array.0, &index, (&mut value as *mut i32).cast()) }?;
            Ok(value)
        })
        .collect()
}

pub(crate) fn path(
    uia: &IUIAutomation,
    walker: &IUIAutomationTreeWalker,
    root: &IUIAutomationElement,
    element: &IUIAutomationElement,
) -> Result<Vec<IUIAutomationElement>> {
    let mut path = Vec::new();
    let mut current = element.clone();
    for _ in 0..40 {
        path.push(current.clone());
        if unsafe { uia.CompareElements(&current, root) }?.as_bool() {
            path.reverse();
            return Ok(path);
        }
        current = unsafe { walker.GetParentElement(&current) }?;
    }
    Err(Error::Stale)
}

pub(crate) fn resolve(
    walker: &IUIAutomationTreeWalker,
    root: IUIAutomationElement,
    expected: &[Vec<i32>],
) -> Result<Vec<IUIAutomationElement>> {
    let Some((first, rest)) = expected.split_first() else {
        return Err(Error::Stale);
    };
    if id(&root)? != *first {
        return Err(Error::Stale);
    }
    let mut path = vec![root];
    let deadline = Instant::now() + Duration::from_secs(3);
    for runtime_id in rest {
        let mut found = None;
        let mut count = 0;
        let mut child = control::optional_interface(unsafe {
            walker.GetFirstChildElement(path.last().unwrap())
        })?;
        while let Some(node) = child {
            count += 1;
            if count > 2048 || Instant::now() >= deadline {
                return Err(Error::Stale);
            }
            if id(&node)? == *runtime_id {
                if found.is_some() {
                    return Err(Error::Stale);
                }
                found = Some(node.clone());
            }
            child = control::optional_interface(unsafe { walker.GetNextSiblingElement(&node) })?;
        }
        path.push(found.ok_or(Error::Stale)?);
    }
    Ok(path)
}

struct Context {
    hash: Sha256,
    deadline: Instant,
    suggestion_lists: Vec<Vec<i32>>,
    visited: usize,
    parts: usize,
    bytes: usize,
    skip_title_bar: bool,
}

impl Context {
    fn add(&mut self, parts: &[&str]) -> Result<()> {
        self.parts += 1;
        if self.parts > 1024 || Instant::now() >= self.deadline {
            return Err(Error::Unsupported);
        }
        self.hash.update(parts.len().to_le_bytes());
        for part in parts {
            self.bytes += part.len();
            if self.bytes > 262144 {
                return Err(Error::Unsupported);
            }
            self.hash.update(part.len().to_le_bytes());
            self.hash.update(part.as_bytes());
        }
        Ok(())
    }

    fn surrounding(
        &mut self,
        element: &IUIAutomationElement,
        condition: &IUIAutomationCondition,
        input: &[i32],
        document_fallback: bool,
        depth: usize,
    ) -> Result<()> {
        self.visited += 1;
        if self.visited > 1024 || depth > 40 || Instant::now() >= self.deadline {
            return Err(Error::Unsupported);
        }
        let kind = unsafe { element.CurrentControlType() }?;
        if self.skip_title_bar && depth == 1 && kind == UIA_TitleBarControlTypeId {
            return Ok(());
        }
        let runtime_id = id(element)?;
        if runtime_id == input || self.suggestion_lists.contains(&runtime_id) {
            return Ok(());
        }
        if matches!(
            kind,
            UIA_ToolTipControlTypeId | UIA_StatusBarControlTypeId | UIA_ProgressBarControlTypeId
        ) {
            return Ok(());
        }
        if document_fallback
            && depth > 0
            && (matches!(
                kind,
                UIA_GroupControlTypeId | UIA_PaneControlTypeId | UIA_DocumentControlTypeId
            ) || kind == UIA_TextControlTypeId && heading(element).is_none())
        {
            return Ok(());
        }
        let native = Edit::new(unsafe { element.CurrentNativeWindowHandle() }?);
        let protected = unsafe { element.CurrentIsPassword() }?.as_bool()
            || native.as_ref().is_some_and(Edit::password);
        let name = if protected {
            "[protected]".to_owned()
        } else {
            control::text(unsafe { element.CurrentName() }?)?
        };
        let selected = control::pattern::<IUIAutomationSelectionItemPattern>(
            element,
            UIA_SelectionItemPatternId,
        )?;
        let selected = match selected {
            Some(value) if unsafe { value.CurrentIsSelected() }?.as_bool() => "true",
            Some(_) => "false",
            None => "",
        };
        self.add(&[
            &kind.0.to_string(),
            &control::text(unsafe { element.CurrentAutomationId() }?)?,
            &name,
            selected,
        ])?;
        if kind == UIA_EditControlTypeId || protected || native.is_some() {
            return Ok(());
        }
        let children = unsafe { element.FindAll(TreeScope_Children, condition) }?;
        for index in 0..unsafe { children.Length() }? {
            self.surrounding(
                &unsafe { children.GetElement(index) }?,
                condition,
                input,
                document_fallback,
                depth + 1,
            )?;
        }
        Ok(())
    }
}

fn heading(element: &IUIAutomationElement) -> Option<i32> {
    let value =
        Property::new(unsafe { element.GetCurrentPropertyValue(UIA_HeadingLevelPropertyId) }.ok()?);
    value
        .integer()
        .filter(|value| matches!(value, 1..=9 | 80051..=80059))
}

fn suggestion_lists(
    element: &IUIAutomationElement,
    kind: UIA_CONTROLTYPE_ID,
    path_ids: &[Vec<i32>],
) -> Result<Vec<Vec<i32>>> {
    if kind != UIA_ComboBoxControlTypeId {
        return Ok(Vec::new());
    }
    let Some(controlled) = control::optional_interface(unsafe { element.CurrentControllerFor() })?
    else {
        return Ok(Vec::new());
    };
    let count = unsafe { controlled.Length() }?;
    if count > 32 {
        return Err(Error::Unsupported);
    }
    let mut lists = Vec::new();
    for index in 0..count {
        let target = unsafe { controlled.GetElement(index) }?;
        if unsafe { target.CurrentControlType() }? == UIA_ListControlTypeId {
            let target_id = id(&target)?;
            if !path_ids.contains(&target_id) {
                lists.push(target_id);
            }
        }
    }
    Ok(lists)
}

pub(crate) fn hash(
    uia: &IUIAutomation,
    path: &[IUIAutomationElement],
    path_ids: &[Vec<i32>],
    native_edit: bool,
) -> Result<[u8; 32]> {
    let Some((element, ancestors)) = path.split_last() else {
        return Err(Error::Stale);
    };
    let input_id = path_ids.last().ok_or(Error::Stale)?;
    let kind = unsafe { element.CurrentControlType() }?;
    let condition = unsafe { uia.CreateTrueCondition() }?;
    let mut context = Context {
        hash: Sha256::new(),
        deadline: Instant::now() + Duration::from_secs(3),
        // The popup can close when Review takes focus. Exclude only lists
        // that UI Automation identifies as controlled by this combo box.
        suggestion_lists: suggestion_lists(element, kind, path_ids)?,
        visited: 0,
        parts: 0,
        bytes: 0,
        skip_title_bar: false,
    };
    let mut document = None;
    let mut group = None;
    let mut pane = None;
    let mut scanned = 0;
    for (index, ancestor) in ancestors.iter().enumerate() {
        let kind = unsafe { ancestor.CurrentControlType() }?;
        match kind {
            UIA_DocumentControlTypeId => {
                document = Some(index);
                group = None;
                pane = None;
            }
            UIA_GroupControlTypeId => group = Some(index),
            UIA_PaneControlTypeId => pane = Some(index),
            _ => {}
        }
        if matches!(kind, UIA_DocumentControlTypeId | UIA_GroupControlTypeId)
            || (index == 0
                && !ancestors.iter().any(|element| {
                    unsafe { element.CurrentControlType() }.ok() == Some(UIA_DocumentControlTypeId)
                }))
        {
            context.add(&[
                "ancestor",
                &kind.0.to_string(),
                &control::text(unsafe { ancestor.CurrentAutomationId() }?)?,
                &control::text(unsafe { ancestor.CurrentName() }?)?,
            ])?;
        }
        if kind == UIA_DocumentControlTypeId {
            if let Some(value) =
                control::pattern::<IUIAutomationValuePattern>(ancestor, UIA_ValuePatternId)?
            {
                if unsafe { value.CurrentIsReadOnly() }?.as_bool() {
                    context.add(&[
                        "document",
                        &control::text(unsafe { value.CurrentValue() }?)?,
                    ])?;
                }
            }
        }
        let children = unsafe { ancestor.FindAll(TreeScope_Children, &condition) }?;
        for child in 0..unsafe { children.Length() }? {
            scanned += 1;
            if scanned > 2048 || Instant::now() >= context.deadline {
                return Err(Error::Unsupported);
            }
            let node = unsafe { children.GetElement(child) }?;
            if let Some(level) = heading(&node) {
                context.add(&[
                    "heading",
                    &level.to_string(),
                    &control::text(unsafe { node.CurrentName() }?)?,
                ])?;
            }
        }
    }
    context.add(&[
        "input",
        &kind.0.to_string(),
        &control::text(unsafe { element.CurrentAutomationId() }?)?,
        &control::text(unsafe { element.CurrentName() }?)?,
    ])?;
    let root = group
        .or_else(|| document.and(pane))
        .or(document)
        .unwrap_or(0);
    let root_kind = unsafe { path[root].CurrentControlType() }?;
    let document_fallback = root_kind == UIA_DocumentControlTypeId;
    // The top-level title is already hashed. Its Windows system menu can lose
    // RuntimeIds when review takes focus, independently of the edit or its context.
    context.skip_title_bar = native_edit && root == 0 && root_kind == UIA_WindowControlTypeId;
    context.surrounding(&path[root], &condition, input_id, document_fallback, 0)?;
    Ok(context.hash.finalize().into())
}
