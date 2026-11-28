// @ts-check
// The mapping between RTVI and client protocol v1, held to what the
// daemon's mapping says of the same calls.
//
// `apps/waveportd/tests/fixtures/gateway/stories.jsonl` is written by
// the gateway of the daemon (`apps/waveportd/src/rtvi.rs`): a line is
// what a session tells or a client says, and under `says` and `means`
// what that gateway makes of it. The gateway here is given the same,
// line by line, and is to say the same.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { protocol } from "@waveport/client";

import { Gateway, LABEL, PEER_LEFT, VERSION } from "../src/gateway.js";

const STORIES = join(import.meta.dirname, "../../../apps/waveportd/tests/fixtures/gateway/stories.jsonl");

/** The time of day the daemon's gateway was given as it wrote the stories. */
const THEN = Date.parse("2026-11-20T10:00:01.250Z");

/**
 * A step of a story.
 *
 * @typedef {{ story: string, at?: number }
 *   | { told: unknown, says: unknown[] }
 *   | { heard: unknown, means: unknown, says: unknown[] }} Step
 */

/** @type {Step[]} */
const STEPS = readFileSync(STORIES, "utf8")
  .split("\n")
  .filter((line) => line !== "")
  .map((line) => JSON.parse(line));

/**
 * The stories, each with the steps it has, and when it is in it: when
 * the story says, in milliseconds since 1970, or else `THEN`.
 *
 * @type {{ title: string, at: number, steps: Step[], line: number }[]}
 */
const TOLD = [];
STEPS.forEach((step, at) => {
  if ("story" in step) {
    TOLD.push({ title: step.story, at: step.at ?? THEN, steps: [], line: at + 2 });
  } else {
    TOLD.at(-1)?.steps.push(step);
  }
});

/** Everything the daemon's gateway said in the stories. */
const SAID = /** @type {{ type: string, data?: any }[]} */ (STEPS.flatMap((step) => ("says" in step ? step.says : [])));

/**
 * Who answered `client-ready` as the stories were written: the daemon.
 * It is the one thing a gateway says that it is told, and not what it
 * makes of anything.
 *
 * @type {import("../src/gateway.js").About}
 */
const ABOUT = SAID.find((said) => said.type === "bot-ready")?.data.about;

/**
 * Tells a story to a gateway, and holds what it says to what the
 * daemon's said.
 *
 * @param {{ title: string, at: number, steps: Step[], line: number }} story
 * @param {(heard: unknown) => unknown} given How what a client says is
 *   given: as the object it is, or as its text.
 */
function tell(story, given) {
  const gateway = new Gateway({ about: ABOUT, now: () => story.at });
  story.steps.forEach((step, at) => {
    const where = `line ${story.line + at} of the stories`;
    // What is said is given to Pipecat's client as the objects they
    // are, and never written in between: they are held as they are, so
    // that a field of nothing is not taken for no field.
    if ("told" in step) {
      const says = gateway.told(protocol.taken(step.told));
      assert.deepEqual(says, step.says, where);
    } else if ("heard" in step) {
      const { means, answers } = gateway.heard(given(step.heard));
      assert.deepEqual(means ?? null, step.means, where);
      assert.deepEqual(answers, step.says, where);
    }
  });
}

test("there are stories, and the daemon said who it is in them", () => {
  assert.ok(TOLD.length >= 10);
  assert.ok(TOLD.every((story) => story.steps.length > 0));
  assert.equal(typeof ABOUT.library, "string");
  assert.equal(typeof ABOUT.library_version, "string");
});

for (const story of TOLD) {
  test(`as the daemon tells it: ${story.title}`, () => {
    // As Pipecat's client gives a message: the object it is. What is
    // no message at all is text there too.
    tell(story, (heard) => heard);
  });
  test(`as the daemon tells it, from text: ${story.title}`, () => {
    tell(story, (heard) => (typeof heard === "string" ? heard : JSON.stringify(heard)));
  });
}

