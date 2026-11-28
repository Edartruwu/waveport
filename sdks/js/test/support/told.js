// @ts-check
// What a page keeps of what Pipecat's client told its application, for
// the browser tests that have that client on a page
// (`sdks/pipecat-stock`, `sdks/pipecat-transport`). It is bundled into
// the page of each, and read from outside it by `pipecat.js`.

/** What an application can be told of, and is kept. */
export const CALLBACKS = [
  "onConnected",
  "onDisconnected",
  "onError",
  "onMessageError",
  "onTransportStateChanged",
  "onBotStarted",
  "onBotConnected",
  "onBotReady",
  "onBotDisconnected",
  "onServerMessage",
  "onUnsupportedFeature",
  "onUserStartedSpeaking",
  "onUserStoppedSpeaking",
  "onUserTranscript",
  "onUserInput",
  "onBotStartedSpeaking",
  "onBotStoppedSpeaking",
  "onBotInterrupted",
  "onBotLlmStarted",
  "onBotLlmStopped",
  "onBotLlmText",
  "onBotTtsStarted",
  "onBotTtsStopped",
  "onBotTtsText",
  "onBotOutput",
  "onLLMFunctionCallStarted",
  "onLLMFunctionCallInProgress",
  "onLLMFunctionCallStopped",
  "onDeviceError",
];

/**
 * What was told, as something that can be read from outside the page.
 *
 * @param {unknown} told
 * @returns {unknown[]}
 */
const plain = (told) =>
  JSON.parse(JSON.stringify(told, (_, value) => (value instanceof Error ? String(value) : value)) ?? "null");

/**
 * The callbacks of an application that keeps what it is told in
 * `told`, in the order it was told: the callback, and what it was
 * called with. A track is kept as its kind and whose it is, and the
 * agent's is played on the page's element `out`, as an application
 * plays it.
 *
 * @param {unknown[][]} told
 * @returns {Record<string, (...args: any[]) => void>}
 */
export function callbacks(told) {
  /** @type {Record<string, (...args: any[]) => void>} */
  const kept = {};
  for (const name of CALLBACKS) {
    kept[name] = (...args) => told.push([name, ...plain(args)]);
  }
  /**
   * @param {MediaStreamTrack} track
   * @param {{ local?: boolean }} [participant]
   */
  kept.onTrackStarted = (track, participant) => {
    told.push(["onTrackStarted", track.kind, participant?.local === true]);
    if (track.kind === "audio" && participant?.local !== true) {
      // An application plays what the agent says.
      const out = /** @type {HTMLAudioElement} */ (document.getElementById("out"));
      out.srcObject = new MediaStream([track]);
      out.play().catch((refused) => told.push(["play", String(refused)]));
    }
  };
  /**
   * @param {MediaStreamTrack} track
   * @param {{ local?: boolean }} [participant]
   */
  kept.onTrackStopped = (track, participant) => {
    told.push(["onTrackStopped", track.kind, participant?.local === true]);
  };
  return kept;
}
