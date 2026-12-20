//! Compact, copy-on-write storage for local command transcripts.
//! No compressed bytes are accepted from RPC, written to history or sent to models.
use parking_lot::Mutex;
use serde::Deserialize;
use std::{
    ops::Deref,
    sync::{Arc, OnceLock},
};

const MIN_BYTES: usize = 16 * 1024;
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(from = "String")]
pub struct CommandOutput(Storage);

#[derive(Debug, Clone)]
enum Storage {
    Plain(Arc<String>),
    Packed(Arc<Block>),
}

#[derive(Debug)]
struct Block {
    len: usize,
    bytes: Mutex<Box<[u8]>>,
    text: OnceLock<String>,
}

impl Default for CommandOutput {
    fn default() -> Self {
        String::new().into()
    }
}

impl From<String> for CommandOutput {
    fn from(text: String) -> Self {
        let len = text.len();
        if (MIN_BYTES..=MAX_BYTES).contains(&len) {
            let bytes = lz4_flex::block::compress(text.as_bytes());
            // Skip tiny wins and incompressible output. Drop spare compressor capacity.
            if bytes.len() <= len - len / 4 {
                return Self(Storage::Packed(Arc::new(Block {
                    len,
                    bytes: Mutex::new(bytes.into_boxed_slice()),
                    text: OnceLock::new(),
                })));
            }
        }
        Self(Storage::Plain(Arc::new(text)))
    }
}

impl Deref for CommandOutput {
    type Target = str;
    fn deref(&self) -> &str {
        match &self.0 {
            Storage::Plain(text) => text,
            Storage::Packed(block) => block.text.get_or_init(|| {
                let mut bytes = block.bytes.lock();
                // Both lengths and payload come exclusively from From<String>.
                let raw =
                    lz4_flex::block::decompress(&bytes, block.len).expect("in-memory LZ4 block");
                let text = String::from_utf8(raw).expect("original command UTF-8");
                *bytes = Box::default();
                text
            }),
        }
    }
}

impl CommandOutput {
    /// Grow live streams in place. Only copy if a rendered row still owns a snapshot.
    pub fn push_str(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        if let Storage::Plain(text) = &mut self.0 {
            Arc::make_mut(text).push_str(delta);
        } else {
            let mut text = self.to_string();
            text.push_str(delta);
            self.0 = Storage::Plain(Arc::new(text));
        }
    }

    pub fn finish(&mut self) {
        if let Storage::Plain(text) = &self.0
            && (MIN_BYTES..=MAX_BYTES).contains(&text.len())
            && let Storage::Plain(text) = std::mem::take(self).0
        {
            *self = Arc::unwrap_or_clone(text).into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_json_round_trip_and_lazy_shared_view() {
        let original = "日本語 ✓\r\n\0👩‍💻 log line\n".repeat(4096);
        let output: CommandOutput = serde_json::from_value(serde_json::json!(&original)).unwrap();
        let copy = output.clone();
        let Storage::Packed(block) = &output.0 else {
            panic!("not compressed")
        };
        assert!(block.text.get().is_none());
        assert!(block.bytes.lock().len() < original.len() / 4);
        assert_eq!(&*copy, original);
        assert!(block.bytes.lock().is_empty());
        assert!(std::ptr::eq(&*copy, &*output));
    }

    #[test]
    fn streaming_keeps_previous_views_immutable() {
        let mut output = CommandOutput::default();
        for _ in 0..12000 {
            output.push_str("abc");
        }
        assert!(matches!(output.0, Storage::Plain(_)));
        output.finish();
        assert!(matches!(output.0, Storage::Packed(_)));
        let previous = output.clone();
        output.push_str("終");
        assert_eq!(&*previous, "abc".repeat(12000));
        assert_eq!(
            &*output,
            format!("{previous_text}終", previous_text = &*previous)
        );
    }

    #[test]
    fn small_or_low_gain_output_is_left_plain() {
        for n in [0, MIN_BYTES - 1] {
            let out: CommandOutput = "x".repeat(n).into();
            assert!(matches!(out.0, Storage::Plain(_)));
            assert_eq!(out.len(), n);
        }
        let mut x = 1u32;
        let input: String = (0..65536)
            .map(|_| {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                (32 + ((x >> 24) % 90) as u8) as char
            })
            .collect();
        let out: CommandOutput = input.clone().into();
        assert!(matches!(out.0, Storage::Plain(_)));
        assert_eq!(&*out, input);
    }
}
