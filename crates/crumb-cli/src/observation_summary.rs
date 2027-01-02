//! The summarizer of the `summary` compression condition
//! (`CRUMB_EVAL_COMPRESSION=summary`): one request per long command output
//! to the router model of the active model pack, the same cheaper model
//! Crumb uses for compaction. Its token use goes to the observation log, so
//! an experiment can count it as part of the condition's cost.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use crumb_agent::observation::head_tail;
use crumb_agent::{AgentConfig, Compression, ObservationPolicy, OutputKind};
use crumb_harness::UsageRecorder;
use crumb_tools::{ObservationSummarizer, set_observation_summarizer};
use serde_json::json;

use crate::compaction::{Summariser, chat_request, request_text};

/// The most command output one summary request carries; longer output keeps
/// its head and tail, as a human skimming it would.
const MAX_INPUT_BYTES: usize = 48 * 1024;

const SYSTEM_PROMPT: &str = "You summarise the output of a shell command for a coding agent \
that will not see the full output. Keep what the agent needs to decide its next step. Reply \
with the summary only.";

/// Sets the process's summarizer when the `summary` condition is active and
/// the config has a model to summarise with. Other conditions are left alone.
pub(crate) fn install(config: &AgentConfig) {
    let policy = ObservationPolicy::current_or_default();
    if policy.compression != Some(Compression::Summary) {
        return;
    }
    let Some(route) = crate::agent_runtime::peer_router_route(config) else {
        return;
    };
    let Some(mut summariser) = Summariser::for_route(config, route) else {
        return;
    };
    summariser.record = policy
        .log
        .clone()
        .map(|log| usage_logger(log, route.provider.clone()));
    // A second install in the same process keeps the first summarizer.
    let _ = set_observation_summarizer(Arc::new(RouterSummarizer(summariser)));
}

struct RouterSummarizer(Summariser);

impl ObservationSummarizer for RouterSummarizer {
    fn name(&self) -> &str {
        &self.0.model
    }

    fn summarize(&self, kind: OutputKind, text: &str, budget: usize) -> Result<String> {
        let request = chat_request(
            &self.0.model,
            SYSTEM_PROMPT.to_owned(),
            summary_prompt(kind, text, budget),
            output_tokens(budget),
        );
        request_text(
            Arc::clone(&self.0.provider),
            request,
            self.0.timeout,
            self.0.record.clone(),
        )
        .context("the summary model gave no answer")
    }
}

fn summary_prompt(kind: OutputKind, text: &str, budget: usize) -> String {
    let kind = format!("{kind:?}").to_ascii_lowercase();
    format!(
        "Summarise this {kind} command output in at most {budget} characters.\n<<<\n{}\n>>>",
        head_tail(text, MAX_INPUT_BYTES)
    )
}

/// About four characters a token, with room for the model to round up.
fn output_tokens(budget: usize) -> u32 {
    u32::try_from(budget / 3)
        .unwrap_or(u32::MAX)
        .clamp(64, 2_048)
}

/// Appends each summary request's tokens to the observation log as a line
/// of its own (`"event": "summarizer_usage"`).
fn usage_logger(log: std::path::PathBuf, provider: String) -> UsageRecorder {
    Arc::new(move |model: &str, usage: crumb_llm::TokenUsage| {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let line = json!({
            "time": time,
            "event": "summarizer_usage",
            "provider": provider,
            "model": model,
            "input_tokens": usage.input_tokens,
            "cached_input_tokens": usage.cached_input_tokens,
            "output_tokens": usage.output_tokens,
        });
        // Accounting must not fail the request it describes.
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&log) {
            let _ = writeln!(file, "{line}");
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_names_the_kind_and_budget_and_bounds_the_input() {
        let long = "x".repeat(MAX_INPUT_BYTES * 2);
        let prompt = summary_prompt(OutputKind::Cargo, &long, 900);
        assert!(prompt.starts_with("Summarise this cargo command output in at most 900"));
        assert!(prompt.len() < MAX_INPUT_BYTES + 200);
        assert_eq!(output_tokens(10), 64);
        assert_eq!(output_tokens(3_000), 1_000);
        assert_eq!(output_tokens(usize::MAX), 2_048);
    }

    #[test]
    fn usage_goes_to_the_observation_log_as_its_own_event() {
        let folder = tempfile::tempdir().expect("temp dir");
        let log = folder.path().join("observations.jsonl");
        let record = usage_logger(log.clone(), "pollinations".to_owned());
        record(
            "openai/gpt-6-luna",
            crumb_llm::TokenUsage {
                input_tokens: 1200,
                cached_input_tokens: 0,
                output_tokens: 150,
            },
        );
        let line: serde_json::Value =
            serde_json::from_str(std::fs::read_to_string(&log).expect("log").trim()).expect("json");
        assert_eq!(line["event"], "summarizer_usage");
        assert_eq!(line["input_tokens"], 1200);
        assert_eq!(line["output_tokens"], 150);
    }
}
