# GPUI prototype

`crates/drift-gpui` draws Drift's window with GPUI (through GPUI Kit 1.1) instead of a webview, with the engine
linked in process. It exists to judge a port: it copies the look of the sidebar, chat header, transcript and
composer, and nothing else.

## What it does

- Lists workspaces and their conversations, newest first. A workspace's row folds its conversations away, and
  on hover offers a new thread; "Load more" and "Show less" page them; a conversation's row archives it on
  hover; the plus adds a folder as a workspace through the system's folder picker.
- Says everything in the web app's words: `build.rs` turns `src/i18n/en.ts` into a sorted table, and `i18n::t`
  looks a key up in it, so the two apps share one dictionary and a missing key shows as itself.
- Opens a conversation at its newest 200 messages and reads the page before as the list draws its first row,
  the view staying where it is, so scrolling up reaches the first message of any conversation (`--top` opens
  there, for a snapshot). The messages sit in a virtual list (GPUI Kit's `MessageScroller`), markdown through
  the kit's `TextView` with syntect highlighting, tool calls as one-line rows (running ones breathe) worded as
  the web app words them (`tools.rs` is `src/ui/tool-labels.ts`: a read's file and lines, a search's count, a
  patch's file or how many, a command's description or the command itself).
- Folds a turn's calls as the web app does (`transcript/groups.rs`): reads, searches and listings into one
  "Read 3 files, searched 2 patterns" row, runs of commands, fetches and other grouped kinds into one "Ran 2
  commands" row, across the steps of a turn; a step whose calls all joined the row above draws nothing. A row
  opens to its calls, and a call to its body (`transcript/body.rs`): a command and its output, a change as a
  diff, a read's lines, a subagent's prompt and answer, or any other tool's input and output. Each row says how
  long it took, counting on while it runs; a command that runs past five seconds opens by itself; a call waiting
  for leave says so. The turn's newest message shows "Thinking" with the heading of what the model reasons
  about. `--at N` opens at message N (`--top` is `--at 0`); `--stage open` opens every row, for a snapshot.
- A completed Code Mode script folds under its first ordinary tool action. Group counts reflect
  the actions themselves. Expand that action to inspect the script and its result, or find the
  source with transcript search. Standalone, failed and yielded scripts keep their own rows.
  A script can put a heading in a leading comment; JavaScript stays in the details.
- Consecutive rows fold into one by kind (`transcript/groups.rs`; Settings > General > Transcript): calls by their
  tool, subagents started, what they write while at work, how they ended, background commands that ended, notices
  (changed instructions, a restart, what plugins add) and thinking. A message holding only what the engine told the
  model does not end the run around it. A kind left out stands on its own between the runs. The kinds added in 3.0
  start ungrouped.
- Talks to the engine only through `src/engine/`: a `Client` of typed requests over a `Transport`, which today is
  the engine linked in process (`engine::Local`, the same routes through the router with no listener, and the
  event socket over channels) and later a connection to another computer's. Views never reach into the engine's
  store. At the socket's hello it reads everything it shows, and reads it again when told it fell too far behind.
- Draws from one design system (`src/design/`): `color` holds the ten bases of `src/styles/app.css` as tokens and
  the one in use, read by name (`color::ink()`), so `--theme BASE` or a later change repaints everything;
  `type_` the two faces; `motion` the few durations and the one curve every movement takes, with none at all
  when Windows is set to show no animations. No view names a colour, a face or a duration of its own.
- A request the engine refuses (a send, a stop, a new conversation) is said in a line over the composer, and
  text that could not be sent goes back into the box.
- Shows what waits on the user, from every conversation, as cards over the composer (`attention.rs`): a call
  asking leave with its target, the reason it asks and the proposed change (`diff.rs`), answered Allow, Always,
  Deny or Deny and stop; and a question with its options, a typed answer, steps for several questions, folding,
  and a strip to step through several waiting requests. A conversation waiting on either shows an amber dot in
  the sidebar, one at work a breathing accent dot. `--stage permission|question|async` (snapshot builds) draws a
  made-up request so a card can be looked at without a model asking.
- Under each prompt, on hover: the agent, model and time (in the user's own clock format, `clock.rs`), Undo
  back to it (Shift keeps the files) and Copy; under a turn's last reply: model, tokens, speed, cost and time,
  Copy and Fork from here. An undo hides the prompt and what followed, puts its text back in the composer, and
  lists the hidden prompts over the composer, each one click from coming back; files an undo left alone are
  named in the notice line.
- Lists commands when the composer starts with `/` (`slash.rs`): Drift's own (new, fork, spawn, archive, undo,
  redo, compact, theme) and the workspace's, a settled command's choices next, Up, Down, Tab, Enter and Escape
  as in the web app. A workspace command runs in the open conversation, or in a new one.
- Lists the workspace's files and folders after an `@` (`mention.rs`), ranked by the engine; a chosen file goes
  with the prompt as a mention the engine reads, a folder narrows the list.
- Attaches files (`attach.rs`) from the paperclip, a drop anywhere on the window, or an image pasted into the
  composer. Each is sniffed by its first bytes, then its name: text and tables go as text, images and PDFs as
  data URLs, archives, binaries and files over the web app's size limits are refused in the notice line. Staged
  files show over the text box with a thumbnail or icon, their size, and a remove button. A sent prompt shows its
  images as thumbnails (each decoded once, as it is first drawn) and other files as chips with their kind.
- Marks each sidebar row with what its conversation is doing (`sidebar.rs`, `work.rs`): amber while it waits on the
  user, an hourglass while it waits only on its background workers and commands (named on hover), a breathing dot at
  work, a ring for a queued worker, red after a refused prompt. Subagents' conversations nest under their parent,
  indented by depth, while they work, wait in the queue, wait on the user, or are open; a background worker shows
  the layers mark. Rows fork or archive from hover buttons; workspace tiles take two initials and the web app's
  hue for the folder. `--stage workers` draws a made-up worker tree.
- Opens a menu on a conversation's row (right click, `menus.rs`): rename in place (Enter or leaving the field keeps
  it, Escape drops it), back up to a file the user places (`drift-<title>-<date>.json`), move to another workspace,
  fork, archive. A workspace's row has the same from right click or its More button: edit its name and image in a
  dialog (`modal.rs`; images up to 512 KB are kept as they are), point it at another folder (refused while one of
  its conversations runs or when another workspace holds that folder), back up all its threads, import threads
  from a file, and remove it after a confirm. The engine gained `PATCH` and `DELETE /workspaces/{id}` with
  `workspace.updated` and `workspace.removed` events. Snapshot stages: `rename`, `edit-workspace`,
  `remove-workspace`, and `rclick=X,Y` to open a context menu (`stage.rs` holds every stage).
