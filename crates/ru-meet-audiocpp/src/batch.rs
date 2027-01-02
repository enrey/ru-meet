use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use serde_json::{json, Value};

pub const PATH: &str = "/v1/tasks/batch";

pub struct Sentence<'a> {
    pub text: &'a str,
    pub seed: u64,
    pub max_tokens: u32,
}

pub struct Voice<'a> {
    pub audio: &'a str,
    pub text: Option<&'a str>,
}

pub fn request(model: &str, voice: Option<&Voice>, sentences: &[Sentence]) -> Value {
    let requests: Vec<Value> = sentences
        .iter()
        .map(|sentence| {
            let mut request = json!({
                "text": sentence.text,
                "options": {
                    "temperature": 0.8,
                    "top_k": 30,
                    "top_p": 0.8,
                    "seed": sentence.seed,
                    "max_tokens": sentence.max_tokens,
                    "allow_incomplete_generation": true,
                },
            });
            if let Some(voice) = voice {
                request["voice_ref"] = json!({ "type": "path", "path": voice.audio });
                if let Some(text) = voice.text.filter(|text| !text.trim().is_empty()) {
                    request["options"]["reference_text"] = json!(text);
                }
            }
            request
        })
        .collect();
    json!({ "model": model, "requests": requests })
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Spoken { index: usize, wav: Vec<u8> },
    Done,
}

/// Collects the server-sent events of a batch from the bytes as they come.
#[derive(Default)]
pub struct Events {
    buffer: Vec<u8>,
}

impl Events {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Event>> {
        let scanned = self.buffer.len();
        self.buffer.extend_from_slice(bytes);
        let mut events = Vec::new();
        let (mut start, mut from) = (0, scanned);
        while let Some(length) = self.buffer[from..].iter().position(|byte| *byte == b'\n') {
            let end = from + length;
            if let Some(event) = parse(&self.buffer[start..end])? {
                events.push(event);
            }
            start = end + 1;
            from = start;
        }
        self.buffer.drain(..start);
        Ok(events)
    }
}

fn parse(line: &[u8]) -> Result<Option<Event>> {
    let Some(data) = line.strip_prefix(b"data: ") else { return Ok(None) };
    let data = data.strip_suffix(b"\r").unwrap_or(data);
    if data == b"[DONE]" {
        return Ok(None);
    }
    let value: Value = serde_json::from_slice(data).context("The speech server sent a broken event")?;
    match value["type"].as_str() {
        Some("task.batch.result") => {
            let index = value["index"].as_u64().context("A spoken sentence has no index")? as usize;
            let audio = value.pointer("/result/audio").and_then(Value::as_str).context("A sentence has no audio")?;
            let wav = base64::engine::general_purpose::STANDARD
                .decode(audio)
                .map_err(|error| anyhow!("The audio of a sentence is broken: {error}"))?;
            Ok(Some(Event::Spoken { index, wav }))
        }
        Some("task.batch.done") => Ok(Some(Event::Done)),
        Some("error") => {
            bail!("{}", value.pointer("/error/message").and_then(Value::as_str).unwrap_or("the speech server failed"))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sentence_carries_its_seed_and_the_voice() {
        let voice = Voice { audio: "C:/voice.wav", text: Some("Привет") };
        let sentences = [
            Sentence { text: "Раз.", seed: 1, max_tokens: 64 },
            Sentence { text: "Два.", seed: 2, max_tokens: 80 },
        ];
        let body = request("higgs", Some(&voice), &sentences);
        assert_eq!(body["requests"][1]["text"], "Два.");
        assert_eq!(body["requests"][1]["options"]["seed"], 2);
        assert_eq!(body["requests"][1]["options"]["reference_text"], "Привет");
        assert_eq!(body["requests"][0]["voice_ref"]["path"], "C:/voice.wav");
    }

    #[test]
    fn events_come_out_whole_however_the_bytes_are_cut() {
        let stream = b"data: {\"type\":\"task.batch.result\",\"index\":3,\"result\":{\"audio\":\"UklGRg==\"}}\n\ndata: {\"type\":\"task.batch.done\"}\n\ndata: [DONE]\n\n";
        for size in [1, 7, 50, stream.len()] {
            let mut events = Events::default();
            let got: Vec<Event> = stream.chunks(size).flat_map(|part| events.push(part).unwrap()).collect();
            assert_eq!(got, vec![Event::Spoken { index: 3, wav: b"RIFF".to_vec() }, Event::Done]);
        }
    }

    #[test]
    fn a_server_error_is_told() {
        let error = Events::default().push(b"data: {\"type\":\"error\",\"error\":{\"message\":\"no memory\"}}\n").unwrap_err();
        assert_eq!(error.to_string(), "no memory");
    }
}
