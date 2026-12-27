# Provider continuity in 3.0

2026-12-27, starting at `82a5dbb9d7`. This compares request construction and recovery, not
live model quality. No private conversations, provider sign-ins or live completions were needed.
An installed marker is evidence of a capability, not proof that a flag was on for a particular run.

## Installed clients

| Client inspected | Evidence | Consequence for Drift |
| --- | --- | --- |
| ChatGPT / Codex 26.1218.6710.0, Codex model list 0.179.0 | The bundled executable contains `compact_remote_v2`, `async_compaction` and `auto_compact_token_limit`. The Astra entry expects earlier requests to remain available after compaction. In the matching Codex source, `codex-rs/core/src/compact_remote_v2.rs` at `rust-v0.179.0`, the user history budget is 64,000 tokens. | Drift previously relied on the summarizer for anything older than the tail and split prompt. Recover recent user writing independently, mark it as history, and leave space for the current work. |
| Claude Desktop 19.39161.7.0 and Claude Code 2.1.354 | The CLI contains `postCompactFilesTokens`, `preservedSegment` and `todo_reminder`. The Claude Code context-window guide describes restoring instructions, plan, recent files, skills and active work. | Record open work independently of the summarizer. Drift already refreshes instructions and lists plans. A plan path is not a restored plan body; skill bodies and edited files are not automatically reloaded. |
| Antigravity 2.42.0 | Language server markers include `<CONTEXT_SUMMARY>`, recent chronological requests and rolling checkpoint fractions. | Its request adapter already builds a checkpoint with `Past.typed`. Do not append a second prompt history or replace its format. |
| LM Studio 0.4.13+1 | The app includes `contextOverflowPolicy`, `truncateMiddle`, `rollingWindow` and `reasoning_content`. | Use the loaded context when available. Scale history to the conversation model rather than assuming its maximum trained window or a particular server overflow policy. |

The Astra entry distinguishes 272,000 ordinary and 872,000 maximum context, with a 95%
effective fraction. Drift uses the maximum and can compact at 400,000 on Auto. The entry
also advertises Code Mode, Responses Lite, low verbosity, medium effort, effort updates
and no reasoning summary by default. Drift asks for automatic reasoning summaries.
These differences do not establish which context setting gives better answers. No
context preference or effort level was changed on that evidence.

## What the model actually sees

- A script can read 100 pages and return one boolean. Its nested calls are stored for inspection,
  not sent as independent tool results. Drift no longer suppresses a subsequent read on their
  strength or charges their hidden output against the tail. The native transcript groups the actions
  and keeps the wrapper available under the first action.
- If a retained tail begins midway through a turn, the next cold or overflow summary can start
  with assistant steps. Starting at the first user message discarded those steps. A regression
  forces two compactions and checks the second request contains the retained tool output.
- The direct DeepSeek Thinking Mode, Kimi Thinking Models and Z.ai Preserved Thinking guides
  require returning prior reasoning with tool history. Filling in an empty field is not equivalent.
  The direct adapters now retain finished reasoning for the same account and model, including
  multiple reasoning blocks. A custom compatible server does not inherit that policy.
- OpenRouter's Reasoning Tokens guide describes a sequence of structured details in streaming
  deltas. The gateway now stores the sequence on a signed block and replays it once, including
  when the only visible output was a tool call. Plain reasoning text cannot replace opaque data.

## Limits of the comparison

The factory review also covered Anthropic and its Bedrock, Vertex and MiniMax variants,
Google and Vertex, OpenAI and Meta, Ollama local and cloud, and the compatible routes
for Alibaba, xAI, OpenRouter and custom servers. Wire compatibility is not behavioral parity.
In particular, a recorded OpenRouter sequence cannot establish the behavior of every upstream.
Drift uses xAI Chat Completions, not its Responses encrypted reasoning path.
Meta's documentation could not be checked. No additional client installation was inspected.

For a quality comparison, run the same long task on fresh copies of a repository in both
clients, with the same model, effort, tools and permissions. Change a requirement partway
through, reassign a subtask, force two compactions and score the final diff, forgotten
constraints, repeated operations and verification results. Repeat before attributing an
outcome to the model or to a window size.