- Searches every workspace from one box under the sidebar's top bar (`search.rs`): titles first, ranked, then
  conversations whose text holds the words, each with the excerpt around the match highlighted and an Archived
  badge where it applies. The engine answers through `GET /search` a moment after typing stops; Up, Down and Enter
  pick a hit, which opens at the matching message (`seek_message`); Escape closes it. `--stage search=words`.
- Opens the archive from the sidebar's archive button (`archive.rs`): removed workspaces and archived threads,
  each with when it goes for good (seven days on) and a restore. Restoring a thread whose workspace was removed
  brings the workspace back too, then opens the thread. The engine gained `GET /workspaces/removed`; archived
  threads come from `GET /sessions?archived=true`. `--stage archive`.
- Lets the sidebar be arranged (`arrange.rs`): drag its edge between 192 and 480 points (double-click for 256),
  drag a workspace by its header to another place (a line shows the side it lands on; ones the saved order does not
  name sit above it), and, with the `dayDividers` preference, head each day's conversations Today, Yesterday, a
  weekday, or the date. Width and folds are kept in `ui.json`; the order is the engine's (`PUT /workspaces/order`, the
  `workspace.reordered` event), so a phone shows the PC's. A running turn whose open calls only wait on
  background work (a `process` wait, a waiting `task_output`) shows the hourglass, not the working dot. Stages:
  `dividers`, `drag=X,Y,X2,Y2` (held) and `drop=X,Y,X2,Y2`.
- Folds what rides on a prompt into notes (`transcript/note.rs`): a worker's result (open for its reply), a
  background command's exit (its command, output tail and full log), changed instructions by source, a plugin's
  context, and the engine's word to carry on. A prompt no one typed as text shows as a note in place of its
  bubble: an answer to a question, the orchestrator's nudge, or a slash command with what it sent.
- Says what went wrong with a reply: a stop or pause as a quiet line across the column; a safety refusal with
  the provider's policy area and explanation, what was new in the refused request (prompts, files, the calls just
  before it), and a retry on the model the provider suggests (`transcript/refusal.rs`); any other failure in red.
  A compaction's summary folds behind one line (open when it failed, with Retry compaction while it is the last
  word, which undoes the compaction prompt and compacts again).
- Shows what the model reasoned when the `showReasoning` preference is on: each reasoning part a folded
  "Thought" row with its heading ("Thinking", breathing, while it is written), between the calls it came between.
  While a turn waits to retry, a red line takes Thinking's place with what the provider said, the countdown and
  attempt, and Switch model, which opens the composer's model picker and moves the waiting turn onto the pick
  (engine `POST /sessions/{id}/retry`). Stages: `reasoning`, `retry`.
- Draws a subagent's call as its own row (`transcript/delegate.rs`): three dots orbiting while it works (resting
  grey when done or queued, red when it failed), its description, the layers mark when it runs in the background,
  its agent and, while it works, how many calls it has made and the one at work, and its time. Clicking it opens
  the subagent's conversation. A thread spawned from another opens on a "New thread" note holding its instruction,
  and double-clicking the header's title renames the conversation there. Stages: `click=X,Y`, `dclick=X,Y`.
- Lists subagents at work under their parent from what events say (`work.rs`). After missed events every conversation
  that had work going is read again, not only those that still have some, or what ended meanwhile would stay listed;
  and an answer keeps whatever events said since it was asked for. The sidebar looks up the newest task for each
  child by session id. The transcript takes one worker's progress at a time, not a copy of every task on each event.
  The background card builds finished rows only when expanded and draws just the nearby part of its task history.
