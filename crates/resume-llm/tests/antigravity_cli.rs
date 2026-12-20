//! `AntigravityCli` against a fake `agy` (`fake::Fake`) printing `agy --output-format stream-json` NDJSON events.

mod fake;

use std::time::Duration;

use fake::Fake;
use resume_llm::{AntigravityCli, Call, Llm, LlmError, Schema};
use serde_json::{Value, json};

const SCHEMA: &str = r#"{"type":"object","additionalProperties":false,"required":["greeting"],"properties":{"greeting":{"type":"string"}}}"#;

const CALL: Call<'static> = Call {
    system: "Return a greeting.",
    input: "<posting>\nhi\n</posting>\n",
    model: None,
};

fn provider(fake: &Fake) -> AntigravityCli {
    AntigravityCli::new(fake.bin())
        .with_model("gemini-test-low")
        .with_timeout(Duration::from_secs(10))
}

async fn run(fake: &Fake) -> Result<resume_llm::Structured, LlmError> {
    let schema = Schema::parse(SCHEMA).unwrap();
    provider(fake).structured(CALL, &schema).await
}

fn stream_events(result: Value) -> String {
    [
        json!({ "event": "init", "conversation_id": "c1", "init": { "model": "gemini-test-low" } }),
        json!({ "event": "step_update", "step_update": { "conversation_id": "c1", "step_index": 0, "state": "DONE", "step_type": "user_input" } }),
        json!({ "event": "result", "result": result }),
    ]
    .map(|e| e.to_string())
    .join("\n")
}

fn envelope(structured: &Value) -> String {
    stream_events(json!({
        "conversation_id": "c1",
        "status": "SUCCESS",
        "response": format!("{structured}\n"),
        "duration_seconds": 1.5,
        "num_turns": 1,
        "structured_output": structured,
        "usage": { "input_tokens": 10, "output_tokens": 20, "thinking_tokens": 5, "cache_read_tokens": 4, "total_tokens": 30 }
    }))
}

#[tokio::test]
async fn structured_output_is_the_reply() {
    let fake = Fake::new("agy");
    fake.reply(None, &envelope(&json!({ "greeting": "hello" })));
    let out = run(&fake).await.unwrap();
    assert_eq!(out.value, json!({ "greeting": "hello" }));
    assert_eq!(fake.calls(), 1);
    let usage = &out.attempts[0].usage;
    assert_eq!(
        (
            usage.input_tokens,
            usage.output_tokens,
            usage.cache_read_input_tokens
        ),
        // The 4 cache reads are inside its 10 input tokens: 6 were read fresh.
        (Some(6), Some(20), Some(4))
    );
    assert_eq!(usage.models, ["gemini-test-low"]);
}

#[tokio::test]
async fn the_prompt_goes_on_stdin_and_schema_and_settings_go_in_files() {
    let fake = Fake::new("agy");
    fake.reply(None, &envelope(&json!({ "greeting": "hello" })));
    run(&fake).await.unwrap();

    let stdin_msg: Value = serde_json::from_str(fake.read("stdin.1").trim()).unwrap();
    assert_eq!(
        stdin_msg,
        json!({
            "event": "user",
            "message": {
                "content": "<instructions>\nReturn a greeting.\n</instructions>\n\n<posting>\nhi\n</posting>\n"
            }
        })
    );

    let args = fake.args(1);
    let at = |flag: &str| {
        let i = args
            .iter()
            .position(|a| a == flag)
            .unwrap_or_else(|| panic!("{flag} in {args:?}"));
        args[i + 1].clone()
    };
    assert!(!args.iter().any(|a| a == "-p"), "{args:?}");
    assert_eq!(at("--input-format"), "stream-json");
    assert_eq!(at("--output-format"), "stream-json");
    assert_eq!(at("--model"), "gemini-test-low");
    assert!(
        args.iter().any(|a| a == "--disable-slash-commands"),
        "{args:?}"
    );

    let schema: Value = serde_json::from_str(&fake.read("schema.1")).unwrap();
    assert_eq!(schema, serde_json::from_str::<Value>(SCHEMA).unwrap());

    let settings: Value = serde_json::from_str(&fake.read("settings.1")).unwrap();
    let denied: Vec<&str> = settings["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for action in [
        "read_file(*)",
        "write_file(*)",
        "read_url(*)",
        "execute_url(*)",
        "command(*)",
        "mcp(*)",
    ] {
        assert!(denied.contains(&action), "{action} in {denied:?}");
    }
}

