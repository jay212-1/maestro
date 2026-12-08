//! The show: what a `.maestro` file holds.

use serde::{Deserialize, Serialize};

/// Raised when the file changes in a way older versions cannot read.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Show {
    pub schema_version: u32,
    pub name: String,
    pub notes: String,
}

impl Default for Show {
    fn default() -> Self {
        Show {
            schema_version: SCHEMA_VERSION,
            name: String::new(),
            notes: String::new(),
        }
    }
}
