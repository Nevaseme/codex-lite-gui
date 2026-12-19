//! A Page's live document, as the original's Pages editor syncs it (`state-4ac93ccd06d2.js`):
//! `POST /pages/{id}/realtime-token`, then a WebSocket room that carries Yjs v1 updates.
// shortcut: nothing opens a Page yet; the read-only Page tab (#1721) is the first caller.
#![allow(dead_code)]

use crate::*;
use anyhow::bail;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use yrs::updates::decoder::Decode as _;
use yrs::{
    Array as _, ArrayRef, GetString as _, Map as _, MapRef, Out, TextRef, Transact as _, Update,
};

/// `requested_scope` of a realtime token.
#[derive(Clone, Copy)]
pub(crate) enum Scope {
    Read,
    Write,
}

/// One top-level block: the original stores each as Markdown under its `kind`.
#[derive(Debug, PartialEq)]
pub(crate) struct Block {
    pub id: String,
    pub kind: String,
    pub markdown: String,
}

/// An open room: dropping it closes the socket.
pub(crate) struct Connection {
    pub room: bridge::Room,
    pub frames: async_channel::Receiver<String>,
}

/// Asks for a token, opens the room and sends `sync_step_1`. Blocks: call off the UI thread.
pub(crate) fn connect(host: &dyn host::Host, page_id: &str, scope: Scope) -> Result<Connection> {
    // The original's `Bt`: the room is routed by the Page ID through the subprotocol.
    ensure!(
        (1..=200).contains(&page_id.len())
            && page_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b)),
        "invalid Page ID for realtime routing"
    );
    let scope = match scope {
        Scope::Read => "read",
        Scope::Write => "write",
    };
    let mut request = super::request(
        "POST",
        &format!("/pages/{page_id}/realtime-token"),
        Some(json!({"requested_scope": scope})),
    );
    let host::Request::Http(http) = &mut request else {
        unreachable!("space requests are HTTP");
    };
    http["headers"]["X-Pages-Realtime-Edge-Capable"] = "1".into();
    http["headers"]["X-OpenAI-Pages-Realtime-Host"] = "ws".into();
    let grant = host::json_body(&host.fetch(&request)?)?;
    let mut url = url::Url::parse(
        grant["endpoint"]
            .as_str()
            .context("realtime token has no endpoint")?,
    )?;
    let token = grant["token"]
        .as_str()
        .filter(|token| !token.is_empty())
        .context("realtime token is empty")?;
    url.query_pairs_mut().append_pair("token", token);
    if let Some(grant) = grant["authorization_grant"]
        .as_str()
        .filter(|grant| !grant.is_empty())
    {
        url.query_pairs_mut()
            .append_pair("authorization_grant", grant);
    }
    let (room, frames) =
        bridge::Room::connect(url.as_str(), &format!("pages-realtime-room.{page_id}"))?;
    room.send(json!({"type": "sync_step_1", "state_vector": "AA=="}).to_string())?;
    Ok(Connection { room, frames })
}

/// The Page's Yjs document: `title`, `topLevelBlockIds` and `blocksById`.
pub(crate) struct Document {
    doc: yrs::Doc,
    title: TextRef,
    order: ArrayRef,
    blocks: MapRef,
    /// `committed_sequence` of the last applied server update; `None` until `sync_step_2`.
    sequence: Option<u64>,
}

impl Default for Document {
    fn default() -> Self {
        let doc = yrs::Doc::new();
        Self {
            title: doc.get_or_insert_text("title"),
            order: doc.get_or_insert_array("topLevelBlockIds"),
            blocks: doc.get_or_insert_map("blocksById"),
            doc,
            sequence: None,
        }
    }
}

impl Document {
    /// Applies one server frame; returns whether the content changed.
    /// An `Err` means the room must be dropped: an `error` frame, a sequence gap or a bad update.
    pub(crate) fn receive(&mut self, frame: &str) -> Result<bool> {
        let frame: Value = serde_json::from_str(frame)?;
        match frame["type"].as_str() {
            Some("sync_step_2") => {
                ensure!(
                    frame["document_type"] == "page",
                    "expected_page, got {}",
                    frame["document_type"]
                );
                self.apply(&frame)?;
                self.sequence = Some(sequence(&frame["committed_sequence"])?);
                Ok(true)
            }
            Some("committed_update") => {
                let Some(current) = self.sequence else {
                    return Ok(false);
                };
                let next = sequence(&frame["sequence"])?;
                if next <= current {
                    return Ok(false);
                }
                ensure!(next == current + 1, "resync_required");
                self.apply(&frame)?;
                self.sequence = Some(next);
                Ok(true)
            }
            Some("resync_required") => bail!("resync_required"),
            Some("error") => bail!("{}", frame["code"].as_str().unwrap_or("error")),
            _ => Ok(false),
        }
    }

    fn apply(&mut self, frame: &Value) -> Result<()> {
        let update = BASE64.decode(frame["update"].as_str().context("frame has no update")?)?;
        self.doc
            .transact_mut()
            .apply_update(Update::decode_v1(&update)?)?;
        Ok(())
    }

    pub(crate) fn synced(&self) -> bool {
        self.sequence.is_some()
    }

    pub(crate) fn title(&self) -> String {
        self.title.get_string(&self.doc.transact())
    }