test("the stories have every message a gateway says in them", () => {
  const kinds = new Set(SAID.map((said) => said.type));
  for (const kind of [
    "bot-ready",
    "error",
    "error-response",
    "user-started-speaking",
    "user-stopped-speaking",
    "bot-started-speaking",
    "bot-stopped-speaking",
    "bot-interrupted",
    "user-input",
    "user-transcription",
    "bot-output",
    "bot-llm-started",
    "bot-llm-stopped",
    "bot-llm-text",
    "bot-tts-started",
    "bot-tts-stopped",
    "bot-tts-text",
    "llm-function-call-started",
    "llm-function-call-in-progress",
    "llm-function-call-stopped",
    "signalling",
  ]) {
    assert.ok(kinds.has(kind), `no story has a ${kind}`);
  }
  // Each kind of input, each state of a stretch, and both kinds of error.
  const of = (/** @type {string} */ type, /** @type {string} */ field) =>
    new Set(SAID.filter((said) => said.type === type).map((said) => said.data[field]));
  assert.deepEqual([...of("user-input", "input_type")].sort(), ["backchannel", "chat", "transcription"]);
  assert.deepEqual([...of("bot-output", "spoken_status")].sort(), ["completed", "in-progress", "new"]);
  assert.deepEqual([...of("error", "fatal")].sort(), [false, true]);
});

test("a gateway says the version of RTVI it writes, and who it was made to be", () => {
  const about = { library: "a-library", library_version: "1.2.3" };
  const gateway = new Gateway({ about });
  const { means, answers } = gateway.heard({ label: LABEL, type: "client-ready", id: "r", data: { version: VERSION } });
  assert.equal(means, undefined);
  assert.deepEqual(answers, [
    {
      label: LABEL,
      type: "bot-ready",
      id: "r",
      data: {
        version: "2.3.0",
        about,
        capabilities: {
          audio_in: true,
          audio_out: true,
          video_in: false,
          screen_in: false,
          video_out: false,
          metrics: false,
        },
      },
    },
  ]);
  // What it says is its own: who it was made to be is not changed by
  // whoever reads the answer.
  /** @type {any} */ (answers[0]).data.about.library = "another";
  const again = gateway.heard({ label: LABEL, type: "client-ready", id: "s", data: { version: VERSION } });
  assert.equal(/** @type {any} */ (again.answers[0]).data.about.library, "a-library");
});

test("the time of day is the clock's where a gateway is given none, and never before 1970", () => {
  const hearing = /** @type {const} */ ({ type: "told", kind: "hearing", who: 1, text: "hello" });
  const before = Date.now();
  const [input] = /** @type {any[]} */ (new Gateway({ about: ABOUT }).told(hearing));
  const said = Date.parse(input.data.timestamp);
  assert.ok(said >= before && said <= Date.now());
  assert.match(input.data.timestamp, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/);

  const early = new Gateway({ about: ABOUT, now: () => -5_000 });
  const [first] = /** @type {any[]} */ (early.told(hearing));
  assert.equal(first.data.timestamp, "1970-01-01T00:00:00.000Z");
});

test("a text that did not reach the session is forgotten, and no turn is taken for it", () => {
  const gateway = new Gateway({ about: ABOUT, now: () => THEN });
  const sends = (/** @type {string} */ id) =>
    gateway.heard({ label: LABEL, type: "send-text", id, data: { content: "Hello" } });
  assert.deepEqual(sends("a").means, { type: "text", text: "Hello" });
  assert.deepEqual(sends("b").means, { type: "text", text: "Hello" });
  gateway.forget("a");
  // One that is not remembered is forgotten without a word.
  gateway.forget("nobody");
  const committed = (/** @type {number} */ turn) =>
    /** @type {any[]} */ (
      gateway.told({ type: "fact", seq: turn, kind: "turn_committed", turn, who: 1, text: "Hello", addressed: true })
    );
  // The turn is the one that was sent, and the next the same words
  // are somebody's who spoke them.
  assert.equal(committed(1)[0].data.msg_id, "b");
  assert.equal(committed(2)[0].data.input_type, "transcription");
});

test("what a peer is told that has left is the word of Pipecat's transport, and nobody's to change", () => {
  assert.deepEqual(PEER_LEFT, { type: "signalling", message: { type: "peerLeft" } });
  assert.ok(Object.isFrozen(PEER_LEFT) && Object.isFrozen(PEER_LEFT.message));
  const gateway = new Gateway({ about: ABOUT });
  assert.equal(gateway.told({ type: "bye", reason: "ended" })[0], PEER_LEFT);
});
