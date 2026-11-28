// @ts-check
/**
 * What a client of Pipecat's says and is told, put into client protocol
 * v1 and out of it.
 *
 * An application written for Pipecat's clients speaks RTVI. A session
 * speaks client protocol v1. A `Gateway` stands between the two for one
 * session: what the client says goes in (`heard`) and what it means to
 * a session comes out, what a session tells goes in (`told`) and what
 * the client is told in RTVI comes out. It is a function of what it was
 * given and of the time of day: it does nothing but keep count.
 *
 * It is the mapping the daemon does for a client that calls it with
 * Pipecat's own transport (`apps/waveportd/src/rtvi.rs`), done here in
 * the page, and the two are held to one file of stories that the
 * daemon's writes (`apps/waveportd/tests/fixtures/gateway/stories.jsonl`),
 * so that an application is told the same whichever way it calls. The
 * table of what is said when is in that module, and decision 0006 says
 * what is done with each message.
 *
 * Two things here are not as they are there, and neither is of the
 * mapping. Text is read there and an object is given here, so what
 * only text can be (a number too large to hold, half of a pair of
 * surrogates) is told apart there and not here. And what is not RTVI
 * in what comes out, the word of Pipecat's transport that a peer has
 * left (`PEER_LEFT`), is for whoever holds the gateway to act on: a
 * transport of its own knows when its session is over.
 *
 * @module
 */

import { protocol } from "@waveport/client";

/** What every message of RTVI is labelled with. */
export const LABEL = "rtvi-ai";

/** The version of RTVI that is written here. */
export const VERSION = "2.3.0";

/**
 * What the transport of Pipecat's is told when the session is over: its
 * peer has left. It is that transport's message and not RTVI's.
 */
export const PEER_LEFT = Object.freeze({
  type: /** @type {const} */ ("signalling"),
  message: Object.freeze({ type: /** @type {const} */ ("peerLeft") }),
});

/**
 * How many responses are kept count of at once. One is heard at a
 * time; one that was given up for a newer is never said to be over.
 */
const RESPONSES = 4;

/**
 * How many texts the client sent are remembered until the turns they
 * become are committed.
 */
const TYPED = 16;

/** How many tool calls that have not ended are remembered by name. */
const TOOLS = 32;

/** How many participants' words are remembered while they speak. */
const SPEAKERS = 8;

/**
 * A message of RTVI.
 *
 * @typedef {{ label: string, type: string, id?: string, data?: unknown }} Message
 */

/**
 * What comes out of a gateway: a message of RTVI, or the word that a
 * peer has left.
 *
 * @typedef {Message | typeof PEER_LEFT} Says
 */

/**
 * What a message of a client means to a session.
 *
 * @typedef {{ type: "text", text: string } | { type: "dtmf", keys: string } | { type: "bye" }} Means
 */

/**
 * Who answers `client-ready`, as `bot-ready` says it.
 *
 * @typedef {{ library: string, library_version: string }} About
 */

/**
 * A stretch of a response: text that went out to be spoken as one.
 *
 * @typedef {object} Segment
 * @property {number | undefined} id What the client knows it by.
 *   Nothing for a stretch of nothing but space: the client is shown
 *   none, and it is counted where it is, since what is heard of a
 *   response has it.
 * @property {string} text
 * @property {number} chars How long it is, in characters.
 * @property {number} told How many of them the client was told were heard.
 */

/**
 * A response, as far as it went out and was heard.
 *
 * @typedef {object} Response
 * @property {Segment[]} segments
 * @property {number} heard How many characters of it were heard.
 */

/**
 * A tool call that has not ended.
 *
 * @typedef {{ name: string, args?: string }} Tool
 */

/** @param {unknown} value @returns {value is Record<string, unknown>} */
const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value);

/**
 * What is space at either end of a text. It is what the server takes
 * for space, which is not what `trim` does: a line that ends in U+0085
 * ends in space, and U+FEFF is none.
 */
const SPACE_AT_AN_END = /^\p{White_Space}+|\p{White_Space}+$/gu;

/** @param {string} text */
const trimmed = (text) => text.replace(SPACE_AT_AN_END, "");

/** Whether `text` has no words. @param {string} text */
const blank = (text) => trimmed(text) === "";

