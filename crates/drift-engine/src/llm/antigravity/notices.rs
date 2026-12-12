//! What Antigravity tells its model between turns: a background task that ended, a timer that fired, a subagent's
//! reply, each as a `<SYSTEM_MESSAGE>` written as Antigravity 2.40 writes them.

use crate::session::types::Part;

/// What every one of them starts with.
pub(crate) const PREAMBLE: &str = "The following is a <SYSTEM_MESSAGE> not actually sent by the user. It is provided by the system as important information to pay attention to.";
/// A schedule's wait, told apart from a command the model ran by this comment at its end.
pub(crate) const TIMER: &str = "# schedule";
/// A command's `NotificationTimeoutSeconds` wait, followed by the command's process id, which the notice is from.
pub(crate) const STILL_RUNNING: &str = "# still running";

/// The notice for one of Drift's engine-made parts, or `None` for any other part.
pub(crate) fn notice(part: &Part, at_ms: i64) -> Option<String> {
    match part {
        Part::ProcessExit {
            process_id,
            command,
            description,
            exit_code,
            output,
            log,
            ran_ms,
            ..
        } => {
            let log = super::file_uri(log);
            let reminds = command.split_once(STILL_RUNNING).map(|(_, of)| of.trim());
            if let (Some(0), Some(of)) = (exit_code, reminds) {
                return Some(message(at_ms, of, true, description));
            }
            let (high, content) = match exit_code {
                Some(0) if command.ends_with(TIMER) => (true, description.clone()),
                Some(code) => {
                    let seconds = ran_ms.unwrap_or_default() / 1000;
                    (
                        true,
                        format!(
                            "Task id \"{process_id}\" finished with result:\nDuration: {seconds}s\nCommand exited with code {code}.\n\nCommand output:\n{output}\nLog: {log}"
                        ),
                    )
                }
                None => (
                    false,
                    format!(
                        "Task id \"{process_id}\" was canceled with result:\nTool execution was canceled\nLog: {log}"
                    ),
                ),
            };
            Some(message(at_ms, process_id, high, &content))
        }
        Part::TaskResult {
            worker_session_id,
            text,
            ..
        } => Some(message(at_ms, &super::conversation_id(worker_session_id), true, text)),
        _ => None,
    }
}

fn message(at_ms: i64, sender: &str, high: bool, content: &str) -> String {
    let priority = if high { "HIGH" } else { "LOW" };
    let at = time::OffsetDateTime::from_unix_timestamp(at_ms / 1000).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let at = at
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();

    format!(
        "{PREAMBLE}\n\n<SYSTEM_MESSAGE>\n[Message] timestamp={at} sender={sender} priority=MESSAGE_PRIORITY_{priority} content={content}\n</SYSTEM_MESSAGE>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exited(command: &str, exit_code: Option<i32>) -> Part {
        Part::ProcessExit {
            process_id: "proc_1".into(),
            command: command.into(),
            description: "timer fired".into(),
            exit_code,
            output: "done\r\n".into(),
            log: "C:/logs/p.log".into(),
            restarted: false,
            ran_ms: Some(22_400),
        }
    }

    #[test]
    fn an_ended_command_a_cancelled_one_and_a_timer_read_as_antigravity_s() {
        let at = 1_797_085_196_000;

        assert_eq!(
            notice(&exited("Start-Sleep 20; Write-Output done", Some(0)), at).unwrap(),
            "The following is a <SYSTEM_MESSAGE> not actually sent by the user. It is provided by the system as important information to pay attention to.\n\n<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-12T14:19:56Z sender=proc_1 priority=MESSAGE_PRIORITY_HIGH content=Task id \"proc_1\" finished with result:\nDuration: 22s\nCommand exited with code 0.\n\nCommand output:\ndone\r\n\nLog: file:///C:/logs/p.log\n</SYSTEM_MESSAGE>"
        );
        let cancelled = notice(&exited("Start-Sleep 60", None), at).unwrap();
        assert!(cancelled.contains("priority=MESSAGE_PRIORITY_LOW content=Task id \"proc_1\" was canceled with result:\nTool execution was canceled\nLog: file:///C:/logs/p.log\n</SYSTEM_MESSAGE>"), "{cancelled}");
        let timer = notice(&exited("Start-Sleep -Seconds 5 # schedule", Some(0)), at).unwrap();
        assert!(
            timer.ends_with("priority=MESSAGE_PRIORITY_HIGH content=timer fired\n</SYSTEM_MESSAGE>"),
            "{timer}"
        );
        let mut reminder = exited("Start-Sleep -Seconds 5 # still running proc_9", Some(0));
        if let Part::ProcessExit { description, .. } = &mut reminder {
            *description = "Background command is still running after 5s: Start-Sleep 40; Write-Output done".into();
        }
        assert!(
            notice(&reminder, at).unwrap().ends_with(
                "sender=proc_9 priority=MESSAGE_PRIORITY_HIGH content=Background command is still running after 5s: Start-Sleep 40; Write-Output done\n</SYSTEM_MESSAGE>"
            ),
            "from the command, as captured"
        );
    }
}
