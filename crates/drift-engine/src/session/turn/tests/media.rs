//! Audio and video put with a prompt: sent whole to a model that takes them, and otherwise named by path.

use base64::Engine as _;
use drift_types::media::{Media, MediaRule};

use super::*;
use crate::llm::{Attached, Block};

const CLIP: &[u8] = include_bytes!("../../../../../drift-types/src/media/probe/samples/clip.mp4");

fn rule() -> MediaRule {
    MediaRule {
        mimes: vec!["video/mp4".into()],
        size: 1_000_000,
        request: 2_000_000,
        seconds: Some(60),
        together: None,
        count: None,
        tokens_per_second: 300,
    }
}

fn part(url: String) -> Part {
    Part::File {
        mime: "video/mp4".into(),
        name: "my clip.mp4".into(),
        url,
        path: None,
        image: None,
        media: None,
    }
}

/// A clip as a phone sends it, with no path.
fn sent_clip() -> Part {
    let data = base64::engine::general_purpose::STANDARD.encode(CLIP);
    part(format!("data:video/mp4;base64,{data}"))
}

async fn ask(h: &Harness, files: Vec<Part>) {
    let mut asked = prompt("what is in it?");
    asked.parts.extend(files);
    h.provider.push(text("a test card"));
    h.engine.submit(&h.session.id, asked).await.await_ok();
    until_idle(h).await;
}

/// What the last request said and carried of media.
fn last(h: &Harness) -> (String, Vec<Attached>) {
    let requests = h.provider.requests.lock().unwrap();
    let request = requests.last().unwrap();
    let files = request.messages.iter().flat_map(|message| &message.blocks);
    let files = files.filter_map(|block| match block {
        Block::Media(file) => Some(*file.clone()),
        _ => None,
    });

    (texts_sent(request).join("\n"), files.collect())
}

fn kept(h: &Harness) -> (String, Media) {
    let parts = transcript(h).into_iter().flat_map(|message| message.parts);
    let mut files = parts.filter_map(|row| match row.part {
        Part::File { url, media, .. } => Some((url, media?)),
        _ => None,
    });
    files.next().unwrap()
}

#[tokio::test]
async fn a_clip_goes_whole_to_a_model_that_takes_it_and_stays_out_of_the_conversation() {
    let h = harness().await;
    mutate_model(&h, |model| model.video = Some(rule()));

    ask(&h, vec![sent_clip()]).await;

    let (said, files) = last(&h);
    let data = base64::engine::general_purpose::STANDARD.encode(CLIP);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].base64, data);
    assert!(
        said.contains("[The video above is my clip.mp4 (video/mp4, 8 KB, 2 s), also at "),
        "{said}"
    );

    let (url, media) = kept(&h);
    assert!(url.starts_with("file:///"), "{url}");
    assert_eq!((media.size, media.millis), (CLIP.len() as u64, Some(2000)));
    assert_eq!(std::fs::read(&files[0].path).unwrap(), CLIP, "its tools can work on it");
    assert_eq!(h.engine.store.blob(&media.hash.unwrap()).unwrap().unwrap(), CLIP);
}

#[tokio::test]
async fn a_model_that_cannot_take_a_clip_gets_its_path_and_why_and_a_switch_sends_it() {
    let h = harness().await;
    ask(&h, vec![sent_clip()]).await;

    let (said, files) = last(&h);
    assert!(files.is_empty());
    assert!(said.contains("takes no video. It is at "), "{said}");

    for (change, why) in [
        (
            MediaRule { size: 100, ..rule() },
            "it is over the 1 KB one video file may be",
        ),
        (
            MediaRule {
                seconds: Some(1),
                ..rule()
            },
            "it is over the 1 s ",
        ),
        (
            MediaRule {
                mimes: vec![],
                ..rule()
            },
            "takes no video/mp4",
        ),
    ] {
        mutate_model(&h, |model| model.video = Some(change));
        ask(&h, vec![]).await;
        let (said, files) = last(&h);
        assert!(files.is_empty() && said.contains(why), "{said}");
    }

    mutate_model(&h, |model| model.video = Some(rule()));
    ask(&h, vec![]).await;
    assert_eq!(last(&h).1.len(), 1, "each request decides anew");
}