- Adds `/subagent [seq|async] [model] <prompt>` (the user's own worker, engine `POST /sessions/{id}/subagent`),
  `/btw <question>` (a side answer in a card over the composer, never part of the conversation; Escape or its close
  button puts it away; `aside.rs`), and `/busy <count|off>` (how many background subagents to keep working).
  `/subagent` and `/busy` are offered only in a conversation the engine still runs. Stage: `aside`.
- Draws a command's body as the web app does (`transcript/shell.rs`): the command in its own pane with an accent `$`,
  the output under it scrolled to its end and following new lines until scrolled up, a copy button on each, the
  engine's cut middle as a rule saying how much was left out with Open full output, Drift's notes under it, or for
  a command that went on in the background its process (state, time, newest line, Open for its address, Stop). The
  row's header shows the time limit while it runs and "Timed out after" once it ran out. Stage: `shell`; stages
  chain as `shell+hover=X,Y`.
- Shows the pictures tool calls returned (`transcript/picture.rs`), read by hash from `GET /blobs/{hash}` as rows
  draw them and decoded off the window's thread, kept within 64 MB of pixels (those on screen always stay): up to
  three thumbnails and a count at a closed row's end, a read picture as its body under its path, a returned one
  under a call's output, a generated image under its row. Stage `scroll=X,Y,DY` scrolls the list.
- Ends a turn that changed files with a card (`transcript/edited.rs`): "Edited N files" with its totals, each file
  with its lines added and taken away, a subagent's files marked "by" it (from its task record's edits), and Undo,
  which asks "Undo this turn?" for four seconds before going back to the turn's prompt. Until the review panel
  arrives (step 6) the card lists every file; then it shows three and See all, each opening the review.
  A message the engine writes itself (a subagent's, an ended command's, a nudge) does not end the turn, so the card
  and the line under the reply come once, after the last reply.
- Draws a code review's `report_findings` call as its card (`transcript/findings.rs`): the review, its level and
  count, a tally of outcomes, findings by file (a fixed one struck through, "Plausible" where the review was not
  sure, the summary and failure on hover), each finding's outcome taken from the latest later report of it, Apply
  fixes (sends the open findings as a prompt, queued behind a running turn) and Re-run review (`/review` or
  `/audit` again at its level). A report holding only outcomes shows on the card of the findings it settles. Walk
  through in diff comes with the review panel (step 6).
- Right-clicking an edit, write or patch row opens its files (`transcript/files.rs`): Open file, and Open at change
  at the line of the first change, for each file a patch touched. Files open through `editor.rs`, ported from the
  web shell: in the editor the environment names or the first usual one installed (VS Code, Cursor, Windsurf, Zed,
  Sublime Text, Notepad++) at the line, else with the system's handler, and a program or script is only shown in
  its folder. A shell output's Open full output goes the same way.
- The question card's stack strip, with several requests waiting, ends with a picker of them all (what each asks,
  whether a turn waits on it, its thread) that brings any one forward. Attention stages chain too
  (`question+click=X,Y`).
- Manages models from the model picker's sliders button: every connected provider's models, each or a whole provider turned on or off for the picker, providers dragged into the order the picker lists them; kept in `ui.json`.
- Shows a model's details from its row in the model manager: abilities, window and longest reply, prices by tier, and its own compaction point, saved to the engine's settings; Escape steps back to the list.
- Puts the provider's mark on the model chip, cut from the web app's sprite (`providers/<id>.svg`), and two switches below the levels (`modes.rs`): Ultra, at any level, and Persistent where the model lists it. Each is on for the open conversation, or held for the next one until its first prompt; the level chip shows their marks while they are on. Neither is listed as a level.
- Shortcuts by the web app's actions and default combos, the user's own kept in `ui.json`: Ctrl+/ and Ctrl+. open the model and level lists, and the composer, search, attach, rename, archive and Ultra ones run where their features exist.
- Settings (sidebar button, `settings` shortcut) as a dialog with its sections down the left; sections join as they are built. Providers: makers' routes under one row as tabs, connected first, then suggestions until anything is; API keys, browser sign-ins (pasted code, device code, or caught by the engine), Disconnect, and accounts (rename, reorder, Cyber Verification, Fast mode only, sign out, last reported limits). Usage limits: each linked provider's plan windows, one block per account, from the engine's `GET /providers/{id}/usage`; the context meter's card shows the account the next turn would use.
- Providers also shows LM Studio's models (ready, not loaded, or loaded under 32K) with Refresh and an API token, Ollama's address, models and context limit, and a connected provider's options (Cache for an hour on the routes that take it). `--stage provider=id` opens a row.
- `/account` (`account.rs`) pins the chat to one of its provider's accounts, or `auto` for the account order; it
  is offered only with two or more accounts, and a chat not yet started keeps the pick for its first prompt.
  Account switches, slowed Fast turns and reported limits arrive as provider events and show as notices.
- Until there is a workspace and a model, the composer says which is missing and a click on it adds a workspace or
  opens Settings > Providers; sending without a model opens Settings too.
- Docks over the composer (`dock.rs`): the todo list, and background work (subagents launched in the
  background and commands), each folded to one line with progress and what runs now. Opened, rows show state,
  To front and Stop as icons, how long it took at the right, and a way into the subagent; a command's row opens on
  its newest output, read each second while it runs. On a phone a row is its name: an icon coloured by its state
  says what it is, and a tap on a subagent's name opens it. Ended work folds under Finished.
- A call's header offers To background while the turn waits on it (a command, or a subagent of a listed
  conversation), and To front for one the turn left running in the background (`transcript/tool_move.rs`), as an
  icon. It, the pictures a call returned, the time and the chevron stand at the right edge of every tool row
  (`tool::end`).
- The review panel (`review.rs`) right of the chat, from the header's diff button, Ctrl+Shift+G, or a file in a
  turn's edited-files card (three files, then See all): a turn's changes, uncommitted ones, all changes since the
  main line, another branch or a recent commit, picked from a searchable list in its header. Every file is one
  kit `Diff` list with sticky headers, folded unchanged runs, syntax colour, Collapse all, and a button to open
  the file; binary, large and unavailable files say so. Its left edge drags to resize.
- Walk through in diff on a review's findings card, or a click on one finding, opens the review panel at them
  (`walk.rs`): a codebase review's files as they are, else the branch's changes since the main line. Each finding
  is a note under its line, marked when the line moved or changed since; a stepper over the diff goes between
  them, sends the open ones to be fixed, or dismisses one, which also drops it from the card's open count.
