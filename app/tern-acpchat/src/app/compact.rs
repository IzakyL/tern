//! Claude's ACP adapter can report the raw model capacity even when
//! Claude Code compacts earlier. Snapshot its settings on first usage.

use std::{
	env, fs,
	path::{Path, PathBuf},
};

use serde_json::Value;

pub(super) struct Window {
	model:    Option<String>,
	explicit: Option<u64>,
	disabled: bool,
	settings: [Value; 3],
	served:   [Value; 2],
}

fn read(path: &Path) -> Value {
	// Claude Code may be rewriting the file while we read it.
	fs::read(path)
		.ok()
		.and_then(|bytes| serde_json::from_slice(&bytes).ok())
		.unwrap_or_default()
}

fn canonical(model: &str) -> &str {
	let model = model.strip_suffix("[1m]").unwrap_or(model);
	if let Some((name, date)) = model.rsplit_once('-')
		&& date.len() == 8
		&& date.bytes().all(|b| b.is_ascii_digit())
	{
		return name;
	}
	model
}

impl Window {
	pub(super) fn load(cwd: &Path) -> Self {
		let config = env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty());
		let root = config.as_ref().map(PathBuf::from).or_else(env::home_dir);
		let mut user = Value::Null;
		let mut served = Value::Null;
		if let Some(root) = root {
			served = read(&root.join(".claude.json"));
			let dir = if config.is_some() { root } else { root.join(".claude") };
			user = read(&dir.join("settings.json"));
		}
		let project = cwd.join(".claude");
		Self::new(
			|key| env::var(key).ok(),
			[user, read(&project.join("settings.json")), read(&project.join("settings.local.json"))],
			served,
		)
	}

	pub(super) fn new(
		env: impl Fn(&str) -> Option<String>,
		settings: [Value; 3],
		served: Value,
	) -> Self {
		let disabled = ["DISABLE_AUTO_COMPACT", "DISABLE_COMPACT"].iter().any(|key| {
			env(key).is_some_and(|s| {
				matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
			})
		}) || settings.iter().rev().find_map(|s| s["autoCompactEnabled"].as_bool()) == Some(false);
		let explicit = env("CLAUDE_CODE_AUTO_COMPACT_WINDOW")
			.and_then(|s| s.trim().parse().ok())
			.filter(|n| *n > 0);
		// Keep only the two small model tables from the large state file.
		let served = ["cachedGrowthBookFeatures", "cachedFeatureFlags"]
			.map(|key| served[key]["tengu_glimmering_blanket"]["windows"].clone());
		Self { model: None, explicit, disabled, settings, served }
	}

	pub(super) fn size(&mut self, reported: u64, model: Option<&str>) -> u64 {
		if let Some(model) = model.filter(|s| !s.is_empty()) {
			self.model = Some(canonical(model).to_owned());
		}
		self.limit()
			.filter(|n| *n > 0)
			.map_or(reported, |n| reported.min(n))
	}

	fn limit(&self) -> Option<u64> {
		if self.disabled || self.explicit.is_some() {
			return self.explicit;
		}
		let model = self.model.as_deref();
		let per_model = model.and_then(|id| {
			self.settings
				.iter()
				.rev()
				.map(|s| &s["modelSettings"][id]["autoCompactWindow"])
				.find(|v| v.is_u64() || v.as_str() == Some("auto"))
		});
		match per_model {
			Some(value) if value.is_u64() => return value.as_u64(),
			Some(_) => {}, // "auto" skips the top-level override.
			None => {
				if let Some(n) = self.settings.iter().rev().find_map(|s| s["autoCompactWindow"].as_u64()) {
					return Some(n);
				}
			},
		}
		let id = model?;
		self.served.iter().find_map(|table| table[id].as_u64())
	}
}
