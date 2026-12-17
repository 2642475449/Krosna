use crate::path_utils::display_path;
use chrono::{DateTime, Local, NaiveDate, TimeZone, Timelike, Utc};
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};
#[path = "../../../../../src-tauri/src/commands/claude_config/claude_transcript_stats.rs"]
mod claude_transcript_stats;
#[path = "../../../../../src-tauri/src/commands/claude_config/local_provider_stats.rs"]
mod local_provider_stats;
include!("../../../../../src-tauri/src/commands/claude_config/overview.rs");
