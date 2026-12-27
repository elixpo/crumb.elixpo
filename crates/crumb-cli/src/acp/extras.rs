//! Crumb's other editor extension methods:
//!
//! - `_crumb/ask {sessionId, prompt, kind, options, allowOther}` is sent by
//!   Crumb to an editor that advertised `_meta["com.elixpo.crumb/ask"]`; the
//!   editor answers `{selected: [label]}`, `{text}` or anything else to
//!   dismiss;
//! - `_crumb/mcp/resources {sessionId}` → `{resources: [{server, uri, name,
//!   description, mimeType}], problems: [{server, message}]}`;
//! - `_crumb/mcp/read {sessionId, server, uri}` → `{server, uri, text}`.
//!
//! The MCP methods are requests from the editor's user, not agent tools. A
//! server held back for a changed script is not started.

use std::path::Path;

use crumb_agent::{QuestionAnswer, QuestionKind, UserQuestion};
use crumb_mcp::StdioMcpLimits;
use serde_json::{Value, json};

use super::{INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, string_param};

pub(crate) const ASK_METHOD: &str = "_crumb/ask";
pub(crate) const ASK_CAPABILITY: &str = "com.elixpo.crumb/ask";
pub(crate) const COMPACT_METHOD: &str = "_crumb/compact";
pub(crate) const COMPACT_CAPABILITY: &str = "com.elixpo.crumb/compact";
pub(crate) const MCP_PREFIX: &str = "_crumb/mcp/";
pub(crate) const MCP_CAPABILITY: &str = "com.elixpo.crumb/mcp-resources";

/// Whether the editor can show the agent's questions.
pub(crate) fn can_ask(params: &Value) -> bool {
    params
        .get("clientCapabilities")
        .and_then(|capabilities| capabilities.get("_meta"))
        .and_then(|meta| meta.get(ASK_CAPABILITY))
        == Some(&Value::Bool(true))
}

pub(crate) fn question_params(session: &str, question: &UserQuestion) -> Value {
    json!({
        "sessionId": session,
        "prompt": question.prompt,
        "kind": match question.kind {
            QuestionKind::Single => "single",
            QuestionKind::Multiple => "multiple",
            QuestionKind::Text => "text",
        },
        "options": question
            .options
            .iter()
            .map(|option| json!({"label": option.label, "description": option.description}))
            .collect::<Vec<_>>(),
        "allowOther": question.allow_other,
    })
}

/// The editor's answer; only offered labels count as a selection.
pub(crate) fn question_answer(result: Option<&Value>, question: &UserQuestion) -> QuestionAnswer {
    let Some(result) = result else {
        return QuestionAnswer::Dismissed;
    };
    if let Some(text) = result.get("text").and_then(Value::as_str)
        && !text.trim().is_empty()
        && (question.kind == QuestionKind::Text || question.allow_other)
    {
        return QuestionAnswer::Text(text.to_owned());
    }
    let mut selected = result
        .get("selected")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|label| question.options.iter().any(|option| option.label == *label))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if question.kind == QuestionKind::Single {
        selected.truncate(1);
    }
    if selected.is_empty() {
        QuestionAnswer::Dismissed
    } else {
        QuestionAnswer::Selected(selected)
    }
}

/// Answers a `_crumb/mcp/*` request for the session's workspace.
pub(crate) fn mcp_request(
    method: &str,
    params: &Value,
    workspace: &Path,
) -> Result<Value, (i64, String)> {
    let config = crate::read_agent_config(workspace)
        .map_err(|error| (INTERNAL_ERROR, format!("{error:#}")))?;
    let (startable, held) =
        crate::unsandboxed_scripts::startable_mcp_servers(&config.mcp_servers, workspace);
    let limits = StdioMcpLimits::default();
    match method {
        "_crumb/mcp/resources" => {
            let (resources, mut problems) =
                crumb_mcp::list_stdio_resources(&startable, workspace, limits);
            problems.extend(held);
            Ok(json!({
                "resources": resources
                    .iter()
                    .map(|resource| json!({
                        "server": resource.server_id,
                        "uri": resource.uri,
                        "name": resource.name,
                        "description": resource.description,
                        "mimeType": resource.mime_type,
                    }))
                    .collect::<Vec<_>>(),
                "problems": problems
                    .iter()
                    .map(|problem| json!({"server": problem.server_id, "message": problem.message}))
                    .collect::<Vec<_>>(),
            }))
        }
        "_crumb/mcp/read" => {
            let id = string_param(params, "server")?;
            let uri = string_param(params, "uri")?;
            let server = startable
                .iter()
                .find(|server| server.id == id)
                .ok_or_else(|| (INVALID_PARAMS, format!("MCP server `{id}` cannot start")))?;
            let text = crumb_mcp::read_stdio_resource(server, workspace, &uri, limits)
                .map_err(|error| (INTERNAL_ERROR, format!("{error:#}")))?;
            Ok(json!({"server": id, "uri": uri, "text": text}))
        }
        other => Err((METHOD_NOT_FOUND, format!("method not found: {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use crumb_agent::{QuestionAnswer, QuestionKind, QuestionOption, UserQuestion};
    use serde_json::json;

    use super::question_answer;

    #[test]
    fn only_offered_labels_and_allowed_text_answer_a_question() {
        let question = UserQuestion {
            prompt: "Which?".to_owned(),
            kind: QuestionKind::Single,
            options: vec![QuestionOption {
                label: "a".to_owned(),
                description: None,
            }],
            allow_other: false,
        };
        let answer = |result| question_answer(Some(&result), &question);
        assert_eq!(
            answer(json!({"selected": ["a"]})),
            QuestionAnswer::Selected(vec!["a".to_owned()])
        );
        assert_eq!(
            answer(json!({"selected": ["b"]})),
            QuestionAnswer::Dismissed
        );
        assert_eq!(answer(json!({"text": "b"})), QuestionAnswer::Dismissed);
        assert_eq!(question_answer(None, &question), QuestionAnswer::Dismissed);
    }
}