- Comments on review lines (`comments.rs`): the kit's add button beside a hovered line, or after a selection,
  opens a note under it (Enter saves, Escape gives up); saved ones show under their lines with Edit and Delete and
  as chips over the composer, and go with the next prompt as one `review-comments.md` the model reads.
- Shows the conversation's browser beside the chat (the header globe or Ctrl+Shift+B): its tabs, an address bar, a
  dialog the page holds and the page streamed in process, driven by clicks, scrolling and typing; Ctrl+V pastes the
  user's clipboard and what the page copies lands on it. The edge drags to resize and double-click resets it.
- Opens the debug dock from the context meter: the meter's card kept open and every message, each unfolding to its
  JSON; its edge drags to resize.
- Opens a picture over the whole window from the transcript, a sent file or a staged one: fitted, zoomed with the
  wheel, the toolbar or keys about the pointer, dragged to pan, double-clicked to zoom in or back.
- Follows links in replies: a web address opens in the browser, a file (`path#L12` or `path:12` for a line) opens in
  a preview over the window: Markdown read, code in a read-only editor at its line, CSV and TSV as a table, a picture
  in the image viewer, a PDF page by page through Windows' own renderer, HTML as a still page (`page.rs`) with its
  source and the live page in the conversation's browser a click away. Audio and video open in the system's player;
  anything else opens in the editor.
- Settings opens on General: day dividers; command output (collapsed, open while running, open), which call kinds
  group, the edited files card; which files preview; auto-accept, reasoning, tool errors open; compaction and how
  summaries fold. Each control saves as it changes, to `ui.json` or to the engine.
- Settings > Appearance: every base as a small window in its own colours, ten accents or the base's own, and the
  interface's face; each repaints at once, markdown included, and is kept in `ui.json`.
- Settings > Code: the code face, size and tab width, wrapping in previews and diffs, line numbers in diffs, and
  whether a changed line is marked by a symbol, a bar or its background; a sample diff shows each choice.
- Alerts when a conversation finishes, fails or waits on you: a sound, and a Windows notification while the window is
  not in front, which opens that conversation when clicked. A turn that fails midway says so, one you stopped says
  nothing, and a subagent's end is left to its parent. Settings > Notifications picks which, and each one's sound.
- Settings > Shortcuts: click an action's keys and press new ones; a shortcut has one action, so taking one in use
  leaves its old action without. Keys move between conversations and workspaces, back and forward through the ones
  visited, open one by its place (Ctrl+1 to Ctrl+9), and hide the sidebar. What has no action yet is not listed.
- The composer's shield switches auto-accept for the open conversation, as Ctrl+Shift+A does, and is lit while on; it is
  fixed while Settings has it on for every conversation.
- Ctrl+K opens the command palette: every action with its shortcut, then workspaces, then conversations.
- Ctrl+F finds in the open conversation: the whole of it is read while the bar is open, replies mark each match, a folded row opens while the cursor is in it, and a call counts once. A sidebar search result opens with its words marked.
- Alt and the arrows walk the messages (with Shift, the prompts alone), ringing the one they are on; Ctrl+C copies it and Escape lets go.
- Ctrl+Shift+E puts the keyboard in the sidebar: arrows walk it, Left and Right fold and open, Enter opens, F2 renames, Delete archives.
- Ctrl with plus, minus and 0 zooms the interface. Appearance sets that and the text size of each area, icon size and how round corners are. Views give design sizes to `px`, `text_px`, `icon_px` and `corner_px` in `design/scale.rs`, never to GPUI's own `px`.
- Settings > Execution (`settings/tools.rs`, `websearch.rs`, `images.rs`): background commands and their time limit, which the engine now keeps itself (`shellTimeoutMs`), subagent limits, resumed turns, prompt cache warming, tool loading, web search keys and image generation. Text boxes there come from `settings/fields.rs`: a saved one saves on Enter or when it is left, a draft waits for its button. Rows that open come from `settings/panel.rs`.
- Settings > Browser (`settings/browser.rs`): the browser tool and how it starts, each browser with its download and path, and the open workspace's drift.json setup and stored sign-ins.
- Settings > Language servers (`settings/languages.rs`): each server with its state, install, guide, check and switch. A server that stops at once is reported with what it printed (`Client::last_words` in the engine).
- Settings > Permissions (`settings/permissions.rs`): the rules every workspace follows, edited and then saved, and what one workspace always allows, grouped by the access it gives.
- Settings > MCPs (`settings/mcp/`), also `/mcp` and the MCPs shortcut: each server with its state, sign-in, plug for this workspace and switch for all, and a page to add or change one. Saved secrets are fetched only when their eye is pressed.
- Settings > Skills (`settings/skills.rs`): the user's skills, the open workspace's, packs and what bundles bring, each with its switch. Its Registry tab (`settings/registry/`) lists what Drift's registry and the user's own sources offer; the engine reads them (`/registries/plugins`) and their logos (`/pictures`), so the UI fetches nothing.
- Settings > Plugins (`settings/plugins/`): components and bundles with their switches, a page for each bundle's parts, and one form (`form.rs`) for a plugin's own settings, what a registry entry asks before installing, and the values a bundle's servers name.
- Settings > Prompts (`settings/prompts/`): each model family's base prompt, and every agent with its prompt, model, reasoning level, tools and rules. Only what differs from an agent's definition is saved, and the engine keeps it (`config/overrides.rs`). Agents are added as files, deleted, or turned off here. The rules list is shared with Permissions (`settings/rules.rs`).
- Settings > MCPs has a Registry tab (`settings/mcp/directory.rs`, `install.rs`): the user's own registries, GitHub's hundred most starred servers, and what GitHub's and the official registry find for a search. The engine reads them (`/registries/mcp`, `crates/drift-engine/src/mcp/directory/`) and works out how each entry can be run; an entry whose command line is not plainly a package, image or https address is refused. Arrow keys walk the installed servers: left and right turn one off and on here, Enter edits it.
- Settings > Storage (`settings/storage.rs`): what messages, images, undo history and shell output take, how many threads there are, and buttons to clean up and compact. The engine does the work (`/storage`, `crates/drift-engine/src/storage.rs`), so a phone sees the same page. Settings > About shows the version and the website.
- Settings > Remote Access (`settings/remote.rs`): turning it on, the addresses to type, the tunnel, browser access with its password and certificate, and the devices let in. `crates/drift-remote` is the gateway, moved out of the Tauri shell: it serves the engine's own API under `/engine` and has no command table of its own, so a phone app from before 3.0 is told to update (`drift_pairing::API_VERSION` 2). It keeps 2.6's tables and certificates, so linked devices stay linked. A device asking to connect is answered in a dialog over everything (`linking.rs`). A browser can sign in but has no interface to load until the phone's is built.
- A search box over Settings (`settings/search.rs`) finds rows by title and description; Enter or a click goes to the row's section.
- The thinking indicator (`thinking.rs`) is one of four figures, in grey, the accent or every hue, at three speeds, with text after it if wanted; a turn that only waits on background work shows an hourglass and what it waits on. Settings > Appearance has both, and hides the todo, background work and undone cards over the composer.
- Drafts (`drafts.rs`): each conversation, and each workspace's next one, keeps its own text, files and comments while another is open. Up in an empty composer brings back the last 100 prompts sent, and Down goes forward again.
- Dictation (`voice/`, off until turned on in Settings > Voice): a microphone button listens over WASAPI at 16 kHz, cuts what it hears where the speaker pauses (`phrases.rs`), and puts each phrase into the draft it was spoken into, in order. A quiet microphone in a silent room is still heard, because the level that counts as speech follows the room's hum. A phrase that could not be transcribed waits with Retry and Discard. The engine transcribes, on this computer or with a provider.
- Reads a reply aloud (`voice/reading.rs`) with Windows' own voices or a provider's, on its button or as each reply finishes: prose only, code blocks and tables named, paths by file name (`speakable.rs`). A new prompt, Stop, or another conversation ends it. Snapshot builds play muted.
- Runs once to a data folder: opening Drift again brings the running window to the front, and the installed app will
  not start beside a running 2.6 on the same data.
