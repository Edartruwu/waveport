// @ts-check
// Pipecat's client on a page, as an application has it, with the
// transport of this package between it and the daemon:
// `@pipecat-ai/client-js` as it is published, and `WaveportTransport`.
//
// The page does nothing by itself. Whoever drives it (`run.js`) calls
// `window.app.begin`, and then the client as an application would.
// What the client tells its application is kept in `window.app.told`,
// in the order it was told.

import { PipecatClient, RTVI_PROTOCOL_VERSION } from "@pipecat-ai/client-js";

import { callbacks } from "../../../js/test/support/told.js";
import { WaveportTransport } from "../../src/index.js";

const app = {
  /** The version of RTVI the client speaks. */
  speaks: RTVI_PROTOCOL_VERSION,
  /** What the client told its application: the callback, and what it was called with. @type {unknown[][]} */
  told: [],
  /** @type {PipecatClient | undefined} */
  client: undefined,
  /** @type {WaveportTransport | undefined} */
  transport: undefined,
  /** How loud what the agent says was at its loudest, where the application has it to play. */
  loudest: 0,

  /**
   * Makes a client, as an application does.
   *
   * @param {object} how
   * @param {boolean} how.mic Whether it opens a microphone.
   * @param {import("../../src/index.js").Options} [how.transport] What its transport is made with.
   */
  begin(how) {
    /** @type {unknown[][]} */
    const told = [];
    this.told = told;
    this.loudest = 0;
    const kept = callbacks(told);
    const started = kept.onTrackStarted;
    kept.onTrackStarted = (/** @type {MediaStreamTrack} */ track, /** @type {{ local?: boolean }} */ participant) => {
      started?.(track, participant);
      if (participant?.local !== true) {
        this.listens(track);
      }
    };
    this.transport = new WaveportTransport(how.transport);
    this.client = new PipecatClient({
      transport: this.transport,
      enableMic: how.mic,
      enableCam: false,
      callbacks: kept,
    });
  },

  /**
   * Looks at what a track carries, as something an application does
   * with what the agent says: how loud it is.
   *
   * @param {MediaStreamTrack} track
   */
  listens(track) {
    const context = new AudioContext();
    const analyser = context.createAnalyser();
    context.createMediaStreamSource(new MediaStream([track])).connect(analyser);
    const samples = new Float32Array(analyser.fftSize);
    const looks = setInterval(() => {
      analyser.getFloatTimeDomainData(samples);
      for (const sample of samples) {
        this.loudest = Math.max(this.loudest, Math.abs(sample));
      }
    }, 50);
    track.addEventListener("ended", () => {
      clearInterval(looks);
      void context.close();
    });
  },
};

Object.assign(window, { app });
