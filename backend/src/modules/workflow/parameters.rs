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

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiline: Option<Multiline>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: String,
    pub label: Label,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Multiline {
    pub max_chars: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<ChoiceCondition>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceCondition {
    pub parameter: String,
    pub equals: String,
}

impl ChoiceCondition {
    fn matches(&self, parameters: &Parameters) -> bool {
        parameters
            .get(&self.parameter)
            .and_then(|parameter| parameter.selected().as_str())
            == Some(self.equals.as_str())
    }
}

impl Parameter {
    pub(super) fn selected(&self) -> &Value {
        self.value.as_ref().unwrap_or(&self.default)
    }

    fn condition(&self) -> Option<&ChoiceCondition> {
        self.multiline.as_ref().and_then(|text| text.when.as_ref())
    }

    pub fn accepts(&self, value: &Value) -> bool {
        match self.kind {
            ParameterKind::Boolean => value.is_boolean(),
            ParameterKind::Text => value.as_str().is_some_and(|text| {
                let text = if self.multiline.is_some() {
                    text.trim()
                } else {
                    text
                };
                text.len() <= 4096
                    && !text.contains('\0')
                    && self
                        .multiline
                        .as_ref()
                        .is_none_or(|options| text.chars().count() <= options.max_chars)
            }),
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
            && self.multiline.as_ref().is_none_or(|text| {
                self.kind == ParameterKind::Text && (1..=1024).contains(&text.max_chars)
            })
            && self.label.valid()
            && self.description.as_ref().is_none_or(Label::valid)
            && self.accepts(&self.default)
            && self.value.as_ref().is_none_or(|value| self.accepts(value))
    }
}

pub(super) fn validate(parameters: &Parameters) -> Result<(), &'static str> {
    if parameters.len() > 32
        || !parameters
            .iter()
            .all(|(key, def)| identifier(key) && def.valid())
    {
        return Err("workflowInvalidParameters");
    }
    for parameter in parameters.values() {
        let Some(condition) = parameter.condition() else {
            continue;
        };
        if !parameters
            .get(&condition.parameter)
            .is_some_and(|controller| {
                controller.kind == ParameterKind::Choice
                    && controller
                        .choices
                        .iter()
                        .any(|choice| choice.value == condition.equals)
            })
        {
            return Err("workflowInvalidParameters");
        }
        if condition.matches(parameters)
            && parameter
                .selected()
                .as_str()
                .is_none_or(|text| text.trim().is_empty())
        {
            return Err("workflowParameterTextRequired");
        }
    }
    Ok(())
}

pub(super) fn values(parameters: &Parameters) -> ParameterValues {
    parameters
        .iter()
        .filter_map(|(key, parameter)| {
            if parameter
                .condition()
                .is_some_and(|condition| !condition.matches(parameters))
            {
                return None;
            }
            let value = match (parameter.multiline.as_ref(), parameter.selected().as_str()) {
                (Some(_), Some(text)) => Value::String(text.trim().to_owned()),
                _ => parameter.selected().clone(),
            };
            Some((key.clone(), value))
        })
        .collect()
}
