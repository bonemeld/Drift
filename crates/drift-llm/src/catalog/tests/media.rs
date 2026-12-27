use serde_json::json;

use crate::catalog::Catalog;

#[test]
fn a_listed_modality_becomes_the_routes_own_limits_and_survives_the_cache() {
    let provider = |id: &str| {
        let model = json!({ "id": "m", "name": "M", "family": "kimi",
            "modalities": { "input": ["text", "audio", "video"] } });
        (
            id.to_string(),
            json!({ "id": id, "name": id, "models": { "m": model } }),
        )
    };
    let routes = ["google", "openai", "moonshotai", "xai", "openrouter", "deepseek"];
    let listed: serde_json::Map<_, _> = routes.into_iter().map(provider).collect();
    let fresh = Catalog::parse(&json!(listed).to_string()).unwrap();
    let cached = Catalog::parse(&serde_json::to_string(&fresh.providers).unwrap()).unwrap();

    for catalog in [fresh, cached] {
        let of = |provider| {
            let model = catalog.model(provider, "m").unwrap();
            (model.audio.clone(), model.video.clone())
        };
        assert!(matches!(of("google"), (Some(_), Some(_))));
        assert!(matches!(of("openai"), (Some(audio), None) if audio.seconds == Some(1200)));
        assert!(matches!(of("moonshotai"), (None, Some(video)) if video.together == Some(500)));
        assert!(matches!(of("openrouter"), (Some(_), Some(video)) if video.together == Some(500)));
        assert_eq!(of("xai"), (None, None), "a route with no form for them gets a path");
        assert_eq!(of("deepseek"), (None, None));
    }
}

#[test]
fn a_users_own_model_takes_what_their_config_says() {
    let config = json!({ "mine": { "baseUrl": "http://127.0.0.1:9/v1", "models": { "omni": { "video": true } } } });
    let catalog = Catalog::parse("{}")
        .unwrap()
        .with_user(&serde_json::from_value(config).unwrap());
    let omni = catalog.model("mine", "omni").unwrap();

    assert!(omni.audio.is_none() && omni.video.is_some());
}
