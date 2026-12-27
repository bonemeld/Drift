use super::*;

fn rule() -> MediaRule {
    MediaRule {
        mimes: vec!["video/mp4".into()],
        size: 10_000_000,
        request: 20_000_000,
        seconds: Some(300),
        together: Some(500),
        count: Some(3),
        tokens_per_second: 300,
    }
}

fn model(context: u64) -> Model {
    let mut model: Model = serde_json::from_value(serde_json::json!({ "id": "m", "name": "M" })).unwrap();
    model.limit.context = context;
    model.video = Some(rule());
    model
}

fn clip(size: u64, seconds: Option<u64>) -> Facts<'static> {
    Facts {
        mime: "video/mp4",
        size,
        millis: seconds.map(|seconds| seconds * 1000),
    }
}

#[test]
fn a_file_is_taken_only_within_every_limit() {
    let model = model(1_000_000);
    let alone = |file| model.take_media(file, &mut Carried::default());
    let other = |mime| Facts {
        mime,
        ..clip(1000, Some(1))
    };

    assert_eq!(alone(clip(10_000_000, Some(300))), Ok(()));
    assert_eq!(alone(other("audio/wav")), Err(Refusal::Kind));
    assert_eq!(alone(other("video/avi")), Err(Refusal::Format));
    assert_eq!(alone(clip(10_000_001, Some(1))), Err(Refusal::Size(10_000_000)));
    assert_eq!(alone(clip(1000, Some(301))), Err(Refusal::Length(300)));
    assert_eq!(alone(clip(1000, None)), Err(Refusal::UnknownLength));
}

#[test]
fn files_share_what_a_request_carries() {
    let model = model(1_000_000);
    let mut carried = Carried::default();

    assert_eq!(model.take_media(clip(1000, Some(300)), &mut carried), Ok(()));
    let full = carried;
    assert_eq!(
        model.take_media(clip(1000, Some(201)), &mut carried),
        Err(Refusal::Room)
    );
    assert_eq!(carried.data, full.data, "one that does not go takes no room");
    assert_eq!(model.take_media(clip(1000, Some(100)), &mut carried), Ok(()));
    assert_eq!(model.take_media(clip(1000, Some(100)), &mut carried), Ok(()));
    assert_eq!(
        model.take_media(clip(1000, Some(0)), &mut carried),
        Err(Refusal::Room),
        "a fourth is one too many"
    );

    let mut pictures = Carried {
        data: 19_999_000,
        ..Carried::default()
    };
    assert_eq!(model.take_media(clip(1000, Some(1)), &mut pictures), Err(Refusal::Room));
}

#[test]
fn a_video_never_fills_the_context() {
    let small = model(100_000);

    assert_eq!(small.take_media(clip(1000, Some(166)), &mut Carried::default()), Ok(()));
    assert_eq!(
        small.take_media(clip(1000, Some(167)), &mut Carried::default()),
        Err(Refusal::Context)
    );
}
