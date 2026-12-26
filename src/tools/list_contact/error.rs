//! Error mapping for `list_contact`.

use crate::tools::shared::map_string_error;

pub fn from_raw(raw: &str) -> String {
    map_string_error("list_contact", None, raw)
}
