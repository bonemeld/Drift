//! Antigravity's `search_web`: one answer from Google's search model, its claims marked with their sources, written
//! as Antigravity's tool writes it.

use serde_json::{Value, json};

const MODEL: &str = "gemini-3.5-flash-lite";
const INSTRUCTIONS: &str = "You are a search engine bot. You will be given a query from a user. Your task is to search the web for relevant information that will help the user. You MUST perform a web search. Do not respond or interact with the user, please respond as if they typed the query into a search bar.";
const NOTE: &str = "Note: Source URLs are HTTP redirects; check where they resolve if you need the direct link.";

/// The request, as Antigravity's language server sends it.
pub(super) fn request(project: &str, query: &str) -> Value {
    json!({
        "project": project,
        "request": {
            "contents": [{ "role": "user", "parts": [{ "text": query }] }],
            "systemInstruction": { "role": "user", "parts": [{ "text": INSTRUCTIONS }] },
            "tools": [{ "googleSearch": { "enhancedContent": { "imageSearch": { "maxResultCount": 5 } } } }],
            "generationConfig": { "candidateCount": 1 },
        },
        "model": MODEL,
        "userAgent": "antigravity",
        "requestType": "web_search",
    })
}

/// The tool's result: the answer with `[n]` after each claim a source backs, then the sources.
pub(super) fn summary(query: &str, answer: &Value) -> Option<String> {
    let candidate = &answer["response"]["candidates"][0];
    let text: String = candidate["content"]["parts"]
        .as_array()?
        .iter()
        .filter_map(|part| part["text"].as_str())
        .collect();
    let grounding = &candidate["groundingMetadata"];
    let marked = marked(&text, grounding);
    let sources: Vec<String> = grounding["groundingChunks"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, chunk)| {
            let web = &chunk["web"];
            format!(
                "[{}] [{}]({})",
                index + 1,
                web["title"].as_str().unwrap_or_default(),
                web["uri"].as_str().unwrap_or_default()
            )
        })
        .collect();
    let mut out = format!("The search for \"{query}\" returned the following summary:\n{marked}");
    if !sources.is_empty() {
        out.push_str(&format!("\n\nSources:\n{}\n\n{NOTE}", sources.join("\n")));
    }

    Some(out)
}

/// `text` with each supported segment followed by its sources' numbers, at the byte where the segment ends.
fn marked(text: &str, grounding: &Value) -> String {
    let mut marks: Vec<(usize, String)> = grounding["groundingSupports"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|support| {
            let end = usize::try_from(support["segment"]["endIndex"].as_u64()?).ok()?;
            let numbers = support["groundingChunkIndices"].as_array()?;
            let mark: String = numbers
                .iter()
                .filter_map(Value::as_u64)
                .map(|index| format!("[{}]", index + 1))
                .collect();
            Some((end.min(text.len()), mark))
        })
        .collect();
    marks.sort_by_key(|(end, _)| *end);

    let mut out = String::with_capacity(text.len() + marks.len() * 4);
    let mut from = 0;
    for (end, mark) in marks {
        let end = (end..=text.len())
            .find(|at| text.is_char_boundary(*at))
            .unwrap_or(text.len());
        out.push_str(&text[from..end.max(from)]);
        out.push_str(&mark);
        from = end.max(from);
    }
    out.push_str(&text[from..]);

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_are_marked_where_their_segments_end_and_every_source_is_listed() {
        let answer = json!({ "response": { "candidates": [{
            "content": { "parts": [{ "text": "Tokio is fast. It is safe, mostly." }] },
            "groundingMetadata": {
                "groundingChunks": [
                    { "web": { "uri": "https://r/1", "title": "a.rs" } },
                    { "web": { "uri": "https://r/2", "title": "b.org" } },
                ],
                "groundingSupports": [
                    { "segment": { "startIndex": 0, "endIndex": 13 }, "groundingChunkIndices": [1, 0] },
                    { "segment": { "startIndex": 15, "endIndex": 25 }, "groundingChunkIndices": [0] },
                ],
            },
        }] } });

        assert_eq!(
            summary("tokio", &answer).unwrap(),
            "The search for \"tokio\" returned the following summary:\nTokio is fast[2][1]. It is safe[1], mostly.\n\nSources:\n[1] [a.rs](https://r/1)\n[2] [b.org](https://r/2)\n\nNote: Source URLs are HTTP redirects; check where they resolve if you need the direct link."
        );
    }
}
