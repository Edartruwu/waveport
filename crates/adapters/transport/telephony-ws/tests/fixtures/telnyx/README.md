# What Telnyx says on a media stream, and what it is told

These are the examples of Telnyx's documentation, as read on 29 November 2026, one message a line. Nothing here was recorded from a call: the transport has not been held against the provider yet.

- `from_carrier.jsonl`: what Telnyx sends, from "Stream call media over WebSocket" and "Media Streaming": `connected`, `start`, `media`, `dtmf`, `mark`, `stop` and `error`. The `start` is of a stream that a TeXML answer of this crate asked for, so it says back the two parameters that answer gives it, and its audio is 16-bit samples at 16 kHz (`L16`). The documentation's own example says `PCMU` at 8 kHz, which is taken too.
- `to_carrier.jsonl`: what a server may send on a stream that is bidirectional: `media`, `mark` and `clear`, from the same pages. Nothing else is taken on the stream, keys among it.

The names and numbers in them are made up in the shapes the documentation shows, and the audio is a few bytes.