#[tokio::test]
async fn a_clip_its_provider_refuses_goes_by_path_and_the_turn_goes_on() {
    let h = harness().await;
    mutate_model(&h, |model| model.video = Some(rule()));
    let refused = crate::llm::Error::api(
        400,
        "invalid_request_error",
        "Video input is not supported by this model.",
    );
    h.provider.push_error(refused);

    ask(&h, vec![sent_clip()]).await;

    let (said, files) = last(&h);
    assert!(files.is_empty() && said.contains("provider refused it"), "{said}");
    assert_eq!(kept(&h).1.refused_by, ["anthropic/claude-sonnet-4-5"]);
    assert!(transcript(&h).iter().all(|message| message.info.error.is_none()));

    ask(&h, vec![]).await;
    assert!(last(&h).1.is_empty(), "it is not tried again");
}

#[tokio::test]
async fn a_file_of_the_users_stays_where_it_is_and_is_written_out_again_once_gone() {
    let h = harness().await;
    let outside = h._dir.join("holiday.mp4");
    std::fs::write(&outside, CLIP).unwrap();
    let url = reqwest::Url::from_file_path(&outside).unwrap().to_string();

    ask(&h, vec![part(url)]).await;
    let own = crate::tool::canonical(&outside).to_string_lossy().into_owned();
    let (said, _) = last(&h);
    assert!(said.contains(&own), "{said}");

    std::fs::remove_file(&outside).unwrap();
    ask(&h, vec![]).await;
    let (said, _) = last(&h);
    assert!(!said.contains(&own), "{said}");
    let scratch = crate::tool::conversation_scratch(&h.engine.store, &h.session.id);
    let copies: Vec<_> = std::fs::read_dir(scratch).unwrap().flatten().collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(std::fs::read(copies[0].path()).unwrap(), CLIP);
}

#[tokio::test]
async fn a_rule_against_reading_a_file_holds_for_one_attached_too() {
    let h = harness().await;
    mutate_model(&h, |model| model.video = Some(rule()));
    let clip = h._dir.join("ws/clip.mp4");
    std::fs::write(&clip, CLIP).unwrap();
    std::fs::write(
        h._dir.join("ws/drift.json"),
        json!({ "permissions": [{ "kind": "read", "pattern": "clip.mp4", "decision": "deny" }] }).to_string(),
    )
    .unwrap();

    ask(&h, vec![part(reqwest::Url::from_file_path(&clip).unwrap().to_string())]).await;

    let (said, files) = last(&h);
    assert!(files.is_empty() && said.contains("a rule forbids reading it"), "{said}");
}

#[tokio::test]
async fn a_mentioned_clip_goes_as_one_and_what_is_not_media_goes_by_path() {
    let h = harness().await;
    mutate_model(&h, |model| model.video = Some(rule()));
    let clip = h._dir.join("ws/clip.mp4");
    std::fs::write(&clip, CLIP).unwrap();
    let mut mention = part(reqwest::Url::from_file_path(&clip).unwrap().to_string());
    if let Part::File { mime, .. } = &mut mention {
        *mime = "text/plain".into();
    }
    ask(&h, vec![mention]).await;
    assert_eq!(last(&h).1.len(), 1);

    let broken = base64::engine::general_purpose::STANDARD.encode(b"not really a video at all");
    ask(&h, vec![part(format!("data:video/mp4;base64,{broken}"))]).await;
    let (said, files) = last(&h);
    assert_eq!(files.len(), 1, "only the real one");
    assert!(said.contains("takes no video/x-unrecognized"), "{said}");
}