/** How long `text` is, in characters. @param {string} text */
function count(text) {
  let chars = 0;
  for (const _ of text) {
    chars += 1;
  }
  return chars;
}

/**
 * `text` as its first `chars` characters and the rest.
 *
 * @param {string} text
 * @param {number} chars
 * @returns {[string, string]}
 */
function split(text, chars) {
  let at = 0;
  let taken = 0;
  for (const character of text) {
    if (taken === chars) {
      break;
    }
    at += character.length;
    taken += 1;
  }
  return [text.slice(0, at), text.slice(at)];
}

/**
 * Forgets what `kept` holds under its lowest number.
 *
 * @param {Map<number, unknown>} kept
 */
function forgetLowest(kept) {
  /** @type {number | undefined} */
  let lowest;
  for (const number of kept.keys()) {
    if (lowest === undefined || number < lowest) {
      lowest = number;
    }
  }
  if (lowest !== undefined) {
    kept.delete(lowest);
  }
}

/**
 * Something the client is told, which answers nothing it said.
 *
 * @param {string} type
 * @param {unknown} [data]
 * @returns {Message}
 */
const says = (type, data) => (data === undefined ? { label: LABEL, type } : { label: LABEL, type, data });

/**
 * The answer to the message of the client that has `id`.
 *
 * @param {string} id
 * @param {string} type
 * @param {unknown} data
 * @returns {Message}
 */
const answers = (id, type, data) => ({ label: LABEL, type, data, id });

/**
 * The refusal of the message of the client that has `id`.
 *
 * @param {string} id
 * @param {string} why
 */
const refuses = (id, why) => answers(id, "error-response", { error: why });

/**
 * Whether `written` is a whole number that fits in thirty-two bits, as
 * a part of a version is.
 *
 * @param {string} written
 */
const isPart = (written) => /^\+?[0-9]+$/.test(written) && BigInt(written) <= 0xffff_ffffn;

/**
 * Why a client that says it speaks `version` is not served in full, if
 * it is not.
 *
 * @param {string | undefined} version
 * @returns {string | undefined}
 */
function notInFull(version) {
  if (version === undefined) {
    return "the client does not say which version of RTVI it speaks: it is spoken to in version 2.3.0, and may not understand all of it";
  }
  const parts = version.split(".");
  if (parts.length !== 3 || !parts.every(isPart)) {
    return "the client names a version of RTVI that is none: it is spoken to in version 2.3.0, and may not understand all of it";
  }
  switch (BigInt(parts[0] ?? "")) {
    case 2n:
      return undefined;
    case 1n:
      return "version 1 of RTVI is spoken to in the format of version 2.3.0 here: `bot-output` is not what a client of version 1 expects";
    default:
      return "the client speaks a version of RTVI that is not compatible with 2.3.0, which is spoken here: it may not understand all of it";
  }
}

/**
 * Why a message of the kind `kind`, which is not acted on, is not.
 *
 * @param {string} kind
 */
function notServed(kind) {
  switch (kind) {
    case "send-file":
      return "`send-file` is not served: a session takes no files";
    case "llm-function-call-result":
      return "`llm-function-call-result` is not served: tools are run by the server, and none by a client";
    case "client-message":
      return "`client-message` is not served: there is nothing here for an application to be answered by";
    case "ui-snapshot":
    case "ui-event":
    case "ui-cancel-job-group":
      return "the UI Agent Protocol is not served";
    case "append-to-context":
      return "`append-to-context` is deprecated and not served: text is sent with `send-text`";
    case "raw-audio":
    case "raw-audio-batch":
      return "audio is not taken as messages: it is the audio of the call";
    default:
      return "a message of this type is not known here";
  }
}

/**
 * Something typed, as the data of a `send-text` holds it: nothing,
 * where the data is not what a `send-text` holds. What is not said of
 * how it is to be taken is true.
 *
 * @param {unknown} data
 * @returns {{ content: string, now: boolean, aloud: boolean } | undefined}
 */
function typedIn(data) {
  if (!isObject(data) || typeof data.content !== "string") {
    return undefined;
  }
  const { content, options = {} } = data;
  if (!isObject(options)) {
    return undefined;
  }
  const { run_immediately: now = true, audio_response: aloud = true } = options;
  if (typeof now !== "boolean" || typeof aloud !== "boolean") {
    return undefined;
  }
  return { content, now, aloud };
}

