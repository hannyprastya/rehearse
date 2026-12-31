use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use crate::{Dur, FlowError};

/// When `rehearse test` takes a screenshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Screenshots {
    /// After every step that touches an app.
    #[default]
    All,
    /// Only for a failed step.
    Failures,
    None,
}

/// How long things may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Timeouts {
    /// A step finding its selector.
    #[serde(default = "Timeouts::default_step")]
    pub step: Dur,
    /// The screen settling before a step.
    #[serde(default = "Timeouts::default_settle")]
    pub settle: Dur,
    /// An app dialling in after it starts.
    #[serde(default = "Timeouts::default_launch")]
    pub launch: Dur,
    /// A `start` command's `ready` check.
    #[serde(default = "Timeouts::default_ready")]
    pub ready: Dur,
    /// A `run` command or step.
    #[serde(default = "Timeouts::default_command")]
    pub command: Dur,
    /// A script, or a `${…}` expression.
    #[serde(default = "Timeouts::default_script")]
    pub script: Dur,
}

impl Timeouts {
    fn default_step() -> Dur {
        Dur(std::time::Duration::from_secs(10))
    }
    fn default_settle() -> Dur {
        Dur(std::time::Duration::from_secs(2))
    }
    fn default_launch() -> Dur {
        Dur(std::time::Duration::from_secs(30))
    }
    fn default_ready() -> Dur {
        Dur(std::time::Duration::from_secs(30))
    }
    fn default_command() -> Dur {
        Dur(std::time::Duration::from_secs(300))
    }
    fn default_script() -> Dur {
        Dur(std::time::Duration::from_secs(10))
    }
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            step: Self::default_step(),
            settle: Self::default_settle(),
            launch: Self::default_launch(),
            ready: Self::default_ready(),
            command: Self::default_command(),
            script: Self::default_script(),
        }
    }
}

fn yes() -> bool {
    true
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The keys `tags:` took the place of, with what to write now.
fn renamed(mut e: FlowError) -> FlowError {
    for (old, new) in [("includeTags", "include"), ("excludeTags", "exclude")] {
        if e.message.contains(&format!("unknown field `{old}`")) {
            e.message = format!("`{old}:` is now `tags: {{ {new}: [...] }}`");
        }
    }
    e
}

/// `rehearse.yaml`: what a project's flows share.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Workspace {
    /// The suite's name, in `junit.xml`; `rehearse` when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What `rehearse test` runs when given no paths.
    #[serde(default = "Workspace::default_flows")]
    pub flows: Vec<String>,
    #[serde(default)]
    pub vars: BTreeMap<String, Value>,
    /// The only environment variables flows may read, as `${env.NAME}`.
    #[serde(default)]
    pub env: Vec<String>,
    /// Variables (`name`) and environment variables (`env.NAME`) whose
    /// values are shown as `***` in results and logs.
    #[serde(default)]
    pub secrets: Vec<String>,
    /// Where results go.
    #[serde(default = "Workspace::default_output")]
    pub output: String,
    #[serde(default)]
    pub timeouts: Timeouts,
    /// How every guide's video looks, unless its flow says otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide: Option<crate::GuideSpec>,
    /// The model `ai:` steps ask: none, and they fail saying so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<AiSpec>,
    #[serde(default)]
    pub screenshots: Screenshots,
    #[serde(default = "yes")]
    pub continue_on_failure: bool,
    /// How many more times a flow that failed runs, from a fresh start: one that passes then is
    /// counted passed and marked flaky. 0, the default, runs each once.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub retries: u32,
    /// An uncaught error in the app fails the step it came during.
    #[serde(default)]
    pub fail_on_app_error: bool,
    /// Which flows run, by their tags.
    #[serde(default, skip_serializing_if = "crate::TagFilter::is_empty")]
    pub tags: crate::TagFilter,
    /// The environment used when none is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// Where the flows run, and what differs there. Those with a file of their own join these as they are read.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub environments: BTreeMap<String, crate::Environment>,
    /// The environment of this run, once chosen: never written in the file.
    #[serde(skip)]
    pub chosen: Option<crate::Chosen>,
    /// The platform to run on when more than one could: `windows`, `macos`,
    /// `linux`, `android`, `ios` or `web`. `--platform` wins over it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// Apps flows name rather than describe: `app: till`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub apps: BTreeMap<String, crate::AppSpec>,
    /// Setup every flow runs before its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup: Vec<crate::SetupCommand>,
    /// Ports of this machine an Android device should reach, for every flow.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reverse: Vec<u16>,
    /// Flows that run first, in this order, by their file's name without `.yaml`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// Accounts `http` steps sign in as, by name; a flow's own win.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub accounts: BTreeMap<String, crate::steps::Account>,
    /// Named sets of flows, each with what it runs with: `rehearse test --plan smoke`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plans: BTreeMap<String, crate::Plan>,
    /// The plan of this run, once chosen: never written in the file.
    #[serde(skip)]
    pub plan: Option<String>,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            name: None,
            flows: Self::default_flows(),
            vars: BTreeMap::new(),
            env: Vec::new(),
            secrets: Vec::new(),
            output: Self::default_output(),
            timeouts: Timeouts::default(),
            guide: None,
            ai: None,
            screenshots: Screenshots::default(),
            continue_on_failure: true,
            retries: 0,
            fail_on_app_error: false,
            tags: crate::TagFilter::default(),
            environment: None,
            environments: BTreeMap::new(),
            chosen: None,
            platform: None,
            apps: BTreeMap::new(),
            setup: Vec::new(),
            reverse: Vec::new(),
            order: Vec::new(),
            accounts: BTreeMap::new(),
            plans: BTreeMap::new(),
            plan: None,
        }
    }
}