    /// The blocks in `topLevelBlockIds` order; ids with no block map are skipped.
    pub(crate) fn blocks(&self) -> Vec<Block> {
        let txn = self.doc.transact();
        self.order
            .iter(&txn)
            .filter_map(|id| {
                let id = id.to_string(&txn);
                let Some(Out::YMap(block)) = self.blocks.get(&txn, &id) else {
                    return None;
                };
                let text = |key| match block.get(&txn, key) {
                    Some(Out::YText(text)) => text.get_string(&txn),
                    Some(Out::Any(value)) => value.to_string(),
                    _ => String::new(),
                };
                Some(Block {
                    kind: text("kind"),
                    markdown: text("markdown"),
                    id,
                })
            })
            .collect()
    }
}

fn sequence(value: &Value) -> Result<u64> {
    value.as_u64().context("invalid_page_schema: sequence")
}

#[cfg(test)]
mod tests {
    use super::*;
    use yrs::{Doc, MapPrelim, ReadTxn as _, StateVector, Text as _, TextPrelim, WriteTxn as _};

    /// A server-side copy of a Page, built the way the original's `Ugr` adds a block.
    struct Server(Doc);

    impl Server {
        fn update(&self, change: impl FnOnce(&mut yrs::TransactionMut)) -> String {
            let before = self.0.transact().state_vector();
            change(&mut self.0.transact_mut());
            BASE64.encode(self.0.transact().encode_diff_v1(&before))
        }

        fn add_block(txn: &mut yrs::TransactionMut, id: &str, markdown: &str) {
            let order = txn.get_or_insert_array("topLevelBlockIds");
            let len = order.len(txn);
            order.insert(txn, len, id);
            let block = txn
                .get_or_insert_map("blocksById")
                .insert(txn, id, MapPrelim::default());
            block.insert(txn, "kind", "markdown");
            block.insert(txn, "markdown", TextPrelim::new(markdown));
        }
    }

    #[test]
    fn syncs_then_applies_committed_updates_in_sequence() -> Result<()> {
        let server = Server(Doc::new());
        let first = server.update(|txn| {
            txn.get_or_insert_text("title").insert(txn, 0, "Plan");
            Server::add_block(txn, "b1", "## Goals");
        });
        let mut page = Document::default();
        assert!(!page.receive(
            &json!({"type": "committed_update", "sequence": 1, "update": first}).to_string()
        )?);
        assert!(page.receive(
            &json!({"type": "sync_step_2", "document_type": "page", "committed_sequence": 4, "update": first})
                .to_string()
        )?);
        let second = server.update(|txn| Server::add_block(txn, "b2", "- [ ] ship"));
        let frame = |sequence: u64| {
            json!({"type": "committed_update", "sequence": sequence, "update": second}).to_string()
        };
        assert!(!page.receive(&frame(4))?, "an old sequence is ignored");
        assert!(page.receive(&frame(5))?);
        assert_eq!(page.title(), "Plan");
        assert_eq!(
            page.blocks(),
            [("b1", "## Goals"), ("b2", "- [ ] ship")].map(|(id, markdown)| Block {
                id: id.into(),
                kind: "markdown".into(),
                markdown: markdown.into(),
            })
        );
        assert!(page.receive(&frame(7)).is_err(), "a gap needs a resync");
        Ok(())
    }

    #[test]
    fn rejects_another_document_type_and_error_frames() {
        let mut page = Document::default();
        let sync = json!({"type": "sync_step_2", "document_type": "granola_workbook",
            "committed_sequence": 0, "update": BASE64.encode(Doc::new().transact().encode_state_as_update_v1(&StateVector::default()))});
        assert!(page.receive(&sync.to_string()).is_err());
        let error = page
            .receive(r#"{"type":"error","code":"page_read_forbidden"}"#)
            .unwrap_err();
        assert_eq!(error.to_string(), "page_read_forbidden");
    }

    #[test]
    fn connect_asks_for_a_token_with_the_original_headers() {
        struct Grant(std::sync::Mutex<Option<Value>>);
        impl host::Host for Grant {
            fn fetch(&self, request: &host::Request) -> Result<Value> {
                let host::Request::Http(http) = request else {
                    panic!("unexpected local request");
                };
                *self.0.lock().unwrap() = Some(http.clone());
                // A plain endpoint off loopback is refused before any network use.
                Ok(
                    json!({"status": 200, "body": r#"{"endpoint":"ws://example.com/ws","token":"t"}"#}),
                )
            }
        }
        let host = Grant(Default::default());
        assert!(connect(&host, "page/../x", Scope::Read).is_err());
        assert!(host.0.lock().unwrap().is_none());
        assert!(connect(&host, "page_1", Scope::Write).is_err());
        let sent = host.0.lock().unwrap().take().unwrap();
        assert_eq!(sent["url"], "/pages/page_1/realtime-token");
        assert_eq!(sent["headers"]["X-Pages-Realtime-Edge-Capable"], "1");
        assert_eq!(sent["headers"]["X-OpenAI-Pages-Realtime-Host"], "ws");
        let body: Value = serde_json::from_str(sent["body"].as_str().unwrap()).unwrap();
        assert_eq!(body, json!({"requested_scope": "write"}));
    }
}