/**
 * The buttons the data of a `dtmf` holds, each as the text of one:
 * nothing, where the data is not what a `dtmf` holds.
 *
 * @param {unknown} data
 * @returns {string[] | undefined}
 */
function pressedIn(data) {
  if (!isObject(data) || !Array.isArray(data.buttons)) {
    return undefined;
  }
  const { buttons } = data;
  return buttons.every((button) => typeof button === "string") ? buttons : undefined;
}

/**
 * JSON that came from a tool, as JSON where it is that and as text
 * where it is not.
 *
 * @param {string} text
 * @returns {unknown}
 */
function answered(text) {
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

/**
 * What stands between a client of Pipecat's and its session.
 */
export class Gateway {
  /** The time of day, in milliseconds. @type {() => number} */
  #now;

  /** @type {About} */
  #about;

  /** Whether the far end was welcomed to a session. */
  #welcomed = false;

  /** Whether the client was told that its session failed. */
  #failed = false;

  /** How many stretches went out. */
  #segments = 0;

  /** The responses that are under way, by their generation. @type {Map<number, Response>} */
  #responses = new Map();

  /**
   * What the client sent as text and no turn was committed of yet: the
   * id of the message, and the text.
   *
   * @type {[string, string][]}
   */
  #typed = [];

  /** What is recognised of what each participant is saying. @type {Map<number, string>} */
  #hearing = new Map();

  /** What of a response the client was told had begun, and not yet that it ended. */
  #begun = { thinking: false, synthesising: false, speaking: false };

  /** The tool calls that have not ended. @type {Map<number, Tool>} */
  #tools = new Map();

  /**
   * @param {object} who
   * @param {About} who.about Who answers `client-ready`.
   * @param {() => number} [who.now] The time of day, in milliseconds
   *   since 1970. Left out, it is the clock's.
   */
  constructor({ about, now = Date.now }) {
    this.#about = about;
    this.#now = now;
  }

  /**
   * Takes what a client says: a message as the object it is, or the
   * text of one. Returns what it means to a session, if anything, and
   * what the client is answered.
   *
   * @param {unknown} said
   * @returns {{ means?: Means, answers: Says[] }}
   */
  heard(said) {
    /** @type {Says[]} */
    const out = [];
    /** @type {unknown} */
    let written = said;
    if (typeof said === "string") {
      try {
        written = JSON.parse(said);
      } catch {
        written = undefined;
      }
    }
    // What is not labelled as RTVI is not RTVI: a ping, the state of a
    // track.
    if (!isObject(written) || written.label !== LABEL) {
      return { answers: out };
    }
    const { type, id, data } = written;
    if (typeof type !== "string" || typeof id !== "string") {
      const error = "a message of RTVI has a `type` and an `id`, and this has not";
      out.push(says("error", { error, fatal: false }));
      return { answers: out };
    }
    const means = this.#asked(id, type, data, out);
    return means === undefined ? { answers: out } : { means, answers: out };
  }

  /**
   * Forgets that the client sent the text of the message `id`: it did
   * not reach the session, and no turn will come of it.
   *
   * @param {string} id
   */
  forget(id) {
    const at = this.#typed.findIndex(([sent]) => sent === id);
    if (at !== -1) {
      this.#typed.splice(at, 1);
    }
  }

  /**
   * Takes what a session tells its client. Returns what a client of
   * Pipecat's is told of it, in order.
   *
   * @param {import("@waveport/client").protocol.FromServer} message
   * @returns {Says[]}
   */
  told(message) {
    /** @type {Says[]} */
    const out = [];
    switch (message.type) {
      case "welcome":
        this.#welcomed = true;
        break;
      case "mark":
        if (message.end === true) {
          // The last audio of a response has been made, and so the
          // model had finished.
          this.#made(out);
        } else {
          this.#synthesised(out);
        }
        break;
      case "fact":
        this.#fact(message, out);
        break;
      case "told":
        this.#news(message, out);
        break;
      case "error":
        // One that was not welcomed is not served: what it is told is
        // why.
        out.push(says("error", { error: message.message, fatal: !this.#welcomed }));
        break;
      case "bye":
        // A line that another takes the place of is the client's own
        // doing: its peer has not left.
        if (message.reason !== "replaced") {
          out.push(PEER_LEFT);
        }
        break;
      default:
        // What is to be discarded cannot be by a client of Pipecat's,
        // and where a session is, is what a client of v1 keeps.
        break;
    }
    return out;
  }

  /** When it is, as ISO 8601 says it, to the millisecond. */
  #stamp() {
    return new Date(Math.max(0, this.#now())).toISOString();
  }

  /**
   * Takes a message of the client. Returns what it means to a session,
   * if anything.
   *
   * @param {string} id
   * @param {string} kind
   * @param {unknown} data
   * @param {Says[]} out
   * @returns {Means | undefined}
   */
  #asked(id, kind, data, out) {
    switch (kind) {
      case "client-ready": {
        const version = isObject(data) && typeof data.version === "string" ? data.version : undefined;
        // A client that is not served in full is warned, as the
        // standard asks, and served.
        const warning = notInFull(version);
        if (warning !== undefined) {
          out.push(refuses(id, warning));
        }
        const capabilities = {
          audio_in: true,
          audio_out: true,
          video_in: false,
          screen_in: false,
          video_out: false,
          metrics: false,
        };
        const { library, library_version } = this.#about;
        const about = { library, library_version };
        out.push(answers(id, "bot-ready", { version: VERSION, about, capabilities }));
        return undefined;
      }
      case "disconnect-bot":
        // Its session ends with its goodbye, and it is told so here:
        // the session tells one that left nothing more.
        out.push(PEER_LEFT);
        return { type: "bye" };
      case "send-text": {
        const sent = typedIn(data);
        if (sent === undefined) {
          break;
        }
        if (!sent.now) {
          out.push(
            refuses(id, "text that is not answered at once is not taken: a session has no turn that is not answered"),
          );
          return undefined;
        }
        if (!sent.aloud) {
          out.push(refuses(id, "text that is not answered aloud is not taken: on a call the answer is spoken"));
          return undefined;
        }
        const text = sent.content;
        if (blank(text) || new TextEncoder().encode(text).length > protocol.MOST_TEXT) {
          out.push(refuses(id, "the text is empty or too long"));
          return undefined;
        }
        if (this.#typed.length >= TYPED) {
          this.#typed.shift();
        }
        this.#typed.push([id, text]);
        return { type: "text", text };
      }
      case "dtmf": {
        const buttons = pressedIn(data);
        if (buttons === undefined) {
          break;
        }
        // Each button is one key, and each key one of a telephone's.
        const are = (/** @type {string} */ button) => count(button) === 1 && protocol.KEYS.includes(button);
        if (buttons.length === 0 || buttons.length > protocol.MOST_KEYS || !buttons.every(are)) {
          out.push(refuses(id, "the buttons are none, too many, or not keys of a telephone"));
          return undefined;
        }
        return { type: "dtmf", keys: buttons.join("") };
      }
      default:
        out.push(refuses(id, notServed(kind)));
        return undefined;
    }
    out.push(refuses(id, `the data of this \`${kind}\` is not what a \`${kind}\` holds`));
    return undefined;
  }

  /**
   * The model and the audio of a response are done with, as far as the
   * client was told they had begun.
   *
   * @param {Says[]} out
   */
  #made(out) {
    if (this.#begun.thinking) {
      this.#begun.thinking = false;
      out.push(says("bot-llm-stopped"));
    }
    if (this.#begun.synthesising) {
      this.#begun.synthesising = false;
      out.push(says("bot-tts-stopped"));
    }
  }

  /**
   * The audio of a response is being made, which the client is told
   * once.
   *
   * @param {Says[]} out
   */
  #synthesised(out) {
    if (!this.#begun.synthesising) {
      this.#begun.synthesising = true;
      out.push(says("bot-tts-started"));
    }
  }

  /**
   * What the client is told of a stretch.
   *
   * @param {number} id
   * @param {string} text
   * @param {"new" | "in-progress" | "completed"} status
   * @param {string} accumulated
   * @param {string} remaining
   */
  static #output(id, text, status, accumulated, remaining) {
    return says("bot-output", {
      text,
      output_type: "sentence",
      text_type: "sentence",
      aggregated_by: "sentence",
      segment_id: id,
      will_be_spoken: true,
      spoken_status: status,
      spoken_progress: { accumulated_text: accumulated, remaining_text: remaining },
    });
  }

  /**
   * Tells the client of what was heard of each stretch of `response`
   * since it was last told: all of each, if the response was heard to
   * its end.
   *
   * @param {Response} response
   * @param {Says[]} out
   * @param {boolean} toItsEnd
   */
  static #tell(response, out, toItsEnd) {
    let before = 0;
    for (const segment of response.segments) {
      const heard = toItsEnd ? segment.chars : Math.min(Math.max(response.heard - before, 0), segment.chars);
      before += segment.chars;
      if (segment.id === undefined || heard <= segment.told) {
        continue;
      }
      const [accumulated, remaining] = split(segment.text, heard);
      const [, fresh] = split(accumulated, segment.told);
      const status = heard === segment.chars ? "completed" : "in-progress";
      out.push(Gateway.#output(segment.id, fresh, status, accumulated, remaining));
      segment.told = heard;
    }
  }

  /**
   * Text of the response `generation` went out to be spoken.
   *
   * @param {number} generation
   * @param {string} text
   * @param {Says[]} out
   */
  #released(generation, text, out) {
    // What has no words is nothing to show. It is part of the response
    // all the same: what is heard of the response is counted from its
    // beginning, through this.
    if (blank(text)) {
      this.#stretch(generation, undefined, text);
      return;
    }
    const id = this.#segments;
    this.#segments += 1;
    // What an agent says that no model wrote, as it greets, is not
    // said to be a model's.
    if (this.#begun.thinking) {
      out.push(says("bot-llm-text", { text }));
    }
    out.push(Gateway.#output(id, text, "new", "", text));
    // It went to the synthesiser, which has begun on the response with
    // it.
    this.#synthesised(out);
    this.#stretch(generation, id, text);
  }

  /**
   * The response `generation` is longer by the stretch `text`, which
   * the client knows by `id`, if it was shown it.
   *
   * @param {number} generation
   * @param {number | undefined} id
   * @param {string} text
   */
  #stretch(generation, id, text) {
    let response = this.#responses.get(generation);
    if (response === undefined) {
      response = { segments: [], heard: 0 };
      this.#responses.set(generation, response);
    }
    response.segments.push({ id, text, chars: count(text), told: 0 });
    while (this.#responses.size > RESPONSES) {
      forgetLowest(this.#responses);
    }
  }

  /**
   * The response `generation` ended, with `text` heard of it.
   *
   * @param {number} generation
   * @param {string} text
   * @param {boolean} truncated
   * @param {Says[]} out
   */
  #ended(generation, text, truncated, out) {
    const response = this.#responses.get(generation);
    if (response !== undefined) {
      // What was heard of it since the client was last told: its end,
      // and all of one that was short.
      const [, rest] = split(text, response.heard);
      if (!blank(rest)) {
        out.push(says("bot-tts-text", { text: rest }));
      }
      // Its end says how far it was heard, whatever was counted on
      // the way: a stretch that went out after the count had run ahead
      // is not heard for that.
      response.heard = count(text);
      Gateway.#tell(response, out, !truncated);
    }
    // It is over, and what was begun before it is heard no more.
    for (const older of [...this.#responses.keys()]) {
      if (older <= generation) {
        this.#responses.delete(older);
      }
    }
  }

  /**
   * A participant's words, as an input of the kind `kind`.
   *
   * @param {number} who
   * @param {string} text
   * @param {"transcription" | "chat" | "backchannel"} kind
   * @param {boolean} final
   */
  #input(who, text, kind, final) {
    return { text, input_type: kind, timestamp: this.#stamp(), final, user_id: String(who) };
  }

  /**
   * The same, as the deprecated message has it.
   *
   * @param {{ text: string, timestamp: string, final: boolean, user_id: string }} input
   */
  static #transcription({ text, user_id, timestamp, final }) {
    return says("user-transcription", { text, user_id, timestamp, final });
  }

  /**
   * @param {Extract<import("@waveport/client").protocol.FromServer, { type: "told" }>} news
   * @param {Says[]} out
   */
  #news(news, out) {
    switch (news.kind) {
      case "user_speaking":
        out.push(says(news.speaking ? "user-started-speaking" : "user-stopped-speaking"));
        break;
      case "agent":
        switch (news.activity) {
          case "thinking":
            // A response that is begun while another was being made
            // takes its place.
            this.#made(out);
            this.#begun.thinking = true;
            out.push(says("bot-llm-started"));
            break;
          case "speaking":
            // Nothing is heard that was not made first.
            this.#synthesised(out);
            if (!this.#begun.speaking) {
              this.#begun.speaking = true;
              out.push(says("bot-started-speaking"));
            }
            break;
          case "listening":
            this.#made(out);
            if (this.#begun.speaking) {
              this.#begun.speaking = false;
              out.push(says("bot-stopped-speaking"));
            }
            break;
          default:
            break;
        }
        break;
      case "said":
        this.#released(news.generation, news.text, out);
        break;
      case "hearing": {
        if (this.#hearing.size >= SPEAKERS && !this.#hearing.has(news.who)) {
          forgetLowest(this.#hearing);
        }
        this.#hearing.set(news.who, news.text);
        const input = this.#input(news.who, news.text, "transcription", false);
        out.push(says("user-input", input), Gateway.#transcription(input));
        break;
      }
      default:
        break;
    }
  }

  /**
   * @param {Extract<import("@waveport/client").protocol.FromServer, { type: "fact" }>} fact
   * @param {Says[]} out
   */
  #fact(fact, out) {
    switch (fact.kind) {
      case "turn_committed": {
        this.#hearing.delete(fact.who);
        const words = trimmed(fact.text);
        const at = this.#typed.findIndex(([, typed]) => trimmed(typed) === words);
        const [sent] = at === -1 ? [] : this.#typed.splice(at, 1);
        const input = this.#input(fact.who, fact.text, sent === undefined ? "transcription" : "chat", true);
        if (sent === undefined) {
          out.push(says("user-input", input), Gateway.#transcription(input));
        } else {
          out.push(says("user-input", { ...input, msg_id: sent[0] }));
        }
        break;
      }
      case "turn_dismissed": {
        const words = this.#hearing.get(fact.who);
        this.#hearing.delete(fact.who);
        if (fact.reason === "backchannel" && words !== undefined) {
          out.push(says("user-input", this.#input(fact.who, words, "backchannel", true)));
        }
        break;
      }
      case "utterance_progress": {
        if (!blank(fact.heard)) {
          out.push(says("bot-tts-text", { text: fact.heard }));
        }
        const response = this.#responses.get(fact.generation);
        if (response !== undefined) {
          response.heard += count(fact.heard);
          Gateway.#tell(response, out, false);
        }
        break;
      }
      case "utterance_committed":
        this.#ended(fact.generation, fact.text, fact.truncated, out);
        break;
      case "cut_off":
        if (fact.cause === "barge_in" || fact.cause === "interrupted") {
          out.push(says("bot-interrupted"));
        }
        break;
      case "tool_called": {
        while (this.#tools.size >= TOOLS) {
          forgetLowest(this.#tools);
        }
        this.#tools.set(fact.call, fact.args === undefined ? { name: fact.tool } : { name: fact.tool, args: fact.args });
        out.push(says("llm-function-call-started", { function_name: fact.tool }));
        break;
      }
      case "tool_sent": {
        if (fact.attempt !== 0) {
          break;
        }
        const tool = this.#tools.get(fact.call);
        /** @type {Record<string, unknown>} */
        const data = { tool_call_id: String(fact.call) };
        if (tool !== undefined) {
          data.function_name = tool.name;
        }
        // Arguments are an object, or they are not given.
        const given = tool?.args === undefined ? undefined : answered(tool.args);
        if (isObject(given)) {
          data.arguments = given;
        }
        out.push(says("llm-function-call-in-progress", data));
        break;
      }
      case "tool_finished": {
        const tool = this.#tools.get(fact.call);
        this.#tools.delete(fact.call);
        /** @type {Record<string, unknown>} */
        const data = { tool_call_id: String(fact.call), cancelled: fact.outcome === "cancelled" };
        if (tool !== undefined) {
          data.function_name = tool.name;
        }
        if (fact.result !== undefined) {
          data.result = answered(fact.result);
        }
        out.push(says("llm-function-call-stopped", data));
        break;
      }
      case "lifecycle_changed":
        if ((fact.to === "closing" || fact.to === "closed") && fact.reason === "failure" && !this.#failed) {
          this.#failed = true;
          out.push(says("error", { error: "the session could not go on, and is closing", fatal: true }));
        }
        break;
      default:
        break;
    }
  }
}
