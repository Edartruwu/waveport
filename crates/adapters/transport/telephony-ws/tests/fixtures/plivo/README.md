# What Plivo says on an audio stream, and what it is told

These are the examples of Plivo's documentation, as read on 29 November 2026, one message a line. Nothing here was recorded from a call: the transport has not been held against the provider yet.

- `from_carrier.jsonl`: what Plivo sends, from the reference of audio streaming: `start`, `media`, `dtmf`, `playedStream`, `clearedAudio` and `stop`. The `start` is of a stream that an answer of this crate asked for, of 16-bit samples at 16 kHz, with the ticket it was given in `extraHeaders`, written as the hex digits of its bytes. The documentation shows no `stop`: the line is what Plivo's own simulator of a carrier sends.
- `to_carrier.jsonl`: what a server may send on a stream that is bidirectional: `playAudio`, `checkpoint`, `clearAudio` and `sendDTMF`, from the same reference.

The names and numbers in them are made up in the shapes the documentation shows, and the audio is a few bytes.