impl Workspace {
    /// The file's name.
    pub const FILE: &'static str = "rehearse.yaml";

    fn default_flows() -> Vec<String> {
        vec!["flows/**/*.yaml".into()]
    }
    fn default_output() -> String {
        "rehearse-results".into()
    }

    pub fn from_yaml(text: &str) -> Result<Workspace, FlowError> {
        let w: Workspace = serde_yaml_ng::from_str(text).map_err(|e| renamed(FlowError::from_yaml(&e)))?;
        w.validate().map_err(FlowError::new)?;
        Ok(w)
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(g) = &self.guide {
            g.check()?;
        }
        if let Some(ai) = &self.ai {
            ai.check()?;
        }
        for name in &self.env {
            let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !ok {
                return Err(format!("`{name}` can't be an environment variable's name"));
            }
        }
        for name in self.vars.keys() {
            crate::steps::check_variable_name(name)?;
        }
        for s in &self.secrets {
            match s.strip_prefix("env.") {
                Some(e) if !self.env.contains(&e.to_string()) => {
                    return Err(format!("secret `{s}`: `{e}` is not listed under `env:`, so no flow can read it"));
                }
                Some(_) => {}
                // Read as a variable's name, it would hide nothing: say so, and not in silence.
                None if self.env.contains(s) && !self.vars.contains_key(s) => {
                    return Err(format!("secret `{s}`: an environment variable is named with `env.` here: `env.{s}`"));
                }
                None => crate::steps::check_variable_name(s).map_err(|e| format!("secret: {e}"))?,
            }
        }
        if self.flows.is_empty() {
            return Err("`flows` needs at least one pattern".into());
        }
        for (name, e) in &self.environments {
            crate::Environment::check_name(name)?;
            e.validate().map_err(|m| format!("environment `{name}`: {m}"))?;
        }
        for (name, p) in &self.plans {
            crate::Plan::check_name(name)?;
            p.validate().map_err(|m| format!("plan `{name}`: {m}"))?;
        }
        for (name, app) in &self.apps {
            app.check_data().map_err(|e| format!("app `{name}`: {e}"))?;
            if app.platforms().is_empty() {
                return Err(format!(
                    "app `{name}` has no build: give `windows`, `macos`, `linux`, `android`, `ios` or `web`"
                ));
            }
        }
        for (i, s) in self.setup.iter().enumerate() {
            s.validate().map_err(|e| format!("setup entry {}: {e}", i + 1))?;
        }
        if let Some(p) = &self.platform {
            if !Self::PLATFORMS.contains(&p.as_str()) {
                return Err(format!("`platform: {p}` is not a platform: {}", Self::PLATFORMS.join(", ")));
            }
        }
        Ok(())
    }

