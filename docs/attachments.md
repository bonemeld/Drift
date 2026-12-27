# Attachments

Drift resolves attachments from their filename, declared MIME type, and common file signatures before staging them. File picker, drag-and-drop, and clipboard files all use the same path.

## Supported types

- Images remain native image prompt parts and keep thumbnail/lightbox rendering.
- Audio and video are files: each request sends them whole or names their path, as [below](#audio-and-video).
- UTF-8 text, source, and configuration files are sent as readable prompt text with a filename and language header. Their chips show line counts and a hover preview.
- CSV and TSV files are delimiter-sniffed and sent as a bounded Markdown table with row and column counts.
- PDFs are parsed in a PDF.js worker. Drift extracts up to 12 pages and 100,000 characters, renders the first page as the staging thumbnail, and tells the model when extraction was truncated.

Archives, executables, databases, opaque binaries, and legacy/binary spreadsheet formats are rejected before staging. Limits are type-specific: 2 MiB for text, 5 MiB for CSV/TSV, 10 MiB for images, 20 MiB for PDFs and audio, and 40 MiB for video.

Text, CSV, and PDF drafts retain only bounded readable content and metadata, not base64 copies of their source files. Native media remains encoded as a data URL until the prompt is admitted, after which the draft is cleared.

## Audio and video

Few models take either, and each provider has its own limits, so an attached recording is never refused. A model that
takes it gets the file. Any other gets its path, what it is and why it was not sent, and can work on it with its tools:
`ffprobe`, frames, a transcript.

**What is kept.** The part's `url` is where the file is, never its data, so conversations stay small. In the app on this
PC that is the user's own file, left where it was. From a phone or another computer it is a copy in the conversation's
scratch folder, which the model may use without asking. The bytes of a file up to 50 MB are also kept in the blob store
under the part's `media.hash`: requests are built from there, `GET /blobs/{hash}` plays it, and a file that has gone is
written out again. A larger one is only a path, so it must be on the engine's computer. A read rule that denies the file
holds here too.

**What it is** is read from its own headers, not its name (`drift-types/src/media/probe.rs`): its type and how long it
plays. A length a file does not say is never made up, and a model that limits length then gets the path.

**The choice is made for every request** (`drift-llm/src/media.rs`), so switching models mid-conversation sends what was
a path before, or the reverse. The newest files get the room there is, and all of them together may take at most half of
the model's context. The app asks the same code, so a chip says "as a path" before the prompt is sent.

**A refusal is remembered.** When a provider rejects a request that carried audio or video, those files are marked for
that model (`media.refusedBy`) and the step runs again with their paths. This is what makes it safe to try a route whose
documentation is thin, or a sign-in that lacks what the API has. Summaries name the files and carry none.

A model takes a kind when models.dev lists it as an input and the route is one of these
(`drift-llm/src/catalog/media.rs`), read from each provider's documentation in December 2026:

| Route | Audio | Video | Limits |
| --- | --- | --- | --- |
| Google | yes | yes | 100 MB a request, 10 videos |
| Vertex | yes | yes | 20 MB a request, 10 videos |
| OpenAI | yes | no | 20 minutes and 50 MB of base64 a file |
| Moonshot | no | yes | 500 seconds of video a request, 100 MB |
| MiniMax | no | yes | 30 minutes and 50 MB a file, 20 videos |
| Alibaba | yes | yes | 10 MB of base64 a file, 20 minutes |
| Meta | WAV, MP3 | MP4 | not stated; 50 MB of base64 assumed, as for images |
| Z.ai | no | yes | 200 MB by link; base64 is not described, so 20 MB is tried |
| OpenRouter | yes | yes | not stated; 20 MB a file, and Kimi's and Qwen's own limits |

OpenAI takes video only through its `video_read` tool loop, which Drift does not run, so a video goes to it as a path. A
model of the user's own in `drift.json` takes them when it says `"audio": true` or `"video": true`, in the forms Chat
Completions servers share.
