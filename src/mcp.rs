//! What the harness and this program say to each other: MCP over stdio,
//! revision 2026-07-28, one JSON message on each line. The harness only sends
//! `tools/call`, one at a time (its decision 0114).

use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

const METHOD_NOT_FOUND: i32 = -32601;
const PARSE_ERROR: i32 = -32700;
/// Names what the harness lets this program draw (its decision 0120).
const PICTURE_URI: &str = "ruvi-harness:picture";

/// What a call answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    /// What this program is to draw, once the harness starts it in the sandbox
    /// for pictures ([`crate::picture`]).
    pub picture: Option<String>,
}

/// Answers each call of `input` with what `call` makes of its arguments.
///
/// # Errors
/// The other side is gone.
pub fn serve(
    input: impl BufRead,
    mut output: impl Write,
    mut call: impl FnMut(&Value) -> Result<Answer, String>,
) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        let reply = match serde_json::from_str::<Value>(&line) {
            // A message without an id is a notification: nothing to answer.
            Ok(message) => message
                .get("id")
                .map(|id| reply_to(&message, id, &mut call)),
            Err(_) => Some(failure(&Value::Null, PARSE_ERROR, "this is no JSON")),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn reply_to(
    message: &Value,
    id: &Value,
    call: &mut impl FnMut(&Value) -> Result<Answer, String>,
) -> Value {
    if message.get("method").and_then(Value::as_str) != Some("tools/call") {
        return failure(id, METHOD_NOT_FOUND, "only tools/call is known");
    }
    let arguments = message.pointer("/params/arguments");
    let (answer, failed) = match call(arguments.unwrap_or(&Value::Null)) {
        Ok(answer) => (answer, false),
        Err(text) => (
            Answer {
                text,
                picture: None,
            },
            true,
        ),
    };
    let mut content = vec![json!({ "type": "text", "text": answer.text })];
    if let Some(text) = answer.picture {
        let resource = json!({ "uri": PICTURE_URI, "text": text });
        content.push(json!({ "type": "resource", "resource": resource }));
    }
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": { "resultType": "complete", "content": content, "isError": failed },
    })
}

fn failure(id: &Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replies(input: &str) -> Vec<Value> {
        let mut output = Vec::new();
        serve(input.as_bytes(), &mut output, |arguments| {
            match arguments["say"].as_str() {
                Some(text) => Ok(Answer {
                    text: text.to_owned(),
                    picture: Some("drawn".to_owned()),
                }),
                None => Err("nothing to say".to_owned()),
            }
        })
        .unwrap();
        let output = String::from_utf8(output).unwrap();
        let parsed = output
            .lines()
            .map(|line| serde_json::from_str(line).unwrap());
        parsed.collect()
    }

    #[test]
    fn a_call_is_answered_with_its_id() {
        let said =
            replies(r#"{"id":7,"method":"tools/call","params":{"arguments":{"say":"a\nb"}}}"#);
        assert_eq!(said[0]["id"], 7);
        assert_eq!(said[0]["result"]["content"][0]["text"], "a\nb");
        assert_eq!(said[0]["result"]["content"][1]["resource"]["text"], "drawn");
        assert_eq!(said[0]["result"]["isError"], false);
    }

    #[test]
    fn a_failed_call_is_no_protocol_error() {
        let said = replies(r#"{"id":1,"method":"tools/call","params":{}}"#);
        assert_eq!(said[0]["result"]["isError"], true);
        assert_eq!(said[0]["result"]["content"][0]["text"], "nothing to say");
    }

    #[test]
    fn other_messages_do_not_stop_it() {
        let said = replies(concat!(
            r#"{"method":"notifications/cancelled"}"#,
            "\nnot json\n",
            r#"{"id":"x","method":"tools/list"}"#
        ));
        assert_eq!(said.len(), 2);
        assert_eq!(said[0]["error"]["code"], PARSE_ERROR);
        assert_eq!(said[1]["error"]["code"], METHOD_NOT_FOUND);
    }
}
