# What Vonage says on a WebSocket, and what it is told

These are the examples of Vonage's documentation, as read on 29 November 2026, one message a line. Nothing here was recorded from a call: the transport has not been held against the provider yet.

- `from_carrier.jsonl`: the text messages Vonage sends, from "WebSockets" in the concepts of its Voice API: `websocket:connected`, with the headers an answer of this crate gives the stream, `websocket:dtmf`, `websocket:notify` and `websocket:cleared`. The caller's audio is not here: it comes as messages of bytes, 16-bit samples at 16 kHz.
- `to_carrier.jsonl`: the text messages a server may send, from the same page: `notify` and `clear`. Audio goes as messages of bytes.

The names in them are made up in the shapes the documentation shows.