    /// The platforms an app can have a build for.
    pub const PLATFORMS: &'static [&'static str] = &["windows", "macos", "linux", "android", "ios", "web"];
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_a_full_file() {
        let w = Workspace::from_yaml("{}").unwrap();
        assert_eq!(w, Workspace::default());
        assert_eq!(w.timeouts.step.0.as_secs(), 10);
        let w = Workspace::from_yaml(
            "flows: [\"flows/*.yaml\"]\nvars: { server: http://localhost:8080 }\nenv: [PASSWORD]\nsecrets: [env.PASSWORD, token]\ntimeouts: { step: 5s }\nscreenshots: failures\ncontinueOnFailure: false\n",
        )
        .unwrap();
        assert_eq!(w.timeouts.step.0.as_secs(), 5);
        assert_eq!(w.timeouts.settle.0.as_secs(), 2);
        assert_eq!(w.screenshots, Screenshots::Failures);
        assert!(!w.continue_on_failure);
    }

    #[test]
    fn a_secret_from_the_environment_must_be_listed() {
        let e = Workspace::from_yaml("secrets: [env.PASSWORD]").unwrap_err().to_string();
        assert!(e.contains("not listed under `env:`"), "{e}");
    }

    #[test]
    fn a_default_platform_must_be_one() {
        assert_eq!(Workspace::from_yaml("platform: android").unwrap().platform.as_deref(), Some("android"));
        let e = Workspace::from_yaml("platform: amiga").unwrap_err().to_string();
        assert!(e.contains("not a platform"), "{e}");
    }

    #[test]
    fn a_renamed_key_says_what_it_is_now() {
        let e = Workspace::from_yaml("includeTags: [smoke]").unwrap_err().to_string();
        assert!(e.contains("`includeTags:` is now `tags: { include: [...] }`"), "{e}");
        let e = Workspace::from_yaml("env: [PASSWORD]\nsecrets: [PASSWORD]").unwrap_err().to_string();
        assert!(e.contains("`env.PASSWORD`"), "{e}");
    }

    #[test]
    fn unknown_keys_are_refused() {
        let e = Workspace::from_yaml("flowz: []").unwrap_err().to_string();
        assert!(e.contains("unknown field `flowz`"), "{e}");
    }
}

/// A model's key, read from outside the file. It is never written, nor shown when printed.
#[derive(Clone, PartialEq)]
pub struct Key(String);

impl Key {
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl From<String> for Key {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

/// Where a key may be sent: over TLS, or to this machine.
pub(crate) fn is_safe_address(url: &str) -> bool {
    let here = |host: &str| url.strip_prefix(host).is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']));
    url.starts_with("https://") || here("http://127.0.0.1") || here("http://localhost")
}

/// Whose model `ai:` steps ask, and how to reach it. There is no Rehearse
/// service: the picture and the tree go to this provider, and nobody else.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiSpec {
    /// `anthropic` (the default); `openai`: OpenAI's API, or any server that speaks it
    /// (Ollama, vLLM, LM Studio, OpenRouter, LiteLLM), at `url`; or `google`: the Gemini API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The model: `claude-opus-5-5` when none, for Anthropic; another provider's must be named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The environment variable the key is read from: `ANTHROPIC_API_KEY`, `OPENAI_API_KEY` or
    /// `GEMINI_API_KEY`, when none. An OpenAI-compatible server on this machine needs no key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_env: Option<String>,
    /// The API's address: the provider's own when none. For `openai`, the base the
    /// server's paths start from, `/v1` included: `http://localhost:11434/v1`; for
    /// `google`, the version's: `https://generativelanguage.googleapis.com/v1beta`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The key, from a `.env` beside the workspace: for when the environment has none.
    #[serde(skip)]
    pub key: Option<Key>,
}

impl AiSpec {
    pub const PROVIDERS: &[&str] = &["anthropic", "openai", "google"];
    pub const MODEL: &str = "claude-opus-5-5";
    pub const KEY_ENV: &str = "ANTHROPIC_API_KEY";
    pub const URL: &str = "https://api.anthropic.com";

    /// The environment variable the key is read from.
    pub fn key_var(&self) -> String {
        let usual = match self.provider.as_deref() {
            Some("openai") => "OPENAI_API_KEY",
            Some("google") => "GEMINI_API_KEY",
            _ => Self::KEY_ENV,
        };
        self.key_env.clone().unwrap_or_else(|| usual.into())
    }

    pub fn check(&self) -> Result<(), String> {
        if let Some(p) = &self.provider {
            if !Self::PROVIDERS.contains(&p.as_str()) {
                return Err(format!("`ai: {{ provider: {p} }}`: the providers are {}", Self::PROVIDERS.join(", ")));
            }
        }
        if let Some(p @ ("openai" | "google")) = self.provider.as_deref() {
            if self.model.is_none() {
                return Err(format!("`ai: {{ provider: {p} }}` needs `model:`, as the provider names it"));
            }
        }
        if let Some(u) = &self.url {
            if !is_safe_address(u) {
                return Err(format!("`ai: {{ url: {u} }}` must be https://, or http:// on this machine"));
            }
        }
        Ok(())
    }
}