#[tokio::test]
async fn an_error_status_is_an_agent_error() {
    let fake = Fake::new("agy");
    let body = stream_events(json!({
        "conversation_id": "c1",
        "status": "ERROR",
        "response": "",
        "error": "quota exhausted\nretry later",
        "num_turns": 1
    }));
    fake.reply(None, &body);
    let err = run(&fake).await.unwrap_err();
    assert!(
        matches!(&err, LlmError::Agent { message, .. } if message == "quota exhausted"),
        "{err:?}"
    );
}

#[tokio::test]
async fn non_zero_exit_says_why_from_the_envelope() {
    let fake = Fake::new("agy");
    let body = stream_events(json!({
        "conversation_id": "",
        "status": "ERROR",
        "response": "",
        "error": "invalid model selection (--model \"nope\")\nAvailable models:\n  Gemini"
    }));
    fake.reply(None, &body).status(1);
    let err = run(&fake).await.unwrap_err();
    let LlmError::Exit { code, message, .. } = err else {
        panic!("{err:?}")
    };
    assert_eq!(code, Some(1));
    assert_eq!(message, "invalid model selection (--model \"nope\")");
}

#[tokio::test]
async fn prose_gets_one_repair() {
    let fake = Fake::new("agy");
    let prose = stream_events(json!({
        "conversation_id": "c1",
        "status": "SUCCESS",
        "response": "Sure! Here is a greeting.",
        "num_turns": 1
    }));
    fake.reply(Some(1), &prose);
    fake.reply(Some(2), &envelope(&json!({ "greeting": "hello" })));
    let out = run(&fake).await.unwrap();
    assert!(out.repaired());
    let repair: Value = serde_json::from_str(fake.read("stdin.2").trim()).unwrap();
    let content = repair["message"]["content"].as_str().unwrap();
    assert!(content.contains("Sure! Here is a greeting."), "{content}");
}

#[tokio::test]
async fn large_prompt_passes_via_stdin_even_through_cmd_shim() {
    let fake = Fake::new("agy");
    fake.reply(None, &envelope(&json!({ "greeting": "hello" })));
    let huge_input = "x".repeat(45_000);
    let schema = Schema::parse(SCHEMA).unwrap();
    let call = Call {
        system: "Return a greeting.",
        input: &huge_input,
        model: None,
    };

    #[cfg(windows)]
    let (provider_bin, _shim_dir) = {
        let dir = tempfile::tempdir().unwrap();
        let shim = dir.path().join("agy.cmd");
        std::fs::write(
            &shim,
            format!("@echo off\r\n\"{}\" %*\r\n", fake.bin().display()),
        )
        .unwrap();
        (shim, dir)
    };
    #[cfg(not(windows))]
    let provider_bin = fake.bin().clone();

    let out = AntigravityCli::new(provider_bin)
        .with_model("gemini-test-low")
        .with_timeout(Duration::from_secs(10))
        .structured(call, &schema)
        .await
        .unwrap();
    assert_eq!(out.value, json!({ "greeting": "hello" }));
    let stdin_msg: Value = serde_json::from_str(fake.read("stdin.1").trim()).unwrap();
    assert!(
        stdin_msg["message"]["content"]
            .as_str()
            .unwrap()
            .contains(&huge_input)
    );
}
