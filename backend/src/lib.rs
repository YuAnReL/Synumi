pub mod modules;
mod providers;
mod settings;

pub use modules::text_editing::Refinement;
pub use providers::{Client, Error};
pub use settings::{
    api_provider, endpoint, valid_key, validate_base_url, BaseUrlError, Settings, SettingsFile,
    DEFAULT_CHATGPT_MODEL,
};
