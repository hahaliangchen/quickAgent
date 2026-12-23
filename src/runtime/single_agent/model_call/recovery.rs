//! Recovery runs before a ModelReply can reach the VM. Never replay a program or
//! edit the saved ContextDocument: only this outbound request is disposable.
use serde_json::Value;

const RETRY: &str = "\n[Recovery] The interrupted response was discarded before dispatch. Continue only the next unfinished action. Do not replay prior tools, edits or writes. Use a short response and avoid repetitive literals.";
const SMALL: &str = "\n[Recovery] Use one minimal next action. Some long tool outputs may be excerpted. Verify missing details from live handles or read-only state, never by replaying a write.";

fn excerpt(value: &mut Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    if text.len() <= 8192 {
        return false;
    }
    let start = text.floor_char_boundary(3072);
    let end = text.ceil_char_boundary(text.len() - 4096);
    *value = Value::String(format!(
        "{}\n[recovery: {} bytes omitted]\n{}",
        &text[..start],
        end - start,
        &text[end..]
    ));
    true
}

// Only shorten tool *results*. Retain user messages, signatures, tool call IDs,
// arguments, result ordering, media, and both ends of each execution receipt.
fn shrink(body: &mut Value) -> usize {
    let mut count = 0;
    if let Some(items) = body.get_mut("input").and_then(Value::as_array_mut) {
        for item in items
            .iter_mut()
            .filter(|item| item["type"] == "function_call_output")
        {
            count += excerpt(&mut item["output"]) as usize;
        }
    }
    if let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) {
        for msg in messages {
            if msg["role"] == "tool" {
                count += excerpt(&mut msg["content"]) as usize;
            } else if let Some(blocks) = msg.get_mut("content").and_then(Value::as_array_mut) {
                for block in blocks.iter_mut().filter(|b| b["type"] == "tool_result") {
                    if let Some(parts) = block["content"].as_array_mut() {
                        for part in parts.iter_mut().filter(|p| p["type"] == "text") {
                            count += excerpt(&mut part["text"]) as usize;
                        }
                    } else {
                        count += excerpt(&mut block["content"]) as usize;
                    }
                }
            }
        }
    }
    if let Some(messages) = body.get_mut("contents").and_then(Value::as_array_mut) {
        for msg in messages {
            if let Some(parts) = msg.get_mut("parts").and_then(Value::as_array_mut) {
                for part in parts {
                    if let Some(output) = part.pointer_mut("/functionResponse/response/output") {
                        count += excerpt(output) as usize;
                    }
                }
            }
        }
    }
    count
}

pub(super) fn prepare(body: &mut Value, compact: bool) -> usize {
    let trimmed = if compact { shrink(body) } else { 0 };
    let hint = if compact { SMALL } else { RETRY };
    for path in [
        "/instructions",
        "/system/0/text",
        "/system",
        "/systemInstruction/parts/0/text",
        "/messages/0/content",
    ] {
        if path == "/messages/0/content" && body["messages"][0]["role"] != "system" {
            continue;
        }
        if let Some(Value::String(text)) = body.pointer_mut(path) {
            text.push_str(hint);
            break;
        }
    }
    trimmed
}

#[cfg(test)]
mod tests;
