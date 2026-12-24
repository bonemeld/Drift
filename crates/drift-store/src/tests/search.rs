use super::*;
use crate::sessions::NewSession;
use crate::tests::store;
use drift_types::session::{Part, Role, ToolStatus, Visibility};

fn workspace(store: &Store, path: &str) -> String {
    store.add_workspace(path, "w", "").unwrap().id
}

fn session(store: &Store, workspace: &str, title: &str, updated: i64, parent: Option<&str>) -> String {
    let visibility = match parent {
        Some(_) => Visibility::Hidden,
        None => Visibility::Sibling,
    };
    let session = store
        .create_session(NewSession {
            workspace_id: workspace,
            parent_id: parent,
            visibility,
            title,
            agent: "build",
            model: None,
        })
        .unwrap();
    store
        .lock()
        .execute(
            "UPDATE session SET updated_at = ?2 WHERE id = ?1",
            rusqlite::params![session.id, updated],
        )
        .unwrap();
    session.id
}

/// A message holding one part; its id.
fn said(store: &Store, session: &str, part: Part) -> String {
    let message = store.create_message(session, Role::User, None).unwrap();
    store.add_part(&message.id, session, part).unwrap();
    message.id
}

fn text(store: &Store, session: &str, text: &str) -> String {
    said(store, session, Part::Text { text: text.into() })
}

#[test]
fn titles_come_first_ranked_then_text_newest_first_with_the_message_that_matched() {
    let store = store();
    let here = workspace(&store, "C:/work");
    let inner = session(&store, &here, "Fix the swapchain", 300, None);
    let prefix = session(&store, &here, "Swapchain resize", 100, None);
    let old = session(&store, &here, "Older thread", 100, None);
    let new = session(&store, &here, "Newer thread", 200, None);
    let first = text(&store, &old, "the vulkan swapchain resize path");
    text(&store, &new, "unrelated");
    let matched = text(&store, &new, "checking the Vulkan swapchain again");
    text(&store, &inner, "swapchain words too");

    let found = store.search("swapchain", None).unwrap();
    let order: Vec<&str> = found.iter().map(|hit| hit.session_id.as_str()).collect();
    assert_eq!(
        order,
        [&prefix, &inner, &new, &old],
        "titles by rank, then text by date, each once"
    );
    assert_eq!(found[2].message_id.as_deref(), Some(matched.as_str()));
    assert_eq!(found[3].message_id.as_deref(), Some(first.as_str()));
    assert!(found[2].excerpt.as_deref().unwrap().contains("Vulkan swapchain"));
    assert!(found[0].message_id.is_none());
}

#[test]
fn scopes_to_one_workspace_and_skips_removed_ones_and_subagents() {
    let store = store();
    let here = workspace(&store, "C:/here");
    let elsewhere = workspace(&store, "D:/other");
    let gone = workspace(&store, "E:/gone");
    for (workspace, title) in [(&here, "Here"), (&elsewhere, "Elsewhere"), (&gone, "Gone")] {
        let session = session(&store, workspace, title, 100, None);
        text(&store, &session, "shared keyword");
    }
    let parent = store.search("shared", Some(&here)).unwrap()[0].session_id.clone();
    let child = session(&store, &here, "Child", 150, Some(&parent));
    text(&store, &child, "shared keyword in a worker");
    store.remove_workspace(&gone).unwrap();

    let scoped = store.search("shared keyword", Some(&here)).unwrap();
    assert_eq!(
        scoped.iter().map(|hit| hit.title.as_str()).collect::<Vec<_>>(),
        ["Here"]
    );
    assert_eq!(store.search("shared keyword", None).unwrap().len(), 2);
}

#[test]
fn only_what_was_said_matches_and_archived_conversations_say_so() {
    let store = store();
    let here = workspace(&store, "C:/work");
    let thread = session(&store, &here, "Thread", 100, None);
    let call = Part::ToolCall {
        call_id: "c".into(),
        name: "grep".into(),
        input: serde_json::json!({ "pattern": "delegated finding" }),
        status: ToolStatus::Done,
        title: None,
        output: None,
        metadata: None,
        started_at: None,
        finished_at: None,
    };
    said(&store, &thread, call);
    assert!(store.search("delegated finding", None).unwrap().is_empty());

    text(&store, &thread, "a delegated finding, said");
    store.set_session_archived(&thread, true).unwrap();
    let found = store.search("delegated finding", None).unwrap();
    assert!(found[0].archived);
}

#[test]
fn wildcards_quotes_and_line_breaks_match_as_typed() {
    let store = store();
    let here = workspace(&store, "C:/work");
    let thread = session(&store, &here, "Thread", 100, None);
    text(&store, &thread, "50% done with \"quotes\" and a\nbreak");
    assert_eq!(store.search("50%", None).unwrap().len(), 1);
    assert!(store.search("%%", None).unwrap().is_empty());
    assert!(store.search("_o", None).unwrap().is_empty());
    assert_eq!(store.search("\"quotes\"", None).unwrap().len(), 1);
    assert_eq!(store.search("a\nbreak", None).unwrap().len(), 1);
    assert!(store.search(" a ", None).unwrap().is_empty(), "too short");
}

#[test]
fn excerpts_center_the_match_on_one_line() {
    let long = format!("{} needle {}", "before ".repeat(40), "after\n".repeat(40));
    let window = excerpt(&long, "needle");
    assert!(window.contains("needle") && !window.contains('\n'));
    assert!(window.starts_with('\u{2026}') && window.ends_with('\u{2026}'));
    for character in ['\u{212a}', '\u{130}'] {
        let short = format!("{character} needle");
        assert_eq!(excerpt(&short, "needle"), short);
    }
}

#[test]
fn what_is_being_written_is_found_once_it_is_whole_and_what_is_deleted_is_not() {
    let store = store();
    let here = workspace(&store, "C:/work");
    let thread = session(&store, &here, "Thread", 100, None);
    let mut reply = store.create_message(&thread, Role::Assistant, None).unwrap();
    store
        .add_part(
            &reply.id,
            &thread,
            Part::Text {
                text: "half a zebra".into(),
            },
        )
        .unwrap();
    text(&store, &thread, "a zebra, steering it");
    assert!(store.search("zebra", None).unwrap().is_empty());

    reply.status = drift_types::session::MessageStatus::Done;
    store.save_message(&reply).unwrap();
    assert_eq!(
        store.search("ZEBRA", None).unwrap()[0].message_id.as_deref(),
        Some(reply.id.as_str())
    );
    assert!(!store.index_spoken().unwrap());

    store
        .lock()
        .execute("DELETE FROM message WHERE id = ?1", [&reply.id])
        .unwrap();
    assert_eq!(store.search("zebra, steering", None).unwrap().len(), 1);
    store.delete_session(&thread).unwrap();
    let left = |table: &str| -> i64 {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        store.lock().query_row(&sql, [], |row| row.get(0)).unwrap()
    };
    assert_eq!((left("spoken"), left("spoken_upto")), (0, 0));
}
