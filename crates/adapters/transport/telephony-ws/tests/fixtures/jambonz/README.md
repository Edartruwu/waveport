# What jambonz says on a `listen` socket, and what it is told

These are the examples of jambonz's documentation, as read on 29 November 2026, one message a line, from the page of the `listen` verb. Where the page does not say, the source of its feature server does, and that is said beside each. Nothing here was recorded from a call: the transport has not been held against jambonz yet.

- `from_carrier.jsonl`: the text messages jambonz sends: the first, which holds what is known of the call (its names are as the feature server writes them), with the `metadata` an answer of this crate gives under its own name; a key, with `passDtmf`; and a mark that was played and one that was thrown away. The caller's audio comes as messages of bytes, 16-bit samples at 16 kHz.
- `to_carrier.jsonl`: the commands a server may send: `mark` and `killAudio`. Audio goes as messages of bytes.

The names in them are made up in the shapes the documentation shows.
