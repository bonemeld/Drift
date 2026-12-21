/// Plan usage for `provider`, one entry per account; the engine's `drift_llm::usage` asks the providers.
#[tauri::command]
pub(crate) async fn provider_usage(
    native: tauri::State<'_, crate::native::Native>,
    provider: String,
) -> Result<Option<Vec<drift_engine::llm::usage::AccountUsage>>, String> {
    let engine = native.engine().clone();
    let accounts = engine.account_credentials(&provider).await;
    drift_engine::llm::usage::provider_usage(&provider, accounts).await
}
