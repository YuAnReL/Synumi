use super::{identifier, valid_text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub type Parameters = BTreeMap<String, Parameter>;
pub type ParameterValues = BTreeMap<String, Value>;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Label {
    Plain(String),
    Localized(BTreeMap<String, String>),
}

impl Label {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Plain(text) => valid_text(text, 512),
            Self::Localized(labels) => {
                labels.contains_key("en")
                    && labels.len() <= 16
                    && labels
                        .iter()
                        .all(|(locale, text)| identifier(locale) && valid_text(text, 512))
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterKind {
    Boolean,
    Text,
    Number,
    Choice,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub label: Label,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Label>,
    #[serde(rename = "type")]
    pub kind: ParameterKind,
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: String,
    pub label: Label,
}

impl Parameter {
    pub fn accepts(&self, value: &Value) -> bool {
        match self.kind {
            ParameterKind::Boolean => value.is_boolean(),
            ParameterKind::Text => value
                .as_str()
                .is_some_and(|text| text.len() <= 4096 && !text.contains('\0')),
            ParameterKind::Number => value.is_number(),
            ParameterKind::Choice => value
                .as_str()
                .is_some_and(|text| self.choices.iter().any(|choice| choice.value == text)),
        }
    }

    fn valid(&self) -> bool {
        let mut values = HashSet::new();
        let choices_valid = match self.kind {
            ParameterKind::Choice => {
                (1..=64).contains(&self.choices.len())
                    && self.choices.iter().all(|choice| {
                        valid_text(&choice.value, 128)
                            && values.insert(&choice.value)
                            && choice.label.valid()
                    })
            }
            _ => self.choices.is_empty(),
        };
        choices_valid
            && self.label.valid()
            && self.description.as_ref().is_none_or(Label::valid)
            && self.accepts(&self.default)
            && self.value.as_ref().is_none_or(|value| self.accepts(value))
    }
}

pub(super) fn validate(parameters: &Parameters) -> Result<(), &'static str> {
    if parameters.len() <= 32
        && parameters
            .iter()
            .all(|(key, def)| identifier(key) && def.valid())
    {
        Ok(())
    } else {
        Err("workflowInvalidParameters")
    }
}
