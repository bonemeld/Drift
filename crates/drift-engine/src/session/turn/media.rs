//! Audio and video a conversation holds: kept with the prompt that brought them, there as files for the model's tools,
//! and named by path once a provider refuses them.

use super::*;

/// A model as an attached file names one that refused it.
pub(super) fn key(model: &ModelRef) -> String {
    format!("{}/{}", model.provider, model.model)
}

/// The hashes of the audio and video files `request` carries.
pub(super) fn sent(request: &Request) -> Vec<String> {
    let blocks = request.messages.iter().flat_map(|message| &message.blocks);
    blocks
        .filter_map(|block| match block {
            llm::Block::Media(file) => file.media.hash.clone(),
            _ => None,
        })
        .collect()
}

impl Engine {
    /// Keeps the files a prompt brought with its message. One that cannot be kept is still on disk, where requests
    /// look next.
    pub(super) fn keep_media(&self, message_id: &str, files: &[Vec<u8>]) {
        for bytes in files {
            let _ = self.store.put_blob(message_id, bytes);
        }
    }

    /// Makes each attached file ready for a request to `model`: one gone from where it was (a cleared temporary
    /// folder, a restored backup) is written out again, and one its provider refused is marked.
    pub(super) fn ready_media(&self, session_id: &str, model: &ModelRef, messages: &mut [llm::ChatMessage]) {
        let key = key(model);
        for block in messages.iter_mut().flat_map(|message| &mut message.blocks) {
            let llm::Block::Media(file) = block else { continue };
            file.refused = file.media.refused_by.contains(&key);
            if Path::new(&file.path).exists() {
                continue;
            }
            let Some(hash) = &file.media.hash else { continue };
            let bytes = self.store.blob(hash).ok().flatten();
            let placed = bytes
                .and_then(|bytes| crate::session::attach::place(&self.store, session_id, &file.name, hash, &bytes));
            if let Some(path) = placed {
                file.path = path.to_string_lossy().into_owned();
            }
        }
    }

    /// After `model`'s provider refused a request with the files `hashes`: they go to it by path from now on, and the
    /// refused reply goes. False when the conversation has none of them.
    pub(super) fn name_refused_media(&self, session_id: &str, reply: String, model: &str, hashes: &[String]) -> bool {
        let mut named = false;
        let window = self.request_window(session_id).unwrap_or_default();
        for mut row in window.into_iter().flat_map(|message| message.parts) {
            let Part::File { media: Some(media), .. } = &mut row.part else {
                continue;
            };
            if !media.hash.as_ref().is_some_and(|hash| hashes.contains(hash)) {
                continue;
            }
            media.refused_by.push(model.to_string());
            if self.store.save_part(&row).is_ok() {
                self.hub.publish(Event::PartUpdated { part: row });
                named = true;
            }
        }
        if named {
            self.discard_refused_reply(session_id, reply);
        }

        named
    }
}