- Opens its window where it was left, on the same screen, at the same size and maximized or not, as long as enough of
  its top edge is still on a screen to drag it by.
- Uses the installed app's data, sign-ins and notification identity only when it is the installed copy (an
  `uninstall.exe` beside the exe); a build run from anywhere else keeps its own in `%LOCALAPPDATA%\drift-gpui`.
- Stops the gateway, background commands and browsers as it closes.
- Opens on the conversation that was open last, or a new one in the workspace that was.
- Carries 2.6's settings over the first time the installed app opens its data: the interface's from a copy of the web
  view's storage, the shell limit and changed agents from the database. The microphone, this computer's reading voice
  and the window's place are chosen again. Nothing of 2.6's is changed, so it still opens as it was.
- Looks for a newer release at start and every four hours when it is the installed copy (General, "Check for updates on
  startup"), offers it in the title bar, and on a click downloads the installer, checks its signature and version against
  the key releases are signed with, and hands over to it.
- Shows an orchestrator's status as a note under its reply, not as the block it wrote for the engine.
- Takes colours of the user's own: an accent from a picker, and a Custom base mixed from three colours, which can
  start as a copy of any other base. A picture can lie behind the conversation, with how much of it shows and how
  blurred it is; it is kept in the data folder, scaled down.
- Colours code in diffs as well as in replies, in six palettes (Code, Syntax theme). Diffs are read on a thread of
  their own and drawn plain until then; HLSL and Slang are read as C++.
- Fades a reply's words in as they are written, at a speed the user picks; code blocks have a Copy button and scroll
  sideways unless Wrap code is on; Page Up and Page Down in the composer turn the conversation's pages; a short
  citation such as `mod.rs:12` opens the one file the conversation touched that ends so; cards over the composer tuck
  behind it or stand apart; the taskbar icon is the logo in the accent, in the shade the taskbar's own colour needs.
- Marks the words being found inside tools' output, commands and diffs, with a bar beside the call the cursor is in.
- Subagents: a worker can start as a copy of the conversation (`fork`), in its own worktree (`worktree`), or with a
  limited number of turns (`max_turns`). The model can list all its workers, stop them all, and a worker can write to
  the conversation that launched it or to a sibling; such a message shows on the prompt as "Message from a subagent".
  A prompt typed in a subagent's conversation names no agent unless another was picked, so the subagent keeps its own.
- A reply cut off at its output limit that the turn went on after says "Carried on" on a quiet line, with the limit
  it hit inside. The error card is only for the one that ended the turn.
- **Typing on the phone** (`web/typing.rs`). A phone's keyboard composes every word and goes back to one it wrote to
  correct it. GPUI's web platform adds the new word without taking the old one away ("WhaWhat"), so on a touch screen
  it hears of no composing and takes each edit from what changed in its hidden field.
- **After a crash it opens again** (`desk/reopen.rs`), and the turns it cut off go on. A second `drift.exe` without a
  window waits for the first to end and starts it again when it ended by a crash after at least a minute; closing or
  ending Drift does not count. It is needed because a graphics driver that crashes takes the process with it, engine
  and all, and Windows' own restart does nothing where error reporting is off.
- **Selecting text on the phone.** The kit's own handles are small knobs that nothing outside it can change, so
  `crates/drift-gpui/vendor/gpui-base` is its `gpui-base` 1.1.0 with four files changed, patched in by `Cargo.toml`:
  `touch_selection.rs` draws Android's drops under the line at both ends of a selection, and `input/base/touch.rs` and
  `state.rs` keep the caret a tap placed for four seconds, open the menu (Paste, Select All) when it is tapped again,
  and let its handle move it. The handle under the composer's caret is drawn in `caret.rs`. `text/state.rs` lays out
  texts of up to 64 KB at once instead of 4 KB: a longer reply came in empty and grew a moment later, so scrolling up
  into it jumped to its top. To take a new version of the kit, carry those four over, and run its own tests there
  (`cargo test --lib --no-default-features --features gpui-fast,test-support base::touch`). Android's web view refuses
  its page the clipboard, so in the phone app Paste reads it through the app (`/app/api/clipboard`).
- **In a browser and on the phone.** The same window builds to WebAssembly: `bun scripts/web-app.ts` (needs
  `wasm-bindgen` at the lock file's version and `wasm-opt`; `--quick` for trying a change) writes
  `crates/drift-gpui/web/dist`. What the two hosts do differently is in `src/desk` and `src/web`, which give the
  window the same names: how it starts, its files, its preferences, its engine. In a browser the engine is behind the
  page's own origin at `/engine`, and events are read again from where they stopped after the way there is cut. A page
  shown again after five seconds out of sight, or more than 300 events behind, connects at once and reads everything
  as it is now instead, as replaying each event took longer than opening the app afresh. Icons
  and fonts are in `icons/` and `fonts/`, as a page has neither. A folder is picked from the engine's own
  (`/folders`), and a file is previewed through it (`/file`), which shows a paired device only what is in a workspace.
- Lays itself out for a phone under 640 pixels wide (`phone.rs`): the sidebar or one conversation at a time, pickers
  and dialogs as sheets from the bottom edge, settings as a list and then a section, rows and buttons a finger can
  hit, and a long press where a mouse right-clicks. The composer says a model without its maker and Extra high as
  xhigh (`choice::brief_model`). The back button closes what is open before it leaves a
  conversation. Fingers are followed by `web/touch.rs`, not by GPUI, which settles their way by the first
  few points and throws a list at the quickest they went. GPUI hears of a finger once its way is clear, a slant
  scrolls unless it leans the way the sidebar opens, a scroll that ends up further sideways than it ever was up or
  down goes over to the sidebar, and every pan ends for it as a cancelled one, so it never
  throws. Code and tables keep a sideways step from everything else even with nowhere to go, so the sidebar asks
  whether the first step moved them (`last_horizontal_scroll_claim`). If it did, they keep the whole swipe. A fresh
  swipe starting at the left edge can open the sidebar. GPUI
  sends each step of a finger to where it came down, which boxes slide under as the page scrolls, so what the first
  step scrolled keeps the finger and what it throws (`wheel.rs`). A tap only stops a coasting list
  when it lands on that list; anywhere else it presses. Two fingers on an open picture zoom it about their middle,
  one moves it. What a finger throws is measured by Chromium's fit of its last 100 ms and coasts on Android's curve
  (`finger.rs`), so one that slowed down before it lifted stays where it is. The touches handed
  on to GPUI carry their own `offsetX` and `offsetY`: Android's WebView divides those by the screen's density in an
  event a page made, which no desktop browser does, so changes to touch are tried in the emulator's WebView. The chat's scrollbar ends above a
  composer that fills the width.
- Lists the computers a phone can drive at `/app/computers` (`computers.rs`, calls in `web/computers.rs`): opens or
  forgets a linked one, finds those nearby, and asks one by its address with the code both screens show. The page is
  one `index.html` whose script and module are named by their contents, the module kept only brotli-packed; the
  phone's proxy and the gateway send it packed.
- Runs in a browser with its sounds, read aloud and dictation from the browser's own microphone (`src/web/sound.rs`),
  and in the phone app with the phone's own duties (`src/web/phone.rs`, `docs/android.md`): Back, bars in the page's
  colour, notifications while out of sight with Allow and Deny, things shared from other apps, and a lock. What is
  worth telling the user is decided in one place, `drift-types/src/alert.rs`, for the window and the phone alike. A
  browser's own notifications work once allowed under Notifications.
- Remote Access serves the same window to browsers: `desk/remote.rs` carries `web/dist` in the exe when it was built
  before it, as the release workflow does; an exe built without it has no browser version.
- Shows the Drift of a linked computer in the same window, from the menu in the sidebar's heading, its tabs or
  Ctrl+Alt and an arrow or digit, or in a window of its own. Each computer's goes on while another shows, and they
  share one look (`docs/remote.md`).
- In a browser, files dropped on the page and images pasted into it go with the prompt too, taken from the page's own
  events as GPUI is given neither (`web/files.rs`).
- The splash (`splash.rs`) covers the window until the first read is in, takes no clicks, and leaves as a wave, a fade
  or a lift; a browser's page shows the same mascot while it downloads. The mascot (`mascot.rs`) moves only in what is
  already drawn, so it costs no redraw. The empty pane (`empty.rs`) asks a new user for a folder, then a model, and
  otherwise shows a line picked afresh. About's jellyfish (`jellyfish/`) is 2.6's meshes and shading drawn by a small
  rasterizer off the window's thread, as GPUI takes no shaders of an app's own; it stops while the window is behind
  others. `--stage splash|splash-out` draws the splash.
- The Solid phone pages are gone: the phone app and the browser both run the app itself, so `app.html` and `src/app`'s
  pages went, and `docs/voice.md` describes 3.0's dictation and reading aloud.
- Every language has every string 3.0 added, and each has its own order for a day, month and year
  (`common.date.short`, `common.date.long`).
- Speaks any of the 18 languages, chosen in Settings > General and carried over from 2.6; the change shows at once in
  every window. `build.rs` puts every dictionary in the exe and the web page, each in the order of the English keys,
  and a string a language lacks is English. Dates and times follow the chosen language, or the system's own format in
  English.
- Draws right-to-left text in reading order, with GPUI Kit 1.1 on Zed's own GPUI 0.3 (it was drawn backwards before).
  GPUI cannot mirror a layout, so an Arabic window keeps its sidebar on the left; `dress` in `app.rs` holds the kit's
  own controls to the same.
- Shows every character in a browser and the phone app. The page's own fonts have Latin, Greek, Cyrillic, arrows and
  box drawing; the device's draw emoji, Chinese, Japanese and Korean; and eighteen more scripts (`fonts/scripts`, 16
  to 400 KB each) are fetched from whoever served the page the first time one is shown (`web/fonts.rs`). Licenses are
  in `fonts/OFL.txt`; Cascadia Code goes by Drift Code there, as its license asks of a cut copy.
- Notifications are taken back: once the last request of a conversation is answered, or the conversation is opened,
  what Windows or the browser still lists of it goes.
- A conversation read far back lets its oldest messages go once its end is in view and no search is open: over 1,000
  of them, the newest 600 stay, and scrolling up reads the others again.
- The phone's notifications follow the app's language: changing it hands the phone its words again. Android's question
  about running in the background comes only when watching is switched on.
- A turn of the wheel glides to its end everywhere, a box inside a page scrolls to its own end first, and a press of
  the middle button scrolls toward the pointer until the next press; with animations off in Windows the wheel steps as
  before. The kit's message list takes the wheel as soon as it hears it, so `wheel::first` is the window's first child
  and hears it sooner, and a box inside a page (`wheel::nested`) listens in the same early pass.
- Menus and pickers stay inside the window. The kit can show them past its edge, on a surface above it, but GPUI draws
  tooltips in the window, so they would be covered.
- Every tool call has an icon for what it does (`Call::icon` in `tools.rs`); a group has the one its calls share, or
  that of what its heading names first. A failed call has the failure mark instead, and a subagent its circling dots.
  An MCP server's tool has a plug, and only those count as MCP tools.
- What a command was, what it printed, a tool's other text, a background process's output and the lines of a diff can
  be selected with the pointer and copied (`spot::Sought::selectable`), on through whatever text follows.
- Until a model is connected the message box is locked: no typing, pasting, dropped files, dictation or last prompt; a
  click on it opens Providers, or adds the first workspace.
- A question is a compact numbered list with your own answer typed in place: one click or a number key in an empty
  message box picks an answer and moves on, Enter sends. A permission shows what always allowing covers, and refusing
  can tell the model what to do instead.
- Movement comes from design/motion.rs: switches, segmented choices, fold arrows and the sidebar spring between their
  two looks and stay still when first drawn; menus, cards and settings pages rise a few pixels into place, dialogs
  settle down. None of it runs when Windows has animations off.
- Shows a Codex script as its first line of work, opening to the highlighted source and what it put out, and names the
  Ultra and Persistent levels.
- Draws tables with columns as wide as they need, wrapping only down to a width that can be read and then scrolling
  sideways. On a phone a table with a long text in it is written a row at a time, each cell after its column's name
  (`stacked.rs`).
- The composer lies over the foot of the chat: messages fade out behind it, the chat's scrollbar runs the window's
  full height, and the wheel turned over the composer scrolls the chat. The transcript keeps room for it
  (`transcript::cover`), and the composer's own scrolling boxes keep the wheel to themselves (`wheel::nested`).
- A side panel narrows before the chat gets under 360 px, and in a narrow composer the model's name gives way first,
  so its buttons stay in view.
- Workspaces are dragged into order in the sidebar (`reorder.rs`): the group follows the pointer and the others make
  room. Font pickers list the installed fonts, each in its own face and without symbol fonts (`desk/fonts.rs`), and
  the window buttons are drawn as Windows' own, with restore while maximised (`caption.rs`).
- Draws prompts as Markdown by 2.6's rules (`prose.rs`): what a person typed keeps its backslashes, `#`, `>`, `*`, `_`
  and tags as typed, while code, lists, tables and links are drawn; a prompt an agent wrote is full Markdown; one of
  2,000 characters or over 40 lines is shown exactly. In replies too a single line break is kept, a tag nothing closes
  is text, and a lone large number is no list.
- Stop ends only the turn; once it has ended, a second Stop names the workers and commands still running and stops
  them. A prompt that could not be sent goes back in the box with its files and comments, and sending it again uses
  the same submission id, so the engine takes it once (`drafts.rs`). A new chat can start in its own worktree, and the
  header names its branch.
- In the message box Esc closes a side answer, then stops the turn, and Tab changes the agent; with nothing focused,
  typing and Page Up or Down go to the chat; Shift+F10 opens the menu of the sidebar row. Double-clicking a path
  copies it whole, and a name that is cut off says itself whole when pointed at.
- Pictures that Markdown names, as `![]()` or `<img>`, draw in previews, replies, subagent answers and side answers
  (`named.rs`): a relative path starts at the document's folder, or at the workspace for a reply. Files are read
  through the engine, so a phone sees only what is in a workspace; a network share is never opened and nothing is
  fetched from the web. Turning image previews off leaves them out.
- An HTML preview is drawn by the engine (`GET /file/page`, `browser/chromium/still.rs`): a hidden Chrome or Edge with
  a profile of its own lays the page out once, hands back pictures of the whole of it and ends. It runs no scripts and
  has no network. Each request it makes is answered by the engine with a picture, style or font from this computer,
  for a phone only from a workspace, or refused; going to another page is called off. A page is drawn down to 32,768
  device pixels, and says so when it goes on. Text in it cannot be selected; the source can. Its tests need a browser,
  so they do nothing on a builder without one.
- Takes audio and video by paperclip, drop or mention. The chip shows how long it is, and says "as a path" with the
  reason in its hint when the chosen model cannot take it. A sent recording plays in the conversation; a video opens
  in the system's player, or is saved here from another computer (`docs/attachments.md`)
- Queues a prompt behind the running turn with Alt+Enter or an Alt-click on send (`queue.rs`); the conversation's
  queue shows over the composer, each prompt editable in place (its files kept), sent now as a steer, or
  discarded, with the reason one could not start. `--stage queue|queue-edit` draws a made-up queue.
- Shows how full the open conversation's context is in the header (`meter.rs`): a ring and a percentage from the
  newest reply's usage since the last summary, against the chosen model's window, amber from 70% and red from 90%.
  Hovering opens the window, an estimated split of what fills it (system and tools, prompts, replies, tool
  results), what is left before compaction (the engine's own `compaction_point`), the cost, and the last cache
  miss. `--stage hover=X,Y` rests the pointer at a window point, so any hover state can be snapshotted.
- Chooses the agent, model and thinking level from the composer's three pickers (`picker.rs`: a chip opening a
  list with a search box, groups, and the arrow keys, Enter and Escape). What a prompt runs with (`choice.rs`)
  is what the conversation picked, else what it last ran with, else what this device last chose; the model list
  is each connected provider's newest of a family from the last half year. The device's last choices and the
  sidebar's folded workspaces are kept in `ui.json` in the data dir (`prefs.rs`).
- Sends from the composer (Enter; Shift+Enter for a new line), starts a conversation in the chosen workspace, and
  stops a running turn.
- Draws its own frame: the header holds minimize, maximize and close, and the header and sidebar top drag the window.

Everything else (settings, docks, attachments, tool bodies, subagent views) is not
there; its buttons are drawn but do nothing.

## Running it

It has its own Cargo workspace and toolchain (Rust 1.100, which GPUI Kit needs), so the app's build never sees it:

```sh
cd crates/drift-gpui
cargo build --release
```

The Windows build compiles GPUI's shaders with `fxc.exe`; when it is not on `PATH`, set `GPUI_FXC_PATH` to the
Windows SDK's (`C:/Program Files (x86)/Windows Kits/10/bin/<version>/x64/fxc.exe`).

`drift-gpui [--live] [--data-dir DIR] [--app-accounts] [--session ID] [--prompt TEXT]` opens `%LOCALAPPDATA%\drift-gpui` by
default, never the app's data: two engines on one `drift.db` would both think they own it. It reads the user's own
`~/.config/drift` like the app does. Its sign-ins are its own, in a protected file of its data dir, so it has
none until it can sign in: a second engine on the app's keychain polls usage on the same accounts and can renew a
token at the same moment as a running Drift, whose renewal then fails. `--app-accounts` takes that risk for a
turn on real providers, and is for when Drift is closed. `--live` has a build that is not installed take the
installed app's place: its data, sign-ins, 2.6's interface settings and its Remote Access port. It does not start
while 2.6 runs, and 2.6 does not start beside it. It never updates itself.

`--snapshot FILE.png [--wait SECONDS]` (in a build with `--features snapshot`) draws the window offscreen through the
kit's test support and quits, which is how its look is checked without capturing the screen. The window never
shows and takes no focus; since a hidden window gets no frames of its own, the snapshot draws one every 150 ms
through the wait and keeps the last, so lists and icons have settled. It needs a process that can show windows:
over SSH GPUI starts headless and opens none, so the build comes from the builder and the snapshot is drawn on a
desktop. A debug build embeds the kit's icons (`rust-embed`'s `debug-embed`), or it would look for them on the
builder's disk.

## Measured

On a slimmed copy of a real `drift.db` (8 newest conversations per workspace), opening the largest conversation
(20,287 messages, its newest 400 loaded):

| | GPUI prototype (release) | Drift 2.6 (Tauri + WebView2) |
| --- | --- | --- |
| Executable | 55 MB | 68 MB |
| Processes | 1 | 1 + 6 WebView2 |
| Working set | 127 MB | 242 MB + 1,029 MB WebView2 |
| Private memory | 128 MB | 312 MB + 1,768 MB WebView2 |

Drift's figures are the running app after hours of use with many conversations opened, so they are an upper bound,
not a like-for-like load.

## What a port would still need

- Every view not listed above, from 147 Solid components; the transcript's tool bodies, diffs and docks are most of
  the work.
- Syntax themes and grammars: Shiki's TextMate grammars, including the ones plugins add, become syntect's.
- PDF and HTML previews, the jellyfish, and microphone capture, which the browser gives for free today.
- The remote and Android clients, which run the web UI: a GPUI desktop means keeping two UIs or dropping them.
- Tests: the bun UI tests drive a DOM; GPUI views test through `#[gpui_kit::test]` instead.
