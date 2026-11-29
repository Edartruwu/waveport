# What Exotel says on a stream, and what it is told

These are the examples of Exotel's documentation, as read on 29 November 2026, one message a line: "WebSocket protocol" of AgentStream, and the article on the Voicebot applet. Nothing here was recorded from a call: the transport has not been held against the provider yet.

- `from_carrier.jsonl`: what Exotel sends: `connected`, `start`, `media`, `dtmf`, `mark` and `stop`. The `start` is of a stream that an answer of this crate asked for at 16 kHz, with its ticket among `custom_parameters`. The pages write `sequence_number` and `chunk` as text and as numbers; both are here.
- `to_carrier.jsonl`: what a server may send: `media`, `mark` and `clear`, from the protocol page.

The names and numbers in them are made up in the shapes the documentation shows, and the audio is a few bytes.
